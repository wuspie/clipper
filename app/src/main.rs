//! Clipper records the screen or the game in front all the time, and keeps the last minutes of it
//! when asked. It lives in the tray; the recording itself is a process of its own.
#![windows_subsystem = "windows"]
mod bin;
mod clips;
mod config;
mod detect;
mod doctor;
mod film;
mod frames;
mod glow;
mod icon;
mod lang;
mod look;
mod menu;
mod mp4;
mod net;
mod nlu;
mod panel;
mod popup;
mod recorder;
mod reel;
mod roll;
mod shrink;
mod stock;
mod system;
mod text;
mod trim;
mod update;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpui::{App, AppControl, Appearance, Options, Shortcut, Ui, Window};
use cpui_desktop::{Acquired, GlobalShortcuts, SingleInstance, Tray, TrayEvent, TrayItem, TrayMenu};
use serde_json::json;

use config::{Clip, Config, Rule};
use detect::{Game, Seen, WindowInfo};
use doctor::Level;
use menu::{Menu, Pick};
use popup::{Outcome, Popup};
use recorder::{Elsewhere, Event, Recorder, Segment, Status};
use text as t;

const ID: &str = "io.github.clipper.app";

/// The app was closed to install the version that waits.
static INSTALL: AtomicBool = AtomicBool::new(false);

/// How long closing the app or restarting the recorder is put off at most for what is being written.
const PATIENCE: Duration = Duration::from_secs(120);
/// The recorder reports every second. Clips of one that is silent for this long are not waited for.
const SILENCE: Duration = Duration::from_secs(10);

enum Message {
    Recorder(Event),
    Seen(Seen),
    /// How trimming the clip at this path went, and the new clip.
    Trimmed(PathBuf, Result<trim::Trimmed, String>),
    /// The face of the clip at this path is made, or cannot be.
    Faced(PathBuf),
    /// How the copy for Discord of this number goes.
    Shrunk(u64, shrink::Report),
    Update(update::State),
}

/// A clip saved without its window, until the recorder has told what there is of it.
struct Quick {
    suggested: String,
    /// Seconds in the buffer and what they show.
    marked: Option<(f64, Vec<Segment>)>,
}

/// A clip on its way to a file.
struct Pending {
    title: String,
    tags: Vec<String>,
    sources: Vec<String>,
    /// How many seconds were asked for.
    asked: f64,
    /// Made by the Doctor to look at, not to keep.
    test: bool,
}

/// The user wants the app closed.
struct Quitting {
    since: Instant,
    /// To be run again as administrator.
    admin: bool,
    /// Something had to be waited for, and the user was told.
    waited: bool,
}

struct Toast {
    text: String,
    level: Level,
    until: Instant,
    monitor: [i32; 4],
    placed: bool,
}

pub struct Clipper {
    config: Arc<Mutex<Config>>,
    messages: Receiver<Message>,
    /// Given away when the app starts its threads.
    sender: Option<Sender<Message>>,
    /// For work begun later.
    post: Sender<Message>,
    /// To be woken by threads that are started without a window.
    waker: Option<cpui::Waker>,
    recorder: Option<Recorder>,
    instance: Option<SingleInstance>,
    shortcuts: Option<GlobalShortcuts>,
    hotkey: Option<Shortcut>,
    hotkey_error: Option<String>,
    quick_hotkey: Option<Shortcut>,
    quick_error: Option<String>,
    tray: Option<Tray>,
    /// The icon has the menu of Windows, as its right click could not be taken over.
    plain_menu: bool,
    menu: Option<Menu>,
    /// A clip was chosen in the menu.
    clip_picked: bool,
    status: Option<Status>,
    status_at: Instant,
    fatal: Option<String>,
    monitors: Vec<(String, String)>,
    /// As they were when the recorder last started.
    screens: Vec<system::Screen>,
    microphones: Vec<(String, String)>,
    failed_encoders: Vec<String>,
    /// Loudest sound of each track, and when it was heard.
    sound: [Option<(f32, Instant)>; 4],
    game: Option<Game>,
    /// Another program is in front of it, and the screen is recorded.
    away: bool,
    front: Option<(WindowInfo, bool)>,
    locked: bool,
    elevated: bool,
    popup: Option<Popup>,
    /// The last one after Enter, while it says how saving went.
    leaving: Option<Popup>,
    /// The window to give the keyboard back to.
    before: isize,
    toast: Option<Toast>,
    pending: HashMap<u64, Pending>,
    quick: HashMap<u64, Quick>,
    /// The copy for Discord being made.
    shrink: Option<shrink::Shrink>,
    /// When the last quick clip was asked for.
    quick_at: Option<Instant>,
    next_id: u64,
    test: Option<Result<String, String>>,
    clips: Vec<Clip>,
    library: clips::Library,
    panel: panel::Panel,
    update: update::State,
    /// Asks to look for a new version now.
    ask_update: Option<Sender<()>>,
    /// The user wants the new version, which waits for clips on their way to a file.
    installing: bool,
    quitting: Option<Quitting>,
    /// Since when the recorder is to be restarted, which waits for them too.
    restarting: Option<Instant>,
    /// While it is there, `update` looks again and again whether it is time.
    beat: Option<Arc<()>>,
    background: bool,
}

