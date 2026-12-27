//! Pictures out of a saved clip, decoded by a process of the recorder's program started for one
//! clip. What is being recorded has nothing to do with it.
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use serde_json::json;

use crate::config::base;
use crate::film::{self, Frame};

/// The process, asked for one picture at a time.
pub struct Source(Child);

impl Source {
    pub fn start(clip: &Path) -> std::io::Result<Source> {
        let bin = base().join("engine").join("bin").join("64bit");
        let mut command = Command::new(bin.join("clipper-rec.exe"));
        command.arg("--frames").arg(clip).current_dir(&bin);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x0800_0000);
        command.spawn().map(Source)
    }

    /// The brightness of what is shown at `at` seconds, `size` pixels large.
    pub fn grey(&mut self, at: f64, (w, h): (usize, usize)) -> Option<Vec<u8>> {
        writeln!(self.0.stdin.as_mut()?, "{}", json!({ "at": at, "w": w, "h": h })).ok()?;
        let out = self.0.stdout.as_mut()?;
        let mut size = [0; 8];
        out.read_exact(&mut size).ok()?;
        if size != [(w as u32).to_le_bytes(), (h as u32).to_le_bytes()].concat()[..] {
            return None;
        }
        let mut grey = vec![0; w * h];
        out.read_exact(&mut grey).ok()?;
        Some(grey)
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The face of a clip on its way out of the file, which is open meanwhile.
pub struct Making {
    pub clip: PathBuf,
    closed: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

impl Making {
    /// `done` is called once the file is let go of, whether there is a face or not.
    pub fn start(clip: &Path, secs: f64, done: impl FnOnce() + Send + 'static) -> Making {
        let closed = Arc::<AtomicBool>::default();
        let (theirs, path) = (closed.clone(), clip.to_owned());
        let thread = std::thread::spawn(move || {
            let face = Source::start(&path).ok().and_then(|mut source| {
                let moments = film::moments(secs).into_iter().take_while(|_| !theirs.load(Ordering::Acquire));
                film::richest(moments.map_while(|at| source.grey(at, film::FACE)))
            });
            if !theirs.load(Ordering::Acquire) {
                // Only a picture for the list.
                let _ = face.map(|f| film::save_face(&path, &f));
                done();
            }
        });
        Making { clip: clip.to_owned(), closed, thread }
    }

    /// Gives it up and waits until the file is let go of, to rename or remove it.
    pub fn close(self) {
        self.closed.store(true, Ordering::Release);
        let _ = self.thread.join();
    }
}

#[derive(Default)]
struct State {
    /// The moment to show large. Only the latest matters.
    wanted: Option<f64>,
    large: Option<Vec<u8>>,
    /// The pictures of the strip to come: seconds before the end each stands for, and the moment to
    /// decode for it.
    cells: Vec<(f64, f64)>,
    strip: Option<Vec<Frame>>,
    failed: bool,
    closed: bool,
}

/// Decodes on a thread of its own what the window asks for.
pub struct Reader {
    shared: Arc<(Mutex<State>, Condvar)>,
    size: (usize, usize),
    asked: Option<f64>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Reader {
    /// `wake` is called when there is something new. Large pictures are of `size`.
    pub fn start(clip: &Path, size: (usize, usize), wake: impl Fn() + Send + 'static) -> Reader {
        let shared = Arc::<(Mutex<State>, Condvar)>::default();
        let (theirs, clip) = (shared.clone(), clip.to_owned());
        let thread = std::thread::spawn(move || {
            let (state, changed) = &*theirs;
            let worked = work(&clip, size, state, changed, &wake);
            let mut state = state.lock().unwrap();
            if worked.is_none() && !state.closed {
                state.failed = true;
                drop(state);
                wake();
            }
        });
        Reader { shared, size, asked: None, thread: Some(thread) }
    }

    /// One that is closed and decodes nothing.
    pub fn closed() -> Reader {
        Reader { shared: Arc::default(), size: (0, 0), asked: None, thread: None }
    }

    /// Closes it and waits until the file is let go of, to rename or remove it.
    pub fn close(mut self) {
        let thread = self.thread.take();
        drop(self);
        // It has nothing to say that matters by now.
        let _ = thread.map(|t| t.join());
    }

    /// Asks for what is shown at `at`.
    pub fn show(&mut self, at: f64) {
        if self.asked != Some(at) {
            self.asked = Some(at);
            self.shared.0.lock().unwrap().wanted = Some(at);
            self.shared.1.notify_one();
        }
    }

    /// Asks for the pictures of the strip: seconds before the end each stands for, and
    /// the moment to decode for it.
    pub fn fill(&self, cells: Vec<(f64, f64)>) {
        self.shared.0.lock().unwrap().cells = cells;
        self.shared.1.notify_one();
    }

    /// The latest large picture and its size, if there is a new one.
    pub fn take_large(&self) -> Option<((usize, usize), Vec<u8>)> {
        self.shared.0.lock().unwrap().large.take().map(|grey| (self.size, grey))
    }

    pub fn take_strip(&self) -> Option<Vec<Frame>> {
        self.shared.0.lock().unwrap().strip.take()
    }

    pub fn failed(&self) -> bool {
        self.shared.0.lock().unwrap().failed
    }

    /// One that has these and decodes nothing.
    #[cfg(test)]
    pub fn still(size: (usize, usize), large: Option<Vec<u8>>, strip: Vec<Frame>) -> Reader {
        let state = State { failed: large.is_none(), large, strip: Some(strip), ..State::default() };
        Reader { shared: Arc::new((Mutex::new(state), Condvar::new())), size, asked: None, thread: None }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.shared.0.lock().unwrap().closed = true;
        self.shared.1.notify_one();
    }
}

/// Until the reader is closed; `None` if a picture cannot be had.
fn work(clip: &Path, size: (usize, usize), state: &Mutex<State>, changed: &Condvar, wake: &impl Fn()) -> Option<()> {
    let mut source = Source::start(clip).ok()?;
    let mut strip = Vec::new();
    loop {
        let mut s = changed.wait_while(state.lock().unwrap(), |s| !s.closed && s.wanted.is_none() && s.cells.is_empty()).unwrap();
        if s.closed {
            return Some(());
        }
        // The large one first: it is what is being looked at.
        if let Some(at) = s.wanted.take() {
            drop(s);
            let grey = source.grey(at, size)?;
            state.lock().unwrap().large = Some(grey);
            wake();
        } else {
            let (ago, at) = s.cells.remove(0);
            let last = s.cells.is_empty();
            drop(s);
            let grey = source.grey(at, film::COMES)?;
            strip.push(Frame::of(ago, grey));
            if last {
                state.lock().unwrap().strip = Some(std::mem::take(&mut strip));
                wake();
            }
        }
    }
}
