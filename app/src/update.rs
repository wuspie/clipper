//! Updates: finds a new version, downloads it beside the program, and puts it in place of this one.
//!
//! A release has two files, `Clipper-v2.zip` and `update.txt`: a line of JSON about the first, and
//! the signature of that line. The version is under the signature too, so that an old release cannot
//! be passed off as a new one.
//!
//! All of it happens in the folder `update` beside the program:
//! - `new`: a version that is downloaded and checked, with its number in `new/version`;
//! - `old`: what was replaced, until the new version works;
//! - `swap`: there while files are being replaced and until the new version works. Holds the number
//!   of the version that is to be in place, or 0 while the old one is being put back;
//! - `failed`: the number of the version that did not work, which is not installed again by itself.
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::config::{Config, base};
use crate::net;

const RELEASES: &str = "https://github.com/wuspie/clipper/releases";
/// What releases are signed with: `build.ps1 -NewKey` writes it. Empty in a build that cannot
/// update itself.
const KEY: &str = include_str!("../assets/update.pub");
/// The first number of the version in `Cargo.toml` is all of it.
pub const VERSION: u32 = number(env!("CARGO_PKG_VERSION_MAJOR"));

const EXE: &str = "clipper.exe";
/// The user's own beside the program. No release has them, and none may replace them.
const KEPT: [&str; 5] = ["clipper.json", "clips.jsonl", "thumbs", "logs", "update"];
/// How long a file may stay in use by a process that is about to end, or by an antivirus.
const PATIENCE: Duration = Duration::from_secs(15);
/// How long the new version has to start and to hear from its recorder.
const TRIAL: Duration = Duration::from_secs(60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

const fn number(text: &str) -> u32 {
    let (digits, mut n, mut i) = (text.as_bytes(), 0, 0);
    while i < digits.len() {
        n = n * 10 + (digits[i] - b'0') as u32;
        i += 1;
    }
    n
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Not asked yet.
    Unknown,
    Checking,
    /// There is nothing newer.
    Latest,
    /// Which version, and how much of it in percent.
    Loading(u32, u32),
    /// Goes in at the next start, or when the user says so.
    Ready(u32),
    /// Did not work, and this version is back.
    Failed(u32),
    /// There is a version, but the folder of the program cannot be written.
    Locked(u32),
    Error(String),
}

#[derive(Debug, Deserialize, PartialEq)]
struct Release {
    version: u32,
    size: usize,
    sha256: String,
}

/// Whether this build can update itself.
pub fn able() -> bool {
    !KEY.trim().is_empty()
}

pub fn open_page() {
    crate::system::open(Path::new(&format!("{RELEASES}/latest")), "open", "");
}

/// What `update.txt` says, if it is signed with `key`.
fn read_release(text: &[u8], key: &str) -> Option<Release> {
    let mut lines = std::str::from_utf8(text).ok()?.lines();
    let (about, signature) = (lines.next()?, net::unhex(lines.next()?.trim())?);
    net::signed(about.as_bytes(), &signature, &net::unhex(key.trim())?).then(|| serde_json::from_str(about).ok())?
}

/// Looks for a new version soon after the start, then once a day, and whenever `asked` gets a
/// message. Reports how it goes.
pub fn watch(config: &Arc<Mutex<Config>>, asked: &Receiver<()>, report: impl Fn(State)) {
    if !able() {
        return;
    }
    let dir = base();
    if let Some(v) = read_number(&dir.join("update/failed")).filter(|v| *v > VERSION) {
        report(State::Failed(v));
    }
    let mut wait = Duration::from_secs(20);
    loop {
        let by_user = match asked.recv_timeout(wait) {
            Ok(()) => true,
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        wait = DAY;
        if by_user {
            // Asked for, a version that failed gets another try.
            let _ = fs::remove_file(dir.join("update/failed"));
        } else if !config.lock().unwrap().updates {
            continue;
        }
        report(State::Checking);
        report(check(&dir, RELEASES, KEY, &report).unwrap_or_else(State::Error));
    }
}

fn check(dir: &Path, releases: &str, key: &str, report: &impl Fn(State)) -> Result<State, String> {
    let about = net::get(&format!("{releases}/latest/download/update.txt"), 4096, |_| {})?;
    let release = read_release(&about, key).ok_or_else(|| crate::text::bad_signature().to_owned())?;
    let v = release.version;
    if v <= VERSION {
        return Ok(State::Latest);
    }
    if read_number(&dir.join("update/failed")) == Some(v) {
        return Ok(State::Failed(v));
    }
    if ready(dir) == Some(v) {
        return Ok(State::Ready(v));
    }
    let update = dir.join("update");
    if fs::create_dir_all(&update).and_then(|()| fs::write(update.join("part.zip"), "")).is_err() {
        return Ok(State::Locked(v));
    }
    report(State::Loading(v, 0));
    let mut told = 0;
    let zip = net::get(&format!("{releases}/download/v{v}/Clipper-v{v}.zip"), release.size, |n| {
        let percent = (n * 100 / release.size.max(1)) as u32;
        if percent > told {
            told = percent;
            report(State::Loading(v, percent));
        }
    })?;
    if net::sha256(&zip).map(Vec::from) != net::unhex(&release.sha256) {
        return Err(crate::text::bad_signature().to_owned());
    }
    fs::write(update.join("part.zip"), zip).and_then(|()| unpack(&update, v)).map_err(|e| e.to_string())?;
    Ok(State::Ready(v))
}

/// Unpacks `part.zip` into `new`, which appears only when all of it is there.
fn unpack(update: &Path, version: u32) -> io::Result<()> {
    let part = update.join("part");
    remove(&part)?;
    fs::create_dir(&part)?;
    let tar = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join(r"System32\tar.exe");
    // Short names, as it does not read every letter in a path.
    let status = Command::new(tar).args(["-xf", "part.zip", "-C", "part"]).current_dir(update).creation_flags(0x0800_0000).status()?;
    let whole = part.join("Clipper").join(EXE).is_file() && part.join("Clipper/engine/bin/64bit/clipper-rec.exe").is_file();
    if !status.success() || !whole {
        return Err(io::Error::new(ErrorKind::InvalidData, "tar.exe"));
    }
    write_whole(&part.join("version"), &version.to_string())?;
    remove(&update.join("new"))?;
    patiently(|| fs::rename(&part, update.join("new")))?;
    fs::remove_file(update.join("part.zip"))
}

fn read_number(path: &Path) -> Option<u32> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// On the disk itself when it returns, and not only in the memory of Windows.
fn write_whole(path: &Path, text: &str) -> io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

fn remove(path: &Path) -> io::Result<()> {
    let done = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    done.or_else(|e| if e.kind() == ErrorKind::NotFound { Ok(()) } else { Err(e) })
}

fn patiently(mut act: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let start = Instant::now();
    loop {
        match act() {
            Err(e) if e.kind() != ErrorKind::NotFound && start.elapsed() < PATIENCE => std::thread::sleep(Duration::from_millis(100)),
            done => return done,
        }
    }
}

/// The version that waits in `new`.
fn ready(dir: &Path) -> Option<u32> {
    read_number(&dir.join("update/new/version"))
}

/// Names in a folder, the program itself last: while it is the old one, what was begun can be undone.
fn names(folder: &Path) -> io::Result<Vec<std::ffi::OsString>> {
    let mut all = fs::read_dir(folder)?.map(|e| e.map(|e| e.file_name())).collect::<io::Result<Vec<_>>>()?;
    all.retain(|n| !KEPT.iter().any(|k| n.eq_ignore_ascii_case(k)));
    all.sort_by_key(|n| n.eq_ignore_ascii_case(EXE));
    Ok(all)
}

/// Puts the version from `new` in place of this one, which goes to `old`. Windows lets a program
/// that runs be renamed, though not replaced or deleted.
fn swap(dir: &Path, version: u32) -> io::Result<()> {
    let update = dir.join("update");
    let (new, old) = (update.join("new/Clipper"), update.join("old"));
    remove(&old)?;
    fs::create_dir(&old)?;
    write_whole(&update.join("swap"), &version.to_string())?;
    for name in names(&new)? {
        let place = dir.join(&name);
        if place.exists() {
            patiently(|| fs::rename(&place, old.join(&name)))?;
        }
        patiently(|| fs::rename(new.join(&name), &place))?;
    }
    Ok(())
}

/// Puts back what `swap` replaced. May be begun again after it was cut short. Returns whether the
/// program itself was among it.
fn put_back(dir: &Path) -> io::Result<bool> {
    let update = dir.join("update");
    let (old, bad) = (update.join("old"), update.join("bad"));
    // Whichever version starts next sees that it is to go on with this.
    write_whole(&update.join("swap"), "0")?;
    remove(&bad)?;
    fs::create_dir(&bad)?;
    let mut program = false;
    for name in if old.is_dir() { names(&old)? } else { Vec::new() } {
        let place = dir.join(&name);
        if place.exists() {
            patiently(|| fs::rename(&place, bad.join(&name)))?;
        }
        patiently(|| fs::rename(old.join(&name), &place))?;
        program |= name.eq_ignore_ascii_case(EXE);
    }
    fs::remove_file(update.join("swap"))?;
    Ok(program)
}

/// What to do at the start, before anything else.
#[derive(Debug, PartialEq)]
pub enum Start {
    Usual,
    /// Files were put back, and the program with them: that one is to run.
    Again,
    /// A version waits to be installed.
    Install,
}

/// Finishes what a power cut or a crash interrupted.
pub fn at_start(dir: &Path, updates: bool) -> Start {
    match read_number(&dir.join("update/swap")) {
        // All of it is in place, as the program goes last. `works` ends it.
        Some(v) if v == VERSION => Start::Usual,
        Some(_) => match put_back(dir) {
            Ok(true) => Start::Again,
            _ => Start::Usual,
        },
        None => match ready(dir) {
            Some(v) if v <= VERSION => {
                let _ = remove(&dir.join("update/new"));
                Start::Usual
            }
            Some(v) if updates && able() && read_number(&dir.join("update/failed")) != Some(v) => Start::Install,
            _ => Start::Usual,
        },
    }
}

/// Runs the program that is in place now. It does not install anything, so that a failure cannot
/// go round in circles.
pub fn run(args: &[String]) -> io::Result<Child> {
    let mut args = args.to_vec();
    args.retain(|a| a != "--no-update");
    Command::new(base().join(EXE)).args(args).arg("--no-update").current_dir(base()).spawn()
}

/// Installs the version that waits, runs it with `args`, and stays until it works. If it does not,
/// this version is put back and run. The recorder is to be stopped and the name of the single
/// instance given up before this.
pub fn install(args: &[String]) {
    let dir = base();
    let Some(version) = ready(&dir) else { return };
    let works = swap(&dir, version).is_ok() && run(args).is_ok_and(|child| try_out(&dir, child, TRIAL));
    if !works {
        let _ = write_whole(&dir.join("update/failed"), &version.to_string());
        let _ = put_back(&dir);
        let _ = run(args);
    }
}

/// Whether the new version said that it works, or was closed by the user before.
fn try_out(dir: &Path, mut child: Child, trial: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < trial {
        if !dir.join("update/swap").exists() {
            return true;
        }
        if let Ok(Some(status)) = child.try_wait() {
            return status.success();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}

/// Says that this version works. Returns whether it was new.
pub fn works(dir: &Path) -> bool {
    read_number(&dir.join("update/swap")) == Some(VERSION) && fs::remove_file(dir.join("update/swap")).is_ok()
}

/// Deletes what an update left. The version before may still be ending.
pub fn clean(dir: &Path) {
    let update = dir.join("update");
    if !update.is_dir() || update.join("swap").exists() {
        return;
    }
    if read_number(&update.join("failed")).is_some_and(|v| v <= VERSION) {
        let _ = remove(&update.join("failed"));
    }
    for name in ["old", "bad", "part", "part.zip"] {
        let _ = patiently(|| remove(&update.join(name)));
    }
    if ready(dir).is_none_or(|v| v <= VERSION) {
        let _ = remove(&update.join("new"));
    }
    // Only if nothing is in it.
    let _ = fs::remove_dir(update);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key made for the tests, and the version 2 signed with it in the way of `build.ps1`.
    const TEST_KEY: &str = "45435331200000003d3b39d509d9fe12ffaf24807339ac42757c4c507ed7484e38ac6d297bed745f6ef046163e67dadca4f66f62ba982ff502100171f673c30d9ccc67bff7884929";
    const ABOUT: &str = r#"{"version":2,"size":3,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}"#;
    const SIGNATURE: &str = "f46bea8140a2858908f9080d5c1d216e49ab4795c73bf082c7e17060390a755b4f847db90ce80eefaf5f8085838130f1f51305308bad43335469e37f7c8573d0";

    #[test]
    fn a_release_needs_its_signature() {
        let read = |about: &str, signature: &str, key: &str| read_release(format!("{about}\r\n{signature}\r\n").as_bytes(), key);
        let good = read(ABOUT, SIGNATURE, TEST_KEY).unwrap();
        assert_eq!((good.version, good.size), (2, 3));
        assert_eq!(net::sha256(b"abc").map(Vec::from), net::unhex(&good.sha256));
        assert_eq!(read(&ABOUT.replace("\"version\":2", "\"version\":3"), SIGNATURE, TEST_KEY), None);
        assert_eq!(read(ABOUT, &SIGNATURE.replacen('f', "e", 1), TEST_KEY), None);
        assert_eq!((read(ABOUT, "", TEST_KEY), read(ABOUT, SIGNATURE, "")), (None, None));
        assert_eq!(read_release(b"", TEST_KEY), None);
    }

    #[test]
    fn the_key_is_whole() {
        assert!(!able() || net::unhex(KEY.trim()).is_some_and(|k| k.len() == 72));
    }

    /// A folder with a version in use, the user's files, and the next version in `new`.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("clipper-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for (path, text) in [
            ("clipper.exe", "old"),
            ("engine/rec.exe", "old"),
            ("clipper.json", "mine"),
            ("update/new/Clipper/clipper.exe", "new"),
            ("update/new/Clipper/engine/rec.exe", "new"),
            ("update/new/Clipper/LICENSE.txt", "new"),
            ("update/new/Clipper/clipper.json", "not mine"),
            ("update/new/version", "1000"),
        ] {
            fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
            fs::write(dir.join(path), text).unwrap();
        }
        dir
    }

    fn state(dir: &Path) -> [String; 3] {
        ["clipper.exe", "engine/rec.exe", "clipper.json"].map(|f| fs::read_to_string(dir.join(f)).unwrap_or_default())
    }

    #[test]
    fn a_version_is_installed_and_put_back() {
        let dir = folder("swap");
        swap(&dir, 1000).unwrap();
        assert_eq!(state(&dir), ["new", "new", "mine"]);
        assert!(dir.join("LICENSE.txt").exists());
        assert!(put_back(&dir).unwrap());
        assert_eq!(state(&dir), ["old", "old", "mine"]);
        assert!(!dir.join("update/swap").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_swap_cut_short_is_undone() {
        // After the engine, before the program.
        let dir = folder("cut");
        let update = dir.join("update");
        fs::create_dir(update.join("old")).unwrap();
        fs::write(update.join("swap"), "1000").unwrap();
        fs::rename(dir.join("engine"), update.join("old/engine")).unwrap();
        fs::rename(update.join("new/Clipper/engine"), dir.join("engine")).unwrap();
        assert_eq!(state(&dir), ["old", "new", "mine"]);
        // The program is the old one still, so there is no need to run another.
        assert_eq!(at_start(&dir, true), Start::Usual);
        assert_eq!(state(&dir), ["old", "old", "mine"]);
        // Putting back was cut short, and the new version was started.
        let dir = folder("back");
        swap(&dir, 1000).unwrap();
        fs::write(dir.join("update/swap"), "0").unwrap();
        assert_eq!(at_start(&dir, true), Start::Again);
        assert_eq!(state(&dir), ["old", "old", "mine"]);
        for name in ["cut", "back"] {
            let _ = fs::remove_dir_all(std::env::temp_dir().join(format!("clipper-update-{name}-{}", std::process::id())));
        }
    }

    #[test]
    fn a_new_version_says_that_it_works() {
        let dir = folder("works");
        assert!(!works(&dir));
        swap(&dir, VERSION).unwrap();
        assert_eq!(at_start(&dir, true), Start::Usual);
        clean(&dir);
        assert!(dir.join("update/old").exists(), "kept until it works");
        assert!(works(&dir) && !works(&dir));
        fs::write(dir.join("update/new/version"), VERSION.to_string()).unwrap();
        clean(&dir);
        assert!(!dir.join("update").exists());
        assert_eq!(state(&dir), ["new", "new", "mine"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_version_that_waits_is_installed_once() {
        let dir = folder("waits");
        assert_eq!(at_start(&dir, true), if able() { Start::Install } else { Start::Usual });
        assert_eq!(at_start(&dir, false), Start::Usual);
        fs::write(dir.join("update/failed"), "1000").unwrap();
        assert_eq!(at_start(&dir, true), Start::Usual);
        fs::write(dir.join("update/new/version"), VERSION.to_string()).unwrap();
        at_start(&dir, true);
        assert!(!dir.join("update/new").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_version_that_ends_with_an_error_fails() {
        let dir = folder("trial");
        fs::write(dir.join("update/swap"), "1000").unwrap();
        // Without windows, which would open over what the user does.
        let end = |code: &str| Command::new("cmd").args(["/c", "exit", code]).creation_flags(0x0800_0000).spawn().unwrap();
        assert!(!try_out(&dir, end("3"), TRIAL));
        assert!(try_out(&dir, end("0"), TRIAL));
        let slow = || Command::new("ping").args(["-n", "30", "127.0.0.1"]).creation_flags(0x0800_0000).stdout(std::process::Stdio::null()).spawn().unwrap();
        assert!(!try_out(&dir, slow(), Duration::from_millis(300)));
        fs::remove_file(dir.join("update/swap")).unwrap();
        let mut child = slow();
        let id = child.id();
        assert!(child.try_wait().unwrap().is_none());
        assert!(try_out(&dir, child, TRIAL));
        let _ = Command::new("taskkill").args(["/f", "/pid", &id.to_string()]).creation_flags(0x0800_0000).output();
        fs::remove_dir_all(dir).unwrap();
    }
}