/// For when Clipper cannot show its own.
fn tray_menu() -> TrayMenu {
    let menu = TrayMenu::new().item(TrayItem::new("clip", t::save_clip())).item(TrayItem::new("open", t::open_clipper()));
    menu.separator().item(TrayItem::new("quit", t::quit()))
}

fn main_options() -> Options {
    Options::new("Clipper").size(760, 720).min_size(600, 460).decorations(false).fonts(look::fonts()).icon(look::icon())
}

impl Clipper {
    fn new(instance: Option<SingleInstance>, background: bool) -> Clipper {
        let (sender, messages) = channel();
        let config = Config::load();
        lang::choose(&config.lang);
        let mut this = Clipper {
            panel: panel::Panel::new(&config),
            config: Arc::new(Mutex::new(config)),
            messages,
            post: sender.clone(),
            waker: None,
            sender: Some(sender),
            recorder: None,
            instance,
            shortcuts: GlobalShortcuts::new(ID).ok(),
            hotkey: None,
            hotkey_error: None,
            quick_hotkey: None,
            quick_error: None,
            tray: None,
            plain_menu: false,
            menu: None,
            clip_picked: false,
            status: None,
            status_at: Instant::now(),
            fatal: None,
            monitors: Vec::new(),
            screens: Vec::new(),
            microphones: Vec::new(),
            failed_encoders: Vec::new(),
            sound: [None; 4],
            game: None,
            away: false,
            front: None,
            locked: false,
            elevated: system::elevated(),
            popup: None,
            leaving: None,
            before: 0,
            toast: None,
            pending: HashMap::new(),
            quick: HashMap::new(),
            shrink: None,
            quick_at: None,
            next_id: 1,
            test: None,
            clips: config::load_clips(),
            library: clips::Library::default(),
            update: update::State::Unknown,
            ask_update: None,
            installing: false,
            quitting: None,
            restarting: None,
            beat: None,
            background,
        };
        this.bind_hotkeys();
        this
    }

    fn config(&self) -> Config {
        self.config.lock().unwrap().clone()
    }

    fn bind_hotkeys(&mut self) {
        let config = self.config();
        let Some(keys) = &self.shortcuts else {
            self.hotkey_error = Some(t::no_hotkeys().into());
            return;
        };
        // Both first, as they may have changed places.
        for old in [self.hotkey.take(), self.quick_hotkey.take()].into_iter().flatten() {
            let _ = keys.unregister(old);
        }
        let bind = |text: &str, name: &str| match Shortcut::parse(text) {
            None => (None, Some(t::no_hotkey(text))),
            Some(s) => match keys.register(s, name) {
                Ok(()) => (Some(s), None),
                Err(e) => (None, Some(t::hotkey_taken(text, e))),
            },
        };
        (self.hotkey, self.hotkey_error) = bind(&config.hotkey, t::save_clip());
        (self.quick_hotkey, self.quick_error) = if config.quick_hotkey.is_empty() { (None, None) } else { bind(&config.quick_hotkey, t::quick_hotkey()) };
    }

    /// Takes new settings into use.
    pub fn apply(&mut self, new: Config) -> Result<(), String> {
        let old = std::mem::replace(&mut *self.config.lock().unwrap(), new.clone());
        if new.lang != old.lang {
            lang::choose(&new.lang);
            if let Some(tray) = self.tray.as_ref().filter(|_| self.plain_menu) {
                tray.set_menu(&tray_menu());
            }
        }
        // What went wrong with it is told in the language of the moment.
        if new.hotkey != old.hotkey || new.quick_hotkey != old.quick_hotkey || new.lang != old.lang {
            self.bind_hotkeys();
        }
        if new.needs_restart(&old) {
            self.restart_recorder();
        }
        if new.games != old.games || new.screen_away != old.screen_away {
            self.send_scene();
        }
        if (new.stock(), new.grid) != (old.stock(), old.grid) {
            self.library.redraw();
        }
        new.save()
    }

    /// Restarts the recorder as soon as no clip can be lost by it.
    fn restart_recorder(&mut self) {
        self.restarting.get_or_insert_with(Instant::now);
        self.restart_in_time();
        if self.restarting.is_some() {
            self.keep_looking();
        }
    }

    fn restart_in_time(&mut self) {
        let Some(since) = self.restarting else { return };
        // What an open save window is about is gone with the recorder as well.
        if self.in_time(since) && (self.writing() || self.popup.as_ref().is_some_and(|p| !p.dead)) {
            return;
        }
        self.restarting = None;
        self.fatal = None;
        self.status = None;
        if let Some(r) = &self.recorder {
            r.restart();
        }
    }

    fn send(&self, command: serde_json::Value) -> bool {
        self.recorder.as_ref().is_some_and(|r| r.send(command))
    }

