//! A copy of a clip small enough to send in Discord, made by a process of the recorder's program and
//! put on the clipboard. It lies in the folder for temporary files until the next one is made.
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{ChildStdin, Command, Stdio};

use serde::Deserialize;
use serde_json::json;

use crate::config::{Clip, base};
use crate::doctor::Level;
use crate::text as t;
use crate::{Clipper, Message, system};

/// What the process tells, as `recorder/src/shrink.rs` writes it.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "ev", rename_all = "snake_case")]
enum Line {
    Percent { percent: u32 },
    Done { bytes: u64, height: u32 },
    Failed { error: String },
}

#[derive(Debug)]
pub enum Report {
    Percent(u32),
    /// The copy, how large it is, and how high its picture is.
    Ended(Result<(PathBuf, u64, u32), String>),
}

/// A copy being made. It is given up when this is dropped, as the process ends with its stdin.
pub struct Shrink {
    pub id: u64,
    pub title: String,
    pub percent: u32,
    _stdin: Option<ChildStdin>,
}

/// Has a folder of its own for each copy, for one given up may still be on its way out.
fn folder() -> PathBuf {
    std::env::temp_dir().join("Clipper")
}

impl Shrink {
    /// `mb` are millions of bytes, the most the copy may take.
    pub fn start(id: u64, clip: &Clip, mb: u32, tell: impl Fn(Report) + Send + 'static) -> Result<Shrink, String> {
        // The copy before is not needed any more. One that is being sent stays, as it is open.
        for old in fs::read_dir(folder()).into_iter().flatten().flatten() {
            let _ = fs::remove_dir_all(old.path());
        }
        let own = folder().join(format!("{}-{id}", std::process::id()));
        fs::create_dir_all(&own).map_err(|e| e.to_string())?;
        // By its name it is known in the chat.
        let to = own.join(clip.path.file_name().unwrap_or_default());
        let job = json!({ "from": clip.path, "to": to, "notes": own.join("notes"), "secs": clip.secs, "limit": f64::from(mb) * 1e6 });
        let bin = base().join("engine").join("bin").join("64bit");
        let mut command = Command::new(bin.join("clipper-rec.exe"));
        command.arg("--shrink").arg(job.to_string()).current_dir(&bin);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x0800_0000);
        let mut child = command.spawn().map_err(|e| t::recorder_not_started(e))?;
        let (stdin, out) = (child.stdin.take(), child.stdout.take().expect("piped"));
        std::thread::spawn(move || {
            let mut result = Err(t::told("the encoder stopped"));
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                match serde_json::from_str(&line) {
                    Ok(Line::Percent { percent }) => tell(Report::Percent(percent)),
                    Ok(Line::Done { bytes, height }) => result = Ok((to.clone(), bytes, height)),
                    Ok(Line::Failed { error }) => result = Err(t::told(&error)),
                    Err(_) => {}
                }
            }
            let _ = child.wait();
            if result.is_ok() {
                for name in ["notes", "notes.mbtree"] {
                    let _ = fs::remove_file(own.join(name));
                }
            } else {
                let _ = fs::remove_dir_all(&own);
            }
            tell(Report::Ended(result));
        });
        Ok(Shrink { id, title: clip.title.clone(), percent: 0, _stdin: stdin })
    }

    /// One that nothing works on.
    #[cfg(test)]
    pub fn example(id: u64, title: &str, percent: u32) -> Shrink {
        Shrink { id, title: title.into(), percent, _stdin: None }
    }
}

impl Clipper {
    pub fn start_shrink(&mut self, waker: cpui::Waker, clip: &Clip) {
        if self.shrink.is_some() {
            return;
        }
        let id = self.new_id();
        let post = self.post.clone();
        let started = Shrink::start(id, clip, self.config().discord_mb, move |report| {
            let _ = post.send(Message::Shrunk(id, report));
            waker.wake();
        });
        match started {
            Ok(s) => self.shrink = Some(s),
            Err(e) => self.panel.error = Some(t::not_shrunk(e)),
        }
    }

    pub fn on_shrunk(&mut self, id: u64, report: Report) {
        // One given up has nothing to say.
        let Some(s) = self.shrink.as_mut().filter(|s| s.id == id) else { return };
        match report {
            Report::Percent(n) => s.percent = n,
            Report::Ended(result) => {
                self.shrink = None;
                match result {
                    Ok((path, ..)) if !system::copy_file(&path) => self.notify(t::clipboard_taken().into(), Level::Bad),
                    Ok((_, bytes, height)) => self.notify(t::shrunk(bytes as f64 / 1e6, height), Level::Good),
                    Err(e) => self.notify(t::not_shrunk(e), Level::Bad),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_given_up_says_nothing() {
        let mut app = Clipper::new(None, true);
        app.shrink = Some(Shrink::example(5, "Клатч", 0));
        app.on_shrunk(5, Report::Percent(40));
        app.on_shrunk(4, Report::Ended(Err("x".into())));
        assert!(app.shrink.as_ref().is_some_and(|s| s.percent == 40) && app.busy() && app.toast.is_none());
        app.on_shrunk(5, Report::Ended(Err(t::told("the clip is too long for this size"))));
        assert!(app.shrink.is_none() && app.toast.is_some_and(|t| t.level == Level::Bad && t.text.contains("слишком длинный")));
    }

    #[test]
    fn lines_of_the_recorder_are_understood() {
        let read = |l: &str| serde_json::from_str::<Line>(l).unwrap();
        assert_eq!(read(r#"{"ev":"percent","percent":7}"#), Line::Percent { percent: 7 });
        assert_eq!(read(r#"{"bytes":5,"ev":"done","fps":60,"height":720}"#), Line::Done { bytes: 5, height: 720 });
        assert_eq!(read(r#"{"ev":"failed","error":"x"}"#), Line::Failed { error: "x".into() });
    }

    /// Makes a copy of a real clip with the recorder's program, which is looked for in `engine` beside
    /// the tests: `CLIP=file MB=20 cargo test real_shrink -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_shrink() {
        let path = PathBuf::from(std::env::var("CLIP").unwrap());
        let mb = std::env::var("MB").map_or(20, |m| m.parse().unwrap());
        let (secs, _, audio) = crate::config::inspect_mp4(&path).unwrap();
        assert_eq!(audio, 4);
        let (tell, told) = std::sync::mpsc::channel();
        let clip = Clip { path: path.clone(), secs, ..Clip::default() };
        let began = std::time::Instant::now();
        let _working = Shrink::start(1, &clip, mb, move |r| _ = tell.send(r)).unwrap();
        let result = told.into_iter().find_map(|r| if let Report::Ended(r) = r { Some(r) } else { None });
        let (copy, bytes, height) = result.unwrap().unwrap();
        println!("{} {bytes} {height}p {:?}", copy.display(), began.elapsed());
        // Of the sound only the mix is there.
        let (new, video, audio) = crate::config::inspect_mp4(&copy).unwrap();
        assert!((new - secs).abs() < 0.2 && (video, audio) == (1, 1), "{secs} {new} {video} {audio}");
        assert!(bytes <= u64::from(mb) * 1_000_000 && fs::metadata(&copy).unwrap().len() == bytes);
        assert_eq!(copy.file_name(), path.file_name());
        assert_eq!(fs::read_dir(copy.parent().unwrap()).unwrap().count(), 1);
    }
}
