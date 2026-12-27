//! What lies in the recycle bin of Windows, and taking it back out.
//!
//! Each disk has a folder for it with one of each user inside. A file there is two: `$R` and some
//! letters is the file itself, and `$I` and the same letters tells what it was.
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf, Prefix};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

#[derive(Clone, Debug, PartialEq)]
pub struct Binned {
    /// Where it was.
    pub from: PathBuf,
    /// When it was put there, as Windows counts: tenths of microseconds since 1601.
    pub at: u64,
    file: PathBuf,
    info: PathBuf,
}

/// When a file was put in the bin, and where it was, out of its `$I`.
fn read(info: &[u8]) -> Option<(u64, PathBuf)> {
    let number = |at: usize| Some(u64::from_le_bytes(info.get(at..at + 8)?.try_into().ok()?));
    let name = match number(0)? {
        // Windows 10 and later: how long the path is, and the path.
        2 => {
            let long = u32::from_le_bytes(info.get(24..28)?.try_into().ok()?) as usize;
            info.get(28..28 + long.checked_mul(2)?)?
        }
        1 => info.get(24..)?,
        _ => return None,
    };
    let wide: Vec<u16> = name.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    let path = PathBuf::from(String::from_utf16(&wide).ok()?);
    path.is_absolute().then_some((number(16)?, path))
}

/// The name of the user's folder in every bin.
fn user() -> Option<String> {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        // Of numbers, to be aligned as the struct at its start.
        let mut data = [0u64; 32];
        let mut size = 0;
        let known = GetTokenInformation(token, TokenUser, data.as_mut_ptr().cast(), size_of_val(&data) as u32, &mut size) != 0;
        CloseHandle(token);
        let mut text = null_mut();
        if !known || ConvertSidToStringSidW((*data.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text) == 0 {
            return None;
        }
        let long = (0..).take_while(|i| *text.add(*i) != 0).count();
        let name = String::from_utf16_lossy(std::slice::from_raw_parts(text, long));
        LocalFree(text.cast());
        Some(name)
    }
}

/// The bin of the disk that `path` is on. A folder of the network has none.
fn folder(path: &Path, user: &str) -> Option<PathBuf> {
    let Some(Component::Prefix(disk)) = path.components().next() else { return None };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = disk.kind() else { return None };
    Some(PathBuf::from(format!(r"{}:\$Recycle.Bin", letter as char)).join(user))
}

/// Those of `paths` that are in the folder of a bin, the last put there first.
fn look_in(folder: &Path, paths: &[PathBuf]) -> Vec<Binned> {
    let same = |a: &Path, b: &Path| a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase();
    let mut found: Vec<Binned> = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // Both keep the ending of the file, so that the rest need not be read.
        let Some(letters) = name.strip_prefix("$I").filter(|n| n.to_lowercase().ends_with(".mp4")) else { continue };
        let Some((at, from)) = fs::read(entry.path()).ok().and_then(|i| read(&i)) else { continue };
        let file = folder.join(format!("$R{letters}"));
        // As it is written in the list.
        let Some(from) = paths.iter().find(|p| same(p, &from)).filter(|_| file.is_file()) else { continue };
        found.push(Binned { from: from.clone(), at, file, info: entry.path() });
    }
    found.sort_by_key(|b| std::cmp::Reverse(b.at));
    // Of those with one name, the last.
    let mut names: Vec<PathBuf> = Vec::new();
    found.retain(|b| !names.contains(&b.from) && { names.push(b.from.clone()); true });
    found
}

/// Those of `paths` that are in the recycle bin, the last put there first.
pub fn look(paths: &[PathBuf]) -> Vec<Binned> {
    let Some(user) = user() else { return Vec::new() };
    let mut folders: Vec<PathBuf> = paths.iter().filter_map(|p| folder(p, &user)).collect();
    folders.sort();
    folders.dedup();
    let mut found: Vec<Binned> = folders.iter().flat_map(|f| look_in(f, paths)).collect();
    found.sort_by_key(|b| std::cmp::Reverse(b.at));
    found
}

/// Puts a file back where it was, unless there is another by now.
pub fn restore(b: &Binned) -> io::Result<()> {
    if b.from.exists() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    if let Some(folder) = b.from.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::rename(&b.file, &b.from)?;
    // Without its file it is nothing, and Windows does not show it.
    let _ = fs::remove_file(&b.info);
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn info(version: u64, at: u64, path: &Path) -> Vec<u8> {
        let mut name: Vec<u16> = path.to_string_lossy().encode_utf16().chain([0]).collect();
        let mut out: Vec<u8> = [version, 5, at].iter().flat_map(|n| n.to_le_bytes()).collect();
        if version == 2 {
            out.extend((name.len() as u32).to_le_bytes());
        } else {
            name.resize(260, 0);
        }
        out.extend(name.into_iter().flat_map(u16::to_le_bytes));
        out
    }

    #[test]
    fn what_a_file_was_is_read() {
        let path = PathBuf::from(r"D:\Clipper\Игра\a.mp4");
        assert_eq!(read(&info(2, 7, &path)), Some((7, path.clone())));
        assert_eq!(read(&info(1, 7, &path)), Some((7, path.clone())));
        let whole = info(2, 7, &path);
        assert!((0..whole.len()).all(|n| read(&whole[..n]).is_none()));
        assert_eq!(read(&info(3, 7, &path)), None);
        assert_eq!(folder(&path, "S-1"), Some(r"D:\$Recycle.Bin\S-1".into()));
        assert_eq!(folder(Path::new(r"\\server\clips\a.mp4"), "S-1"), None);
        assert!(user().is_some_and(|u| u.starts_with("S-1-")));
    }

    #[test]
    fn files_are_found_and_put_back() {
        let dir = std::env::temp_dir().join(format!("clipper-bin-{}", std::process::id()));
        let (bin, was) = (dir.join("bin"), dir.join("Игра").join("a.mp4"));
        fs::create_dir_all(&bin).unwrap();
        let other = dir.join("other.mp4");
        // Twice the same name, one without its file, and one that is no clip.
        for (letters, at, path, file) in [("AAA", 5, &was, "old"), ("BBB", 9, &was, "new"), ("CCC", 7, &other, ""), ("DDD", 8, &dir.join("stranger.mp4"), "x")] {
            fs::write(bin.join(format!("$I{letters}.mp4")), info(2, at, path)).unwrap();
            if !file.is_empty() {
                fs::write(bin.join(format!("$R{letters}.mp4")), file).unwrap();
            }
        }
        let paths = [was.clone(), other];
        let found = look_in(&bin, &paths);
        assert_eq!(found.iter().map(|b| (b.from.clone(), b.at)).collect::<Vec<_>>(), [(was.clone(), 9)]);
        restore(&found[0]).unwrap();
        assert_eq!(fs::read_to_string(&was).unwrap(), "new");
        assert!(!bin.join("$IBBB.mp4").exists());
        // What is there now is not written over.
        let old = look_in(&bin, &paths);
        assert_eq!(old[0].at, 5);
        assert!(restore(&old[0]).is_err() && fs::read_to_string(&was).unwrap() == "new" && bin.join("$RAAA.mp4").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// One to be shown.
    pub fn example(from: &Path) -> Binned {
        Binned { from: from.into(), at: 134_000_000_000_000_000, file: PathBuf::new(), info: PathBuf::new() }
    }
}