    fn send_scene(&self) {
        let game = self.game.as_ref().map(|g| {
            let rule = self.config.lock().unwrap().games.get(&g.window.exe().to_lowercase()).map(|r| r.method.clone());
            let method = rule.filter(|m| !m.is_empty()).unwrap_or_else(|| "auto".into());
            // Turned off in the settings, it ends at once: `detect` looks past Clipper's own window.
            let away = self.away && self.config().screen_away;
            json!({ "name": g.name, "window": g.window.obs_window(), "pid": g.window.pid, "method": method, "away": away })
        });
        self.send(json!({ "cmd": "scene", "game": game }));
    }

    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn open_popup(&mut self, app: &mut AppControl<'_>) {
        if let Some(p) = &self.popup {
            app.focus_window(popup::window(p.id));
            return;
        }
        // First of all, so that the clip ends at the press of the key.
        let id = self.new_id();
        let sent = self.send(json!({ "cmd": "mark", "id": id }));
        self.before = system::front_window();
        look::be_boring(self.config().boring);
        let suggested = self.game.as_ref().map_or("Desktop".to_owned(), |g| g.name.clone());
        let mut popup = Popup::new(id, suggested, self.config().buffer_secs.into(), system::monitor_of(self.before), self.config().film, self.config().stock());
        popup.dead = !sent;
        popup.tags = self.known_tags();
        let size = popup.size();
        self.popup = Some(popup);
        // The note of the clip before gives way.
        if let Some(old) = self.leaving.take() {
            app.close_window(popup::window(old.id));
        }
        app.close_window(popup::toast_window());
        app.open_window(popup::window(id), popup::options(t::window_clip(), size, true));
    }

    fn open_menu(&mut self, app: &mut AppControl<'_>, at: (i32, i32)) {
        let keys: Vec<String> = self.hotkey.iter().flat_map(|_| panel::key_names(&self.config.lock().unwrap().hotkey).collect::<Vec<_>>()).collect();
        let menu = Menu::new(self.new_id(), at, keys.join("+"), self.waiting());
        app.open_window(menu::window(menu.id), menu.options());
        if let Some(old) = self.menu.replace(menu) {
            app.close_window(menu::window(old.id));
        }
    }

    /// The version that waits to be installed.
    fn waiting(&self) -> Option<u32> {
        if let update::State::Ready(v) = self.update { Some(v) } else { None }
    }

    pub fn check_update(&mut self) {
        if let Some(ask) = &self.ask_update {
            self.update = update::State::Checking;
            let _ = ask.send(());
        }
    }

    /// Closes the app to install the version that waits, as soon as no clip can be lost by it.
    pub fn install(&mut self) {
        self.installing = true;
        self.keep_looking();
    }

    fn keep_looking(&mut self) {
        let Some(waker) = self.waker.clone().filter(|_| self.beat.is_none()) else { return };
        let beat = Arc::new(());
        let there = Arc::downgrade(&beat);
        self.beat = Some(beat);
        std::thread::spawn(move || {
            while there.strong_count() > 0 {
                waker.wake();
                std::thread::sleep(Duration::from_millis(200));
            }
        });
    }

    /// Whether clips are on their way to a file.
    fn writing(&self) -> bool {
        !self.pending.is_empty() || !self.quick.is_empty()
    }

    fn trimming(&self) -> bool {
        self.library.trim.as_ref().is_some_and(trim::Trim::working)
    }

    fn busy(&self) -> bool {
        self.popup.is_some() || self.writing() || self.shrink.is_some() || self.trimming()
    }

    /// Whether to go on waiting for clips of the recorder, which began at `since`.
    fn in_time(&self, since: Instant) -> bool {
        since.elapsed() < PATIENCE && self.status_at.elapsed() < SILENCE
    }

    /// Closes the app as soon as the clips on their way to a file are in the list, and runs it again
    /// as administrator with `admin`. An open save window is closed without saving. A copy for Discord
    /// is given up, as it can take minutes and be made again.
    pub fn quit(&mut self, admin: bool) {
        if let Some(p) = self.popup.take() {
            self.send(json!({ "cmd": "drop", "id": p.id }));
        }
        match &mut self.quitting {
            Some(q) => q.admin = admin,
            None => self.quitting = Some(Quitting { since: Instant::now(), admin, waited: false }),
        }
        self.keep_looking();
    }

    /// Whether it is time to close the app. Until then the user is told why it is still there.
    fn may_quit(&mut self) -> bool {
        let Some((since, waited)) = self.quitting.as_ref().map(|q| (q.since, q.waited)) else { return false };
        let note = self.toast.as_ref().filter(|t| t.until > Instant::now()).map(|t| t.level);
        if self.in_time(since) && self.writing() || since.elapsed() < PATIENCE && self.trimming() {
            if !waited || note.is_none() {
                // One note tells all, also how saving went.
                self.leaving = None;
                self.notify(t::closing().into(), Level::Waiting);
            }
            self.quitting.iter_mut().for_each(|q| q.waited = true);
            return false;
        }
        // How saving went is to be read first.
        !waited || note.is_none_or(|level| level == Level::Waiting)
    }

    /// The app is not to be closed after all.
    fn stay(&mut self) {
        self.quitting = None;
        self.toast.take_if(|t| t.level == Level::Waiting);
    }

    fn run_as_admin(&mut self) -> bool {
        // Let go of the name first, or the new one would hand over to this and exit.
        drop(self.instance.take());
        std::env::current_exe().is_ok_and(|exe| system::open(&exe, "runas", ""))
    }

