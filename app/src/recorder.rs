//! Keeps the recorder process running: starts it, passes lines both ways, and starts it again
//! when it ends or stops answering.
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::config::{Config, base};

#[derive(Clone, Debug, Deserialize)]
pub struct Segment {
    pub name: String,
    /// Seconds before the mark.
    pub from: f64,
    pub to: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Status {
    pub timeline: Vec<Segment>,
    pub secs: f64,
    pub bytes: u64,
    pub encoder: String,
    pub mode: String,
    pub game: Option<String>,
    pub hook_secs: Option<u64>,
    pub bright: Option<u8>,
    pub peaks: Vec<Option<f32>>,
    pub paused: bool,
    pub ram: u64,
    pub lagged: u64,
    pub frames: u64,
    pub active: bool,
}

/// Why a clip is not in the folder it was meant for.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Elsewhere {
    /// Its disk is full.
    Full,
    Failed,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "ev", rename_all = "snake_case")]
pub enum Event {
    Ready { monitors: Vec<(String, String)>, microphones: Vec<(String, String)>, failed_encoders: Vec<String> },
    Status(Status),
    Marked { id: u64, secs: f64, timeline: Vec<Segment> },
    /// Small pictures of the buffer: seconds before the mark, and the pixels in hexadecimal.
    Frames { id: u64, frames: Vec<(f64, String)> },
    Saved {
        id: u64,
        path: std::path::PathBuf,
        secs: f64,
        bytes: u64,
        elsewhere: Option<Elsewhere>,
    },
    SaveFailed { id: u64, error: String },
    Fatal { error: String },
    BadCommand { error: String },
    /// Not from the process itself: it ended, and will be started again.
    #[serde(skip)]
    Stopped,
}

/// How long the recorder, once it is to end, goes on for clips on their way to a file. `FINISH` in
/// `recorder/src/main.rs` says the same.
const FINISH: Duration = Duration::from_secs(60);

/// Whether one that was told to end `waited` ago, and was last heard `silent` ago, hangs. It goes on
/// reporting while it writes clips.
fn hangs(waited: Duration, silent: Duration) -> bool {
    waited.min(silent) > Duration::from_secs(5) || waited > FINISH + Duration::from_secs(5)
}

struct Shared {
    child: Mutex<Option<Child>>,
    stdin: Mutex<Option<ChildStdin>>,
    heard: Mutex<Instant>,
    starts: AtomicU64,
    /// Not to be started again.
    stopped: AtomicBool,
}

#[derive(Clone)]
pub struct Recorder(Arc<Shared>);

impl Recorder {
    pub fn start(config: Arc<Mutex<Config>>, report: impl Fn(Event) + Send + 'static) -> Recorder {
        let shared = Arc::new(Shared { child: Mutex::new(None), stdin: Mutex::new(None), heard: Mutex::new(Instant::now()), starts: AtomicU64::new(0), stopped: AtomicBool::new(false) });
        let this = Recorder(shared.clone());
        let watched = this.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(5));
                // It reports every second. Starting may take longer, with a cold disk or a driver.
                if watched.0.heard.lock().unwrap().elapsed() > Duration::from_secs(30) {
                    watched.restart();
                }
            }
        });
        std::thread::spawn(move || {
            let mut delay = 1;
            while !shared.stopped.load(Relaxed) {
                let started = Instant::now();
                *shared.heard.lock().unwrap() = started;
                let snapshot = config.lock().unwrap().clone();
                match spawn(&snapshot) {
                    Ok(mut child) => {
                        shared.starts.fetch_add(1, Relaxed);
                        let out = child.stdout.take().expect("piped");
                        *shared.stdin.lock().unwrap() = child.stdin.take();
                        *shared.child.lock().unwrap() = Some(child);
                        if shared.stopped.load(Relaxed) {
                            // Stopped while it was being started. It ends with its stdin.
                            *shared.stdin.lock().unwrap() = None;
                        }
                        for line in BufReader::new(out).lines().map_while(Result::ok) {
                            *shared.heard.lock().unwrap() = Instant::now();
                            if let Ok(event) = serde_json::from_str(&line) {
                                report(event);
                            }
                        }
                        *shared.stdin.lock().unwrap() = None;
                        if let Some(mut child) = shared.child.lock().unwrap().take() {
                            let _ = child.kill();
                            let _ = child.wait();
                        }
                    }
                    Err(error) => report(Event::Fatal { error }),
                }
                report(Event::Stopped);
                // One that keeps failing is tried less and less often.
                delay = if started.elapsed() > Duration::from_secs(60) { 1 } else { (delay * 2).min(60) };
                if *config.lock().unwrap() != snapshot {
                    delay = 1;
                }
                std::thread::sleep(Duration::from_secs(delay));
            }
        });
        this
    }

    /// False if the recorder is not running.
    pub fn send(&self, command: Value) -> bool {
        let mut stdin = self.0.stdin.lock().unwrap();
        stdin.as_mut().is_some_and(|s| writeln!(s, "{command}").and_then(|()| s.flush()).is_ok())
    }

    /// Kills it, with the clips it writes.
    pub fn restart(&self) {
        *self.0.heard.lock().unwrap() = Instant::now();
        if let Some(child) = self.0.child.lock().unwrap().as_mut() {
            let _ = child.kill();
        }
    }

    /// Ends it for good, and waits for that: its files are about to be replaced. It writes the clips
    /// that are on their way to a file first.
    pub fn stop(&self) {
        self.0.stopped.store(true, Relaxed);
        *self.0.stdin.lock().unwrap() = None;
        let start = Instant::now();
        while self.0.child.lock().unwrap().is_some() {
            let silent = self.0.heard.lock().unwrap().elapsed();
            if hangs(start.elapsed(), silent) {
                self.restart();
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn starts(&self) -> u64 {
        self.0.starts.load(Relaxed)
    }
}

fn spawn(c: &Config) -> Result<Child, String> {
    let bin = base().join("engine").join("bin").join("64bit");
    let logs = base().join("logs");
    let _ = std::fs::create_dir_all(&logs);
    let (width, height) = c.picture(&crate::system::screens());
    let settings = json!({
        "width": width, "height": height, "fps": c.fps, "max_secs": c.buffer_secs,
        "codec": c.codec, "quality": c.quality, "monitor": c.monitor, "microphone": c.microphone,
    });
    Command::new(bin.join("clipper-rec.exe"))
        .arg(settings.to_string())
        .arg(logs.join("recorder.log"))
        .current_dir(&bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(0x0800_0000)
        .spawn()
        .map_err(|e| crate::text::recorder_not_started(e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recorder_that_writes_is_not_taken_for_one_that_hangs() {
        let secs = Duration::from_secs;
        assert!(!hangs(secs(3), secs(20)) && !hangs(secs(40), secs(1)) && !hangs(FINISH, secs(1)));
        assert!(hangs(secs(6), secs(6)) && hangs(FINISH + secs(6), secs(1)));
    }
}
