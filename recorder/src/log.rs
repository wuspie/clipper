//! The log of the recorder: lines with their time in a few files of limited size, which every run
//! goes on with, so that the end of one that crashed is still there after the next has started.
//!
//! Only a thread of its own touches the files. The others leave their lines in a queue and never wait
//! for the disk, except for `last`, which waits for a limited time.
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::time::{Duration, Instant};

/// How large a file gets. A start takes about ten kilobytes, and one that keeps failing is tried again
/// once a minute, so what came before is pushed out only after hours of that.
const LIMIT: u64 = 1 << 20;
/// How many full files are kept beside the current one: `recorder.1.log` is the newest of them.
const OLD: usize = 4;
/// Longer lines are cut.
const LONGEST: usize = 8000;

/// How many different lines are remembered to notice that they repeat.
const REMEMBERED: usize = 64;
/// How often a line is written before it is only counted. Starting repeats some lines on purpose, such
/// as the rules between its parts.
const SHOWN: u32 = 10;
/// A line that was not seen for so long is new again.
const FORGET: Duration = Duration::from_secs(60);
/// The count of a line that goes on is written after the first of these, then after twice as long each
/// time, up to the second.
const TELL: (Duration, Duration) = (Duration::from_secs(60), Duration::from_secs(600));

/// How many lines may wait to be written. More are lost, and counted.
const QUEUE: usize = 1024;
/// How long `last` waits for the disk.
const PATIENCE: Duration = Duration::from_secs(1);
const TICK: Duration = Duration::from_secs(1);

enum Message {
    Line(String, String),
    /// Writes the counts of what repeats and then the line, and answers.
    Last(String, String, SyncSender<()>),
}

static SENDER: OnceLock<SyncSender<Message>> = OnceLock::new();
static LOST: AtomicUsize = AtomicUsize::new(0);

/// Starts writing to `path`, and logs the panics of every thread from here on.
pub fn start(path: PathBuf) {
    let (sender, receiver) = sync_channel(QUEUE);
    if SENDER.set(sender).is_err() {
        return;
    }
    // Without the thread there is no log, which is no reason not to record.
    let _ = std::thread::Builder::new().name("log".into()).spawn(move || serve(Log::new(path, LIMIT), &receiver));
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        last(&format!("thread '{}' {panic}", std::thread::current().name().unwrap_or("unnamed")));
        before(panic);
    }));
}

/// Logs `text` without waiting for it to be written.
pub fn line(text: &str) {
    if let Some(sender) = SENDER.get()
        && let Err(TrySendError::Full(_)) = sender.try_send(Message::Line(clock(), text.to_owned()))
    {
        LOST.fetch_add(1, Relaxed);
    }
}

/// Logs `text` and waits until everything is written, for when the process is about to end. A disk that
/// does not answer is not waited for long.
pub fn last(text: &str) {
    if let Some(sender) = SENDER.get() {
        send_last(sender, text, PATIENCE);
    }
}