    /// Tags of the clips so far, the most used first and, of those, the latest. The one of clips
    /// still to be sorted is not offered.
    fn known_tags(&self) -> Vec<String> {
        let mut known: Vec<(String, usize)> = Vec::new();
        for tag in self.clips.iter().rev().flat_map(|c| &c.tags).filter(|t| *t != clips::INBOX) {
            match known.iter_mut().find(|(t, _)| t == tag) {
                Some((_, n)) => *n += 1,
                None => known.push((tag.clone(), 1)),
            }
        }
        known.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        known.into_iter().map(|k| k.0).collect()
    }

    /// Says how saving the clip `id` went, in its own window if that is still there.
    fn finish(&mut self, id: u64, text: String, level: Level) {
        match self.leaving.as_mut().filter(|p| p.id == id) {
            Some(p) => p.finish(text, level),
            None => self.notify(text, level),
        }
    }

    /// Where to save a clip of `sources`, or of `suggested` if there are none.
    fn clip_path(&self, sources: &[String], suggested: &str, title: &str) -> PathBuf {
        // The last game in it, or else whatever there was.
        let about = sources.iter().rfind(|s| *s != "Desktop").or(sources.last()).map_or(suggested, String::as_str);
        let folder = config::file_name(about);
        let name = config::file_name(&format!("{} {}", system::local_time(), if title.is_empty() { about } else { title }));
        self.config().folder.join(if folder.is_empty() { "Desktop" } else { &folder }).join(format!("{name}.mp4"))
    }

    /// Saves the whole buffer without asking anything. The clip gets the tag of those to be sorted.
    fn save_quick(&mut self) {
        // Twice in a second is meant as once, and the names of the files are by the second.
        if self.quick_at.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.quick_at = Some(Instant::now());
        let id = self.new_id();
        if !self.send(json!({ "cmd": "mark", "id": id })) {
            self.notify(t::not_saved(t::not_running()), Level::Bad);
            return;
        }
        let suggested = self.game.as_ref().map_or("Desktop".to_owned(), |g| g.name.clone());
        self.quick.insert(id, Quick { suggested, marked: None });
    }

    /// The recorder has told all about the moment `id`: what is left is to write it.
    fn write_quick(&mut self, id: u64) {
        let Some(q) = self.quick.remove(&id) else { return };
        let (secs, timeline) = q.marked.unwrap_or((self.config().buffer_secs.into(), Vec::new()));
        let sources = popup::sources(&timeline, secs);
        let path = self.clip_path(&sources, &q.suggested, "");
        // First, as the answer may be that there is no recorder any more.
        self.pending.insert(id, Pending { title: String::new(), tags: vec![clips::INBOX.into()], sources, asked: secs, test: false });
        if !self.send(json!({ "cmd": "save", "id": id, "secs": secs, "path": path, "spare": self.config().other_disks })) {
            self.pending.remove(&id);
            self.notify(t::not_saved(t::not_running()), Level::Bad);
        }
    }

    fn save_clip(&mut self, mut p: Popup) {
        let parsed = p.parsed();
        let secs = p.secs(&parsed);
        let sources = p.marked.as_ref().map(|m| popup::sources(&m.1, secs)).unwrap_or_default();
        let path = self.clip_path(&sources, &p.suggested, &parsed.title);
        let sent = self.send(json!({ "cmd": "save", "id": p.id, "secs": secs, "path": path, "spare": self.config().other_disks }));
        let tags = parsed.tags.into_iter().map(|t| t.0).collect();
        p.leave();
        if sent && !p.dead {
            self.pending.insert(p.id, Pending { title: parsed.title, tags, sources, asked: secs, test: false });
        } else {
            p.finish(t::not_saved(t::not_running()), Level::Bad);
        }
        self.leaving = Some(p);
    }

    fn notify(&mut self, text: String, level: Level) {
        let monitor = system::monitor_of(system::front_window());
        let until = Instant::now() + match level {
            Level::Good => Duration::from_millis(2200),
            // Until what is waited for is there.
            Level::Waiting => PATIENCE,
            _ => Duration::from_secs(6),
        };
        self.toast = Some(Toast { text, level, until, monitor, placed: false });
    }

    pub fn run_test(&mut self) {
        let id = self.new_id();
        self.test = None;
        let path = std::env::temp_dir().join(format!("clipper-test-{}.mp4", std::process::id()));
        if self.send(json!({ "cmd": "mark", "id": id })) && self.send(json!({ "cmd": "save", "id": id, "secs": 5.0, "path": path })) {
            self.pending.insert(id, Pending { title: String::new(), tags: Vec::new(), sources: Vec::new(), asked: 5.0, test: true });
        } else {
            self.test = Some(Err(t::not_running().into()));
        }
    }

    fn testing(&self) -> bool {
        self.pending.values().any(|p| p.test)
    }

