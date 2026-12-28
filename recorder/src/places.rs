//! Where a clip goes: the folder it was meant for, or another disk inside the computer when that one
//! is full or out of reach.
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::DeviceIoControl;

/// What has to stay free on a disk the user did not choose.
const RESERVE: u64 = 1 << 30;
const NO_ROOM: &str = "there is no room on the disk";

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// Free space on the disk of `path`, which need not exist yet.
pub fn free_bytes(path: &Path) -> Option<u64> {
    let there = path.ancestors().find(|p| p.is_dir())?;
    let mut free = 0;
    let ok = unsafe { GetDiskFreeSpaceExW(wide(there).as_ptr(), &mut free, null_mut(), null_mut()) };
    (ok != 0).then_some(free)
}

/// Whether the disk, such as `D`, is inside the computer. Windows calls USB disks fixed too, so how
/// it is connected is asked as well. One that does not tell is left alone.
fn is_internal(letter: char) -> bool {
    const DRIVE_FIXED: u32 = 3;
    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x2D1400;
    // FireWire, USB, iSCSI, SD and MMC.
    const OUTSIDE: [u32; 5] = [4, 7, 9, 12, 13];
    unsafe {
        if GetDriveTypeW(wide(Path::new(&format!(r"{letter}:\"))).as_ptr()) != DRIVE_FIXED {
            return false;
        }
        let name = wide(Path::new(&format!(r"\\.\{letter}:")));
        // No access is asked for, which needs no rights of an administrator.
        let disk = CreateFileW(name.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut());
        if disk == INVALID_HANDLE_VALUE {
            return false;
        }
        // STORAGE_PROPERTY_QUERY of zeros asks for STORAGE_DEVICE_DESCRIPTOR, with the bus at 28.
        let (query, mut told, mut size) = ([0u32; 3], [0u32; 256], 0);
        let ok = DeviceIoControl(disk, IOCTL_STORAGE_QUERY_PROPERTY, query.as_ptr().cast(), 12, told.as_mut_ptr().cast(), 1024, &mut size, null_mut());
        CloseHandle(disk);
        ok != 0 && size >= 32 && !OUTSIDE.contains(&told[7])
    }
}

/// Folders for clips that cannot go where they were meant to: in the videos of the user, then on the
/// other disks, the emptiest first.
fn spare_folders() -> Vec<PathBuf> {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let taken = home.as_ref().and_then(|h| h.to_str()?.chars().next()).map(|c| c.to_ascii_uppercase());
    let exe = std::env::current_exe().unwrap_or_default();
    let letters = unsafe { GetLogicalDrives() };
    let mut disks: Vec<(u64, PathBuf)> = (b'A'..=b'Z')
        .filter(|l| letters & (1 << (l - b'A')) != 0)
        .map(char::from)
        .filter(|l| Some(*l) != taken && is_internal(*l))
        .filter_map(|l| {
            let root = PathBuf::from(format!(r"{l}:\"));
            // Not among the files of the program itself.
            let folder = Some(root.join("Clipper")).filter(|f| !exe.starts_with(f)).unwrap_or_else(|| root.join("Clipper Clips"));
            Some((free_bytes(&root)?, folder))
        })
        .collect();
    disks.sort_by_key(|(free, _)| std::cmp::Reverse(*free));
    home.map(|h| h.join("Videos").join("Clipper")).into_iter().chain(disks.into_iter().map(|d| d.1)).collect()
}

/// The file in each of `folders`, under the same game and name.
fn in_folders(path: &Path, folders: Vec<PathBuf>) -> Vec<PathBuf> {
    let (Some(name), Some(game)) = (path.file_name(), path.parent().and_then(Path::file_name)) else { return Vec::new() };
    folders.into_iter().map(|f| f.join(game).join(name)).filter(|p| p != path).collect()
}

/// The other places for the clip meant for `path`.
pub fn spares(path: &Path) -> Vec<PathBuf> {
    in_folders(path, spare_folders())
}

/// Writes a clip of `bytes` with `write` to `path`, or else to the first of `spares` that takes it.
/// Gives the file, and why it is not `path`: `full` or `failed`. The error is that of `path`.
pub fn write(
    path: &Path,
    bytes: u64,
    spares: impl FnOnce() -> Vec<PathBuf>,
    free: impl Fn(&Path) -> Option<u64>,
    write: impl Fn(&Path) -> Result<(), String>,
) -> Result<(PathBuf, Option<&'static str>), String> {
    let full = |path: &Path, bytes| free(path).is_some_and(|f| f < bytes);
    let attempt = |path: &Path, bytes| {
        if full(path, bytes) {
            return Err(NO_ROOM.to_owned());
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let new = !path.exists();
        write(path).inspect_err(|_| {
            // Half of a clip is of no use, and takes the room of the next one.
            if new {
                let _ = std::fs::remove_file(path);
            }
        })
    };
    let Err(error) = attempt(path, bytes) else { return Ok((path.to_owned(), None)) };
    let full = full(path, bytes);
    for spare in spares() {
        if !spare.exists() && attempt(&spare, bytes + RESERVE).is_ok() {
            return Ok((spare, Some(if full { "full" } else { "failed" })));
        }
    }
    Err(if full { NO_ROOM.to_owned() } else { error })
}

/// Whether an MP4 file has its index and its boxes fit in it. The muxer of OBS ends without an error
/// even if the disk filled up under it, but it writes nothing after what failed, and the index comes
/// last. It leaves the size of the body at zero, which means up to the end of the file.
pub fn is_whole(path: &Path) -> bool {
    let look = || -> std::io::Result<bool> {
        let mut file = std::fs::File::open(path)?;
        let len = file.metadata()?.len();
        let (mut at, mut index) = (0, false);
        while at < len {
            let mut head = [0; 8];
            file.seek(SeekFrom::Start(at))?;
            file.read_exact(&mut head)?;
            let mut size = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
            if size == 1 {
                let mut long = [0; 8];
                file.read_exact(&mut long)?;
                size = u64::from_be_bytes(long);
            }
            if size == 0 {
                size = len - at;
            }
            if size < 8 || size > len - at {
                return Ok(false);
            }
            index |= &head[4..] == b"moov";
            at += size;
        }
        Ok(index)
    };
    look().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// An empty folder of the test `name`.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("clipper-places-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(path: &Path) -> Result<(), String> {
        fs::write(path, "clip").map_err(|e| e.to_string())
    }

    #[test]
    fn a_full_disk_gives_way_to_one_with_room() {
        let dir = folder("full");
        let (main, small, large) = (dir.join("main/G/a.mp4"), dir.join("small/G/a.mp4"), dir.join("large/G/a.mp4"));
        let free = |p: &Path| Some(if p.starts_with(dir.join("main")) { 99 } else if p.starts_with(dir.join("small")) { RESERVE + 99 } else { RESERVE + 100 });
        let spares = || vec![small.clone(), large.clone()];
        assert_eq!(super::write(&main, 100, spares, free, put), Ok((large.clone(), Some("full"))));
        assert!(large.exists() && !main.exists() && !small.exists());
        // Turned off, or with no room anywhere, it is lost.
        assert_eq!(super::write(&main, 100, Vec::new, free, put), Err(NO_ROOM.into()));
        assert_eq!(super::write(&main, 100, || vec![small.clone()], free, put), Err(NO_ROOM.into()));
        // With room, no other disk is even looked at.
        assert_eq!(super::write(&main, 99, || panic!(), free, put), Ok((main.clone(), None)));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_out_of_reach_gives_way() {
        let dir = folder("gone");
        // A file where the folder should be.
        put(&dir.join("main")).unwrap();
        let (main, spare) = (dir.join("main/G/a.mp4"), dir.join("spare/G/a.mp4"));
        assert_eq!(super::write(&main, 1, || vec![spare.clone()], |_| None, put), Ok((spare.clone(), Some("failed"))));
        assert!(super::write(&main, 1, Vec::new, |_| None, put).is_err_and(|e| e != NO_ROOM));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn half_of_a_clip_does_not_stay() {
        let dir = folder("half");
        let (main, spare) = (dir.join("main/G/a.mp4"), dir.join("spare/G/a.mp4"));
        let breaks = |p: &Path| put(p).and(if p == main { Err("broke".into()) } else { Ok(()) });
        assert_eq!(super::write(&main, 1, || vec![spare.clone()], |_| None, breaks), Ok((spare.clone(), Some("failed"))));
        assert!(!main.exists() && spare.exists());
        assert_eq!(super::write(&main, 1, Vec::new, |_| None, breaks), Err("broke".into()));
        // A clip that was there before is not taken for a half.
        put(&main).unwrap();
        assert!(super::write(&main, 1, Vec::new, |_| None, |_| Err("broke".into())).is_err() && main.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_game_and_the_name_stay() {
        let path = Path::new(r"E:\Clips\Minecraft\a.mp4");
        let folders = vec![r"E:\Clips".into(), r"D:\Clipper".into()];
        assert_eq!(in_folders(path, folders), [PathBuf::from(r"D:\Clipper\Minecraft\a.mp4")]);
        assert!(!is_internal('1'));
    }

    #[test]
    fn a_file_cut_short_is_noticed() {
        let dir = folder("whole");
        let file = dir.join("a.mp4");
        let is = |data: &[u8]| {
            fs::write(&file, data).unwrap();
            is_whole(&file)
        };
        assert!(is(b"\0\0\0\x08ftyp\0\0\0\x08moov\0\0\0\x0cmdat1234"));
        assert!(is(b"\0\0\0\x08moov\0\0\0\x01mdat\0\0\0\0\0\0\0\x121 "));
        assert!(!is(b"\0\0\0\x08ftyp\0\0\0\x08moov\0\0\0\x0cmdat12"));
        assert!(!is(b"\0\0\0\x08ftyp\0\0\0\x0cmdat1234"));
        // As the muxer leaves them: whole, and stopped before the index.
        assert!(is(b"\0\0\0\x08ftyp\0\0\0\x08moov\0\0\0\x08free\0\0\0\0mdat1234"));
        assert!(!is(b"\0\0\0\x08ftyp\0\0\0\x08free\0\0\0\0mdat1234"));
        assert!(!is(b""));
        fs::remove_dir_all(dir).unwrap();
    }
}