fn send_last(sender: &SyncSender<Message>, text: &str, patience: Duration) {
    let until = Instant::now() + patience;
    let (done, written) = sync_channel(1);
    let mut message = Message::Last(clock(), text.to_owned(), done);
    while let Err(TrySendError::Full(back)) = sender.try_send(message) {
        if Instant::now() >= until {
            return;
        }
        message = back;
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = written.recv_timeout(until.saturating_duration_since(Instant::now()));
}

/// The local time, as the user knows when something happened by the clock.
fn clock() -> String {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

fn serve(mut log: Log, receiver: &Receiver<Message>) {
    let mut checked = Instant::now();
    loop {
        match receiver.recv_timeout(TICK) {
            Ok(Message::Line(when, text)) => log.line(&when, &text, Instant::now()),
            Ok(Message::Last(when, text, done)) => {
                log.tell_all(&when);
                log.write(&when, &text);
                let _ = done.try_send(());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if checked.elapsed() >= TICK {
            checked = Instant::now();
            let lost = LOST.swap(0, Relaxed);
            if lost > 0 {
                log.write(&clock(), &format!("({lost} lines were lost, as they came too fast)"));
            }
            log.tick(&clock(), checked);
        }
    }
}

/// A line that was written not long ago.
struct Recent {
    text: String,
    shown: u32,
    /// How many times it came since it was last written or told of, and when the last of them was.
    hidden: u32,
    last: String,
    seen: Instant,
    told: Instant,
    wait: Duration,
}

struct Log {
    files: Files,
    recent: Vec<Recent>,
}

impl Log {
    fn new(path: PathBuf, limit: u64) -> Log {
        Log { files: Files { path, limit, file: None, size: 0 }, recent: Vec::new() }
    }

    fn write(&mut self, when: &str, text: &str) {
        self.files.write(&format!("{when} {text}\n"));
    }

    /// Writes a line, or only counts it if it keeps coming, also with others in between.
    fn line(&mut self, when: &str, text: &str, now: Instant) {
        let text = cut(text.trim_end(), LONGEST);
        if text.is_empty() {
            return;
        }
        if let Some(r) = self.recent.iter_mut().find(|r| r.text == text) {
            r.seen = now;
            if r.shown >= SHOWN {
                if r.hidden == 0 && r.shown == SHOWN {
                    r.shown += 1;
                    r.told = now;
                }
                r.hidden += 1;
                r.last = when.to_owned();
                return;
            }
            r.shown += 1;
        } else {
            if self.recent.len() >= REMEMBERED
                && let Some(oldest) = (0..self.recent.len()).min_by_key(|&i| self.recent[i].seen)
            {
                self.tell(oldest, when);
                self.recent.swap_remove(oldest);
            }
            self.recent.push(Recent { text: text.to_owned(), shown: 1, hidden: 0, last: String::new(), seen: now, told: now, wait: TELL.0 });
        }
        self.write(when, text);
    }

    /// Writes how often a line came, if that was not told yet.
    fn tell(&mut self, i: usize, when: &str) {
        let r = &mut self.recent[i];
        if r.hidden > 0 {
            let text = format!("(repeated {} times until {}) {}", r.hidden, r.last, r.text);
            r.hidden = 0;
            self.write(when, &text);
        }
    }

    fn tell_all(&mut self, when: &str) {
        (0..self.recent.len()).for_each(|i| self.tell(i, when));
    }

    /// Tells the counts it is time for, and forgets the lines that stopped coming.
    fn tick(&mut self, when: &str, now: Instant) {
        for i in 0..self.recent.len() {
            let r = &mut self.recent[i];
            let over = now.duration_since(r.seen) >= FORGET;
            if over || r.hidden > 0 && now.duration_since(r.told) >= r.wait {
                r.told = now;
                r.wait = (r.wait * 2).min(TELL.1);
                self.tell(i, when);
            }
        }
        self.recent.retain(|r| now.duration_since(r.seen) < FORGET);
    }
}

/// At most `max` bytes of `text`, without half a letter at the end.
fn cut(text: &str, max: usize) -> &str {
    let end = (0..=max.min(text.len())).rev().find(|&i| text.is_char_boundary(i));
    &text[..end.unwrap_or(0)]
}

/// The current file and the full ones before it.
struct Files {
    path: PathBuf,
    limit: u64,
    /// Opened with the first line, and tried again with the next one if that fails.
    file: Option<File>,
    size: u64,
}

/// The file `path` once `age` newer ones have come after it.
fn aged(path: &Path, age: usize) -> PathBuf {
    if age == 0 { path.to_owned() } else { path.with_extension(format!("{age}.log")) }
}

impl Files {
    fn open(&mut self) {
        self.file = OpenOptions::new().append(true).create(true).open(&self.path).ok();
        self.size = self.file.as_ref().and_then(|f| f.metadata().ok()).map_or(0, |m| m.len());
    }

    fn write(&mut self, line: &str) {
        if self.file.is_none() {
            self.open();
        }
        if self.file.is_some() && self.size > 0 && self.size + line.len() as u64 > self.limit {
            self.rotate();
        }
        if let Some(file) = &mut self.file {
            match file.write_all(line.as_bytes()) {
                Ok(()) => self.size += line.len() as u64,
                Err(_) => self.file = None,
            }
        }
    }

    /// Makes the current file an old one and begins a new one. The oldest is replaced.
    fn rotate(&mut self) {
        // Only as far as the first free name, so that trying again after a failure loses no file.
        let free = (1..=OLD).find(|&age| !aged(&self.path, age).exists()).unwrap_or(OLD);
        if (0..free).rev().all(|age| std::fs::rename(aged(&self.path, age), aged(&self.path, age + 1)).is_ok()) {
            self.open();
        } else if self.size >= self.limit * 2 {
            // Another program holds a file. It gets some time, but not the whole disk.
            self.file = File::create(&self.path).ok();
            self.size = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty folder that is removed in the end.
    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("clipper-log-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }
        fn log(&self) -> PathBuf {
            self.0.join("recorder.log")
        }
        fn read(&self, age: usize) -> String {
            std::fs::read_to_string(aged(&self.log(), age)).unwrap_or_default()
        }
        fn count(&self) -> usize {
            std::fs::read_dir(&self.0).unwrap().count()
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_new_run_goes_on_with_the_log() {
        let dir = Folder::new("runs");
        for run in ["crashed", "next"] {
            Log::new(dir.log(), 1000).line("T", run, Instant::now());
        }
        assert_eq!(dir.read(0), "T crashed\nT next\n");
    }

    #[test]
    fn the_end_is_kept_within_the_limit() {
        let dir = Folder::new("limit");
        let mut log = Log::new(dir.log(), 100);
        for i in 0..200 {
            log.line("T", &format!("line {i:03}"), Instant::now());
        }
        assert_eq!(dir.count(), OLD + 1);
        // Eleven bytes each, so nine in a file.
        assert!((0..=OLD).all(|age| dir.read(age).len() <= 100));
        let all: String = (0..=OLD).rev().map(|age| dir.read(age)).collect();
        let kept = all.lines().count();
        let expected: String = (200 - kept..200).map(|i| format!("T line {i:03}\n")).collect();
        assert!(kept > OLD * 9);
        assert_eq!(all, expected);
    }

    #[test]
    fn a_large_log_of_before_becomes_an_old_one() {
        let dir = Folder::new("large");
        std::fs::write(dir.log(), "x".repeat(500)).unwrap();
        Log::new(dir.log(), 100).line("T", "new", Instant::now());
        assert_eq!((dir.read(0).as_str(), dir.read(1).len()), ("T new\n", 500));
    }

    #[test]
    fn a_file_that_is_held_is_not_lost_and_does_not_grow_for_ever() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = Folder::new("held");
        std::fs::write(aged(&dir.log(), 1), "old").unwrap();
        let mut log = Log::new(dir.log(), 100);
        log.line("T", "first", Instant::now());
        // Shared for reading and writing, but not for renaming.
        let held = OpenOptions::new().read(true).share_mode(3).open(dir.log()).unwrap();
        for i in 0..100 {
            log.line("T", &format!("line {i:03}"), Instant::now());
            assert!(dir.read(0).len() <= 211);
        }
        assert_eq!((dir.read(1).as_str(), dir.read(2).as_str()), ("", "old"));
        drop(held);
        for i in 100..120 {
            log.line("T", &format!("line {i:03}"), Instant::now());
        }
        assert!(dir.read(0).ends_with("line 119\n") && dir.read(1).contains("line 1"));
        assert_eq!((1..=OLD).filter(|&age| dir.read(age) == "old").count(), 1);
    }

    #[test]
    fn lines_that_take_turns_are_counted() {
        let dir = Folder::new("turns");
        let mut log = Log::new(dir.log(), 1 << 20);
        let start = Instant::now();
        let hour = 3600;
        for s in 0..hour {
            let now = start + Duration::from_secs(s);
            for text in ["attempting to hook", "using helper", "retrying.."] {
                log.line(&format!("{s}"), text, now);
            }
            log.tick(&format!("{s}"), now);
        }
        log.line("X", "another", start + Duration::from_secs(hour));
        log.tell_all("X");
        let text = dir.read(0);
        assert!(text.lines().count() < 80, "{text}");
        assert!(text.contains("X another\n"));
        for line in ["attempting to hook", "using helper", "retrying.."] {
            let mut times = 0;
            for l in text.lines().filter(|l| l.ends_with(line)) {
                times += l.split_once("(repeated ").map_or(1, |(_, n)| n.split(' ').next().unwrap().parse().unwrap());
            }
            assert_eq!(times, hour, "{line}");
        }
        assert!(text.contains("X (repeated ") && text.contains(" times until 3599) using helper"), "{text}");
    }

    #[test]
    fn a_line_that_comes_back_later_is_written_again() {
        let dir = Folder::new("again");
        let mut log = Log::new(dir.log(), 1 << 20);
        let start = Instant::now();
        for _ in 0..SHOWN + 5 {
            log.line("A", "same", start);
        }
        log.tick("B", start + FORGET);
        log.line("C", "same", start + FORGET);
        assert_eq!(dir.read(0), "A same\n".repeat(SHOWN as usize) + "B (repeated 5 times until A) same\nC same\n");
    }

    #[test]
    fn many_different_lines_do_not_lose_a_count() {
        let dir = Folder::new("many");
        let mut log = Log::new(dir.log(), 1 << 20);
        let start = Instant::now();
        for _ in 0..SHOWN + 5 {
            log.line("A", "same", start);
        }
        for i in 0..REMEMBERED * 2 {
            log.line("B", &format!("line {i}"), start + Duration::from_millis(1));
        }
        assert_eq!(log.recent.len(), REMEMBERED);
        assert!(dir.read(0).contains("B (repeated 5 times until A) same\n"));
    }

    #[test]
    fn long_lines_are_cut_between_letters() {
        assert_eq!(cut("short", 8), "short");
        assert_eq!(cut("ñññ", 3), "ñ");
    }

    #[test]
    fn a_log_that_cannot_be_opened_is_tried_again() {
        let dir = Folder::new("missing");
        let path = dir.0.join("not there").join("recorder.log");
        let mut log = Log::new(path.clone(), 100);
        log.line("T", "nowhere", Instant::now());
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        log.line("T", "there", Instant::now());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "T there\n");
    }

    #[test]
    fn a_stuck_disk_is_not_waited_for() {
        let start = Instant::now();
        // Nobody reads: the first fits into the queue, the second does not.
        let (sender, _receiver) = sync_channel(1);
        send_last(&sender, "one", Duration::from_millis(50));
        send_last(&sender, "two", Duration::from_millis(50));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_panic_of_any_thread_is_logged_with_its_place() {
        let dir = Folder::new("panic");
        start(dir.log());
        line("before");
        let ended = std::thread::Builder::new().name("worker".into()).spawn(|| panic!("on purpose")).unwrap().join();
        assert!(ended.is_err());
        let text = dir.read(0);
        let (before, panic) = (text.find("before").unwrap(), text.find("thread 'worker' panicked at").unwrap());
        assert!(before < panic && text.contains("log.rs:") && text.contains("on purpose"), "{text}");
    }
}