    fn on_event(&mut self, event: Event) {
        match event {
            Event::Ready { monitors, microphones, failed_encoders } => {
                self.fatal = None;
                if update::works(&config::base()) {
                    self.notify(t::updated_to(update::VERSION), Level::Good);
                    std::thread::spawn(|| update::clean(&config::base()));
                }
                (self.monitors, self.microphones, self.failed_encoders) = (monitors, microphones, failed_encoders);
                self.screens = system::screens();
                self.send_scene();
                if self.locked {
                    self.send(json!({ "cmd": "pause", "on": true }));
                }
            }
            Event::Status(s) => {
                self.status_at = Instant::now();
                for (slot, db) in self.sound.iter_mut().zip(&s.peaks) {
                    let old = slot.filter(|(_, at)| at.elapsed() < Duration::from_secs(10));
                    *slot = match (old, *db) {
                        (Some((o, at)), Some(d)) if d <= o => Some((o, at)),
                        (_, Some(d)) => Some((d, Instant::now())),
                        (old, None) => old,
                    };
                }
                self.status = Some(s);
            }
            Event::Marked { id, secs, timeline } => {
                if let Some(p) = self.popup.as_mut().filter(|p| p.id == id) {
                    p.marked = Some((secs, timeline));
                } else if let Some(q) = self.quick.get_mut(&id) {
                    q.marked = Some((secs, timeline));
                }
            }
            Event::Frames { id, frames } => {
                let frames = frames.iter().filter_map(|(ago, hex)| film::Frame::new(*ago, hex)).collect::<Vec<_>>();
                match self.popup.as_mut().filter(|p| p.id == id) {
                    Some(p) => p.set_frames(frames),
                    // They come last of what is told of a moment.
                    None => self.write_quick(id),
                }
            }
            Event::Saved { id, path, secs, bytes, elsewhere } => {
                let Some(p) = self.pending.remove(&id) else { return };
                if p.test {
                    self.test = Some(match config::inspect_mp4(&path) {
                        Some((secs, 1, 4)) if secs > 3.0 => Ok(t::test_good(secs, bytes >> 10)),
                        Some((secs, v, a)) => Err(t::test_part(secs, v, a)),
                        None => Err(t::test_unread().into()),
                    });
                    let _ = std::fs::remove_file(path);
                    return;
                }
                // A file that is shorter, as the encoder got stuck or there was less in the buffer, is
                // not told to be as long as asked for.
                let asked = Some(p.asked).filter(|asked| secs > asked - 0.5);
                let clip = Clip { path, title: p.title, tags: p.tags, sources: p.sources, secs, asked, bytes, time: system::local_time(), ..Clip::default() };
                let time = nlu::clock_text(clip.length());
                // Above the folder of the game.
                let folder = clip.path.ancestors().nth(2).unwrap_or(&clip.path).display();
                let (text, level) = match elsewhere {
                    None => (t::saved(time, bytes as f64 / 1048576.0), Level::Good),
                    Some(Elsewhere::Full) => (t::saved_full(folder, time), Level::Warning),
                    Some(Elsewhere::Failed) => (t::saved_elsewhere(folder, time), Level::Warning),
                };
                self.finish(id, text, level);
                if let Err(e) = config::add_clip(&clip) {
                    self.notify(t::not_listed(e), Level::Bad);
                }
                self.new_face(&clip.path, clip.secs);
                self.clips.push(clip);
            }
            Event::SaveFailed { id, error } => {
                if self.pending.remove(&id).is_some_and(|p| p.test) {
                    self.test = Some(Err(t::told(&error)));
                } else {
                    self.finish(id, t::not_saved(t::told(&error)), Level::Bad);
                }
            }
            Event::Fatal { error } => self.fatal = Some(error),
            Event::BadCommand { error } => self.fatal = Some(t::other_recorder(error)),
            Event::Stopped => {
                self.status = None;
                // The next one starts with the settings of the moment.
                self.restarting = None;
                if let Some(p) = &mut self.popup {
                    p.dead = true;
                }
                let lost = self.pending.drain().filter(|(_, p)| !p.test).map(|(id, _)| id);
                let lost: Vec<u64> = lost.chain(self.quick.drain().map(|(id, _)| id)).collect();
                for id in lost {
                    self.finish(id, t::not_saved(t::restarted()), Level::Bad);
                }
            }
        }
    }

    fn on_seen(&mut self, seen: Seen) {
        match seen {
            Seen::Front(window, game) => self.front = Some((window, game)),
            Seen::Game(game) => {
                (self.game, self.away) = (game, false);
                self.send_scene();
            }
            Seen::Away(on) => {
                self.away = on;
                self.send_scene();
            }
            Seen::Locked(on) => {
                self.locked = on;
                self.send(json!({ "cmd": "pause", "on": on }));
            }
        }
    }

    fn mark_as(&mut self, game: bool) -> Result<(), String> {
        let window = match (&self.game, &self.front) {
            (Some(g), _) if !game => &g.window,
            (_, Some((w, _))) => w,
            _ => return Ok(()),
        };
        let mut config = self.config();
        config.games.entry(window.exe().to_lowercase()).or_default().game = game;
        self.apply(config)
    }

    /// Goes to the next way of capturing the game in front, and remembers it.
    fn next_method(&mut self) -> Result<(), String> {
        let Some(g) = &self.game else { return Ok(()) };
        let mut config = self.config();
        let rule = config.games.entry(g.window.exe().to_lowercase()).or_insert_with(|| Rule { game: true, name: g.name.clone(), method: String::new() });
        rule.method = match rule.method.as_str() {
            "" | "auto" => "game",
            "game" => "window",
            "window" => "screen",
            _ => "",
        }
        .into();
        self.apply(config)
    }

    fn toast_ui(&mut self, ui: &mut Ui<'_>) {
        let Some(t) = &mut self.toast else { return ui.close_window() };
        if !t.placed {
            popup::place(ui, t.monitor, popup::TOAST, 0.03, 0.0);
            t.placed = true;
        }
        let left = t.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            self.toast = None;
            return ui.close_window();
        }
        ui.request_repaint_after(left);
        popup::toast(ui, &t.text, t.level);
    }
}

impl App for Clipper {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let window = ui.window();
        if self.popup.as_ref().is_some_and(|p| popup::window(p.id) == window) {
            let Some(mut p) = self.popup.take() else { return };
            match p.show(ui) {
                None => self.popup = Some(p),
                Some(Outcome::Save) => {
                    self.save_clip(p);
                    ui.request_repaint();
                    system::bring_back(self.before);
                }
                Some(outcome) => {
                    ui.close_window();
                    self.send(json!({ "cmd": "drop", "id": p.id }));
                    if outcome == Outcome::Doctor {
                        ui.open_window(Window::MAIN, main_options());
                    } else {
                        system::bring_back(self.before);
                    }
                }
            }
        } else if let Some(p) = self.leaving.as_mut().filter(|p| popup::window(p.id) == window) {
            if p.show(ui).is_some() {
                self.leaving = None;
                ui.close_window();
            } else if p.lets_go(ui) {
                ui.open_window(popup::falling_window(p.id), popup::falling_options());
            }
        } else if let Some(p) = self.leaving.as_mut().filter(|p| popup::falling_window(p.id) == window) {
            if p.fall(ui) {
                ui.close_window();
            }
        } else if let Some(m) = self.menu.as_mut().filter(|m| menu::window(m.id) == window) {
            let Some(pick) = m.show(ui) else { return };
            self.menu = None;
            ui.close_window();
            match pick {
                Pick::Clip => {
                    // Its window is opened by `update`, which this runs.
                    self.clip_picked = true;
                    ui.waker().wake();
                }
                Pick::Open => ui.open_window(Window::MAIN, main_options()),
                Pick::Update => self.install(),
                Pick::Quit => self.quit(false),
                Pick::Nothing => {}
            }
        } else if window == popup::toast_window() {
            self.toast_ui(ui);
        } else if window == Window::MAIN {
            self.panel_ui(ui);
        } else {
            // A save window that is done with.
            ui.close_window();
        }
    }

    fn close_requested(&mut self, window: Window) -> bool {
        if window == Window::MAIN {
            self.rest();
        }
        self.menu.take_if(|m| menu::window(m.id) == window);
        if let Some(p) = self.popup.take_if(|p| popup::window(p.id) == window) {
            self.send(json!({ "cmd": "drop", "id": p.id }));
        }
        true
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        if let Some(sender) = self.sender.take() {
            self.waker = Some(app.waker());
            let (waker, tx) = (app.waker(), sender.clone());
            let report = move |e| {
                let _ = tx.send(Message::Recorder(e));
                waker.wake();
            };
            self.recorder = Some(Recorder::start(self.config.clone(), report));
            let (waker, config) = (app.waker(), self.config.clone());
            std::thread::spawn(move || {
                detect::watch(config, |seen| {
                    let _ = sender.send(Message::Seen(seen));
                    waker.wake();
                });
            });
            let (ask, asked) = channel();
            self.ask_update = Some(ask);
            let (waker, tx, config) = (app.waker(), self.post.clone(), self.config.clone());
            std::thread::spawn(move || {
                update::clean(&config::base());
                update::watch(&config, &asked, |state| {
                    let _ = tx.send(Message::Update(state));
                    waker.wake();
                });
            });
            if let Ok(tray) = Tray::new(ID, &look::icon()) {
                tray.wake_with(app.waker());
                tray.set_tooltip("Clipper");
                self.plain_menu = !menu::take_over(app.waker());
                if self.plain_menu {
                    tray.set_menu(&tray_menu());
                }
                self.tray = Some(tray);
            }
            if !self.background || self.tray.is_none() {
                app.open_window(Window::MAIN, main_options());
            }
        }
        // The key before anything else: the clip ends when it was pressed.
        let (mut clip, mut quick) = (std::mem::take(&mut self.clip_picked), false);
        if let Some(keys) = &self.shortcuts {
            keys.wake_with(app.waker());
            for event in keys.events() {
                match event {
                    cpui_desktop::Event::Pressed(s) if Some(s) == self.quick_hotkey => quick = true,
                    cpui_desktop::Event::Pressed(_) => clip = true,
                    _ => {}
                }
            }
        }
        if quick && self.quitting.is_none() {
            self.save_quick();
        }
        let mut launches = Vec::new();
        if let Some(instance) = &self.instance {
            instance.wake_with(app.waker());
            launches.extend(instance.activations());
        }
        for launch in launches {
            match launch.args().first().and_then(|a| a.to_str()) {
                Some("--clip") => clip = true,
                Some("--quit") => self.quit(false),
                Some("--background") => {}
                _ => {
                    // Started again while this one was about to close.
                    self.stay();
                    app.open_window(Window::MAIN, main_options());
                }
            }
        }
        let events: Vec<_> = self.tray.iter().flat_map(Tray::events).collect();
        for event in events {
            match event {
                TrayEvent::Menu(id) if id == "quit" => self.quit(false),
                TrayEvent::Menu(id) if id == "clip" => clip = true,
                _ => app.open_window(Window::MAIN, main_options()),
            }
        }
        if clip && self.quitting.is_none() {
            self.open_popup(app);
        }
        if let Some(at) = menu::asked() {
            self.open_menu(app, at);
        }
        while let Ok(message) = self.messages.try_recv() {
            match message {
                Message::Recorder(e) => self.on_event(e),
                Message::Seen(s) => self.on_seen(s),
                Message::Trimmed(from, result) => self.on_trimmed(&from, result),
                Message::Faced(path) => self.on_faced(&path),
                Message::Shrunk(id, report) => self.on_shrunk(id, report),
                Message::Update(state) => self.update = state,
            }
        }
        self.restart_in_time();
        if self.may_quit() {
            if self.quitting.take().is_some_and(|q| q.admin) && !self.run_as_admin() {
                self.stay();
                self.panel.error = Some(t::not_admin().into());
            } else {
                self.installing = false;
                app.quit();
            }
        }
        if self.installing && self.quitting.is_none() && !self.busy() && !INSTALL.load(Relaxed) {
            INSTALL.store(true, Relaxed);
            if let Some(r) = &self.recorder {
                r.stop();
            }
            app.quit();
        }
        if !self.installing && self.quitting.is_none() && self.restarting.is_none() {
            self.beat = None;
        }
        if self.toast.as_ref().is_some_and(|t| !t.placed) && self.popup.is_none() {
            app.open_window(popup::toast_window(), popup::toast_options());
        }
    }
}

fn main() -> Result<(), cpui::Error> {
    let background = std::env::args().any(|a| a == "--background");
    let instance = match SingleInstance::acquire(ID) {
        Ok(Acquired::Held(instance)) => Some(instance),
        Ok(Acquired::Forwarded) => return Ok(()),
        Err(_) => None,
    };
    if std::env::args().any(|a| a == "--quit") {
        return Ok(());
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Without the name there may be another one that works with the same files.
    if instance.is_some() && !args.iter().any(|a| a == "--no-update") {
        let start = update::at_start(&config::base(), Config::load().updates);
        if start != update::Start::Usual {
            // The one that is run needs the name.
            drop(instance);
            match start {
                update::Start::Install => update::install(&args),
                _ => _ = update::run(&args),
            }
            return Ok(());
        }
    }
    let options = Options::new("Clipper").appearance(Appearance::Dark).theme(look::theme()).fonts(look::fonts()).app_id(ID).icon(look::icon());
    let done = cpui::run_in_background(options, Clipper::new(instance, background));
    if INSTALL.load(Relaxed) {
        // This process stays until the new version works, and its windows are not to be seen beside it.
        system::close_windows();
        update::install(&[]);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quick_clip_waits_to_be_sorted() {
        let mut app = Clipper::new(None, true);
        app.clips.clear();
        app.quick.insert(7, Quick { suggested: "Desktop".into(), marked: None });
        assert!(app.busy());
        let timeline = vec![Segment { name: "Desktop".into(), from: 90.0, to: 40.0 }, Segment { name: "Minecraft".into(), from: 40.0, to: 0.0 }];
        app.on_event(Event::Marked { id: 7, secs: 90.0, timeline });
        assert_eq!(app.quick[&7].marked.as_ref().map(|m| m.0), Some(90.0));
        // There is no recorder here to write it.
        app.on_event(Event::Frames { id: 7, frames: Vec::new() });
        assert!(app.quick.is_empty() && app.pending.is_empty() && app.toast.as_ref().is_some_and(|t| t.level == Level::Bad));

        let path = app.clip_path(&["Desktop".into(), "Minecraft".into()], "Desktop", "");
        assert!(path.parent().is_some_and(|p| p.ends_with("Minecraft")) && path.to_string_lossy().ends_with(" Minecraft.mp4"));
        assert!(app.clip_path(&[], "Roblox", "Клатч").to_string_lossy().ends_with(" Клатч.mp4"));

        // One that the recorder took with it is told about.
        app.toast = None;
        app.quick.insert(8, Quick { suggested: "Desktop".into(), marked: None });
        app.on_event(Event::Stopped);
        assert!(app.quick.is_empty() && app.toast.is_some_and(|t| t.level == Level::Bad));
    }

    fn pending(test: bool) -> Pending {
        Pending { title: String::new(), tags: Vec::new(), sources: Vec::new(), asked: 5.0, test }
    }

    fn saved(id: u64) -> Event {
        Event::Saved { id, path: std::env::temp_dir().join("clipper-none.mp4"), secs: 5.0, bytes: 1 << 20, elsewhere: None }
    }

    /// As if the note was there for as long as it stays.
    fn read_note(app: &mut Clipper) {
        app.toast.as_mut().unwrap().until = Instant::now();
    }

    #[test]
    fn quitting_waits_for_clips() {
        let mut app = Clipper::new(None, true);
        assert!(!app.may_quit());
        // With nothing to lose there is nothing to wait for, not even an open save window or a copy for
        // Discord.
        app.popup = Some(Popup::new(3, "Desktop".into(), 60.0, [0; 4], false, Default::default()));
        app.shrink = Some(shrink::Shrink::example(5, "", 40));
        app.quit(false);
        assert!(app.popup.is_none() && app.may_quit() && app.toast.is_none());

        let mut app = Clipper::new(None, true);
        app.pending.insert(7, pending(false));
        app.pending.insert(8, pending(false));
        app.quit(false);
        let told = |app: &Clipper| app.toast.as_ref().map(|t| t.level);
        assert!(!app.may_quit() && told(&app) == Some(Level::Waiting));
        app.on_event(saved(7));
        assert!(!app.may_quit() && told(&app) == Some(Level::Good));
        // The note comes back for the other one.
        read_note(&mut app);
        assert!(!app.may_quit() && told(&app) == Some(Level::Waiting));
        app.on_event(Event::SaveFailed { id: 8, error: "the buffer is empty".into() });
        assert!(!app.may_quit() && told(&app) == Some(Level::Bad), "it is to be read");
        read_note(&mut app);
        assert!(app.may_quit());

        // Started again meanwhile.
        app.pending.insert(9, pending(false));
        app.quit(false);
        assert!(!app.may_quit());
        app.stay();
        app.pending.clear();
        assert!(!app.may_quit() && app.toast.is_none_or(|t| t.level != Level::Waiting));
        config::save_clips(&[]).unwrap();
    }

    #[test]
    fn quitting_does_not_wait_for_ever() {
        let Some(long_ago) = Instant::now().checked_sub(PATIENCE) else { return };
        let mut app = Clipper::new(None, true);
        app.quick.insert(7, Quick { suggested: "Desktop".into(), marked: None });
        app.quit(false);
        assert!(!app.may_quit());
        app.quitting.as_mut().unwrap().since = long_ago;
        assert!(app.may_quit());
        app.quitting.as_mut().unwrap().since = Instant::now();
        assert!(!app.may_quit());
        app.status_at = long_ago;
        assert!(app.may_quit(), "the recorder is silent");
    }

    #[test]
    fn a_restart_waits_for_clips() {
        let mut app = Clipper::new(None, true);
        app.fatal = Some("x".into());
        app.restart_recorder();
        assert!(app.restarting.is_none() && app.fatal.is_none());

        app.pending.insert(7, pending(true));
        app.restart_recorder();
        assert!(app.restarting.is_some());
        app.pending.clear();
        app.popup = Some(Popup::new(3, "Desktop".into(), 60.0, [0; 4], false, Default::default()));
        app.restart_in_time();
        assert!(app.restarting.is_some());
        app.popup = None;
        app.restart_in_time();
        assert!(app.restarting.is_none());

        // One that hangs is restarted at once, and one that ended needs no other restart.
        app.pending.insert(8, pending(true));
        app.restart_recorder();
        app.on_event(Event::Stopped);
        assert!(app.restarting.is_none() && app.pending.is_empty());
        let Some(long_ago) = Instant::now().checked_sub(SILENCE) else { return };
        app.pending.insert(9, pending(true));
        app.status_at = long_ago;
        app.restart_recorder();
        assert!(app.restarting.is_none());
    }

    #[test]
    fn a_clip_is_not_told_longer_than_it_is() {
        let mut app = Clipper::new(None, true);
        app.clips.clear();
        for (id, (asked, secs, told)) in [(300.0, 301.4, "5:00"), (300.0, 299.98, "5:00"), (300.0, 292.3, "4:52"), (300.0, 40.0, "0:40")].into_iter().enumerate() {
            let id = id as u64;
            app.pending.insert(id, Pending { title: String::new(), tags: Vec::new(), sources: Vec::new(), asked, test: false });
            app.on_event(Event::Saved { id, path: std::env::temp_dir().join("clipper-none.mp4"), secs, bytes: 1 << 20, elsewhere: None });
            let clip = app.clips.last().unwrap();
            assert_eq!((clip.secs, nlu::clock_text(clip.length()).as_str()), (secs, told));
            assert!(app.toast.as_ref().is_some_and(|t| t.level == Level::Good && t.text.contains(told)));
        }
        config::save_clips(&[]).unwrap();
    }

    #[test]
    fn a_clip_on_another_disk_is_told_about() {
        for (why, told) in [("full", "нет места"), ("failed", "не записать")] {
            let mut app = Clipper::new(None, true);
            app.pending.insert(7, Pending { title: String::new(), tags: Vec::new(), sources: Vec::new(), asked: 5.0, test: false });
            let line = json!({ "ev": "saved", "id": 7, "path": r"Q:\Clipper\Minecraft\a.mp4", "secs": 5.0, "bytes": 1, "elsewhere": why });
            app.on_event(serde_json::from_value(line).unwrap());
            assert!(app.toast.as_ref().is_some_and(|t| t.level == Level::Warning && t.text.contains(told) && t.text.contains(r"Q:\Clipper ")));
            assert!(app.clips.last().unwrap().path.starts_with(r"Q:\Clipper"));
        }
        config::save_clips(&[]).unwrap();
    }

    #[test]
    fn the_tag_of_unsorted_clips_is_not_offered() {
        let mut app = Clipper::new(None, true);
        app.clips = vec![Clip { tags: vec![clips::INBOX.into(), "ace".into()], ..Clip::default() }];
        assert_eq!(app.known_tags(), ["ace"]);
    }
}
