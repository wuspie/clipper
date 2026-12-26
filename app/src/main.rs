//! Clipper records the screen or the game in front all the time, and keeps the last minutes of it
//! when asked. It lives in the tray; the recording itself is a process of its own.
#![windows_subsystem = "windows"]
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
mod roll;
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
use menu::{Menu, Pick};
use popup::{Outcome, Popup};
use recorder::{Event, Recorder, Status};
use text as t;

const ID: &str = "io.github.clipper.app";

/// The app was closed to install the version that waits.
static INSTALL: AtomicBool = AtomicBool::new(false);

enum Message {
    Recorder(Event),
    Seen(Seen),
    /// How trimming the clip at this path went, and the new clip.
    Trimmed(PathBuf, Result<Clip, String>),
    Update(update::State),
}

/// A clip on its way to a file.
struct Pending {
    title: String,
    tags: Vec<String>,
    sources: Vec<String>,
    face: Option<Vec<u8>>,
    /// Made by the Doctor to look at, not to keep.
    test: bool,
}

struct Toast {
    text: String,
    bad: bool,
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
    recorder: Option<Recorder>,
    instance: Option<SingleInstance>,
    shortcuts: Option<GlobalShortcuts>,
    hotkey: Option<Shortcut>,
    hotkey_error: Option<String>,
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
    microphones: Vec<(String, String)>,
    failed_encoders: Vec<String>,
    /// Loudest sound of each track, and when it was heard.
    sound: [Option<(f32, Instant)>; 4],
    game: Option<Game>,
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
            sender: Some(sender),
            recorder: None,
            instance,
            shortcuts: GlobalShortcuts::new(ID).ok(),
            hotkey: None,
            hotkey_error: None,
            tray: None,
            plain_menu: false,
            menu: None,
            clip_picked: false,
            status: None,
            status_at: Instant::now(),
            fatal: None,
            monitors: Vec::new(),
            microphones: Vec::new(),
            failed_encoders: Vec::new(),
            sound: [None; 4],
            game: None,
            front: None,
            locked: false,
            elevated: system::elevated(),
            popup: None,
            leaving: None,
            before: 0,
            toast: None,
            pending: HashMap::new(),
            next_id: 1,
            test: None,
            clips: config::load_clips(),
            library: clips::Library::default(),
            update: update::State::Unknown,
            ask_update: None,
            installing: false,
            background,
        };
        this.bind_hotkey();
        this
    }

    fn config(&self) -> Config {
        self.config.lock().unwrap().clone()
    }

    fn bind_hotkey(&mut self) {
        let text = self.config().hotkey;
        let Some(keys) = &self.shortcuts else {
            self.hotkey_error = Some(t::no_hotkeys().into());
            return;
        };
        if let Some(old) = self.hotkey.take() {
            let _ = keys.unregister(old);
        }
        self.hotkey_error = match Shortcut::parse(&text) {
            None => Some(t::no_hotkey(&text)),
            Some(s) => match keys.register(s, t::save_clip()) {
                Ok(()) => {
                    self.hotkey = Some(s);
                    None
                }
                Err(e) => Some(t::hotkey_taken(&text, e)),
            },
        };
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
        if new.hotkey != old.hotkey || new.lang != old.lang {
            self.bind_hotkey();
        }
        if new.needs_restart(&old) {
            self.restart_recorder();
        }
        if new.games != old.games {
            self.send_scene();
        }
        new.save()
    }

    fn restart_recorder(&mut self) {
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
            json!({ "name": g.name, "window": g.window.obs_window(), "method": method })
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
        let suggested = self.game.as_ref().map_or("Desktop".to_owned(), |g| g.name.clone());
        let mut popup = Popup::new(id, suggested, self.config().buffer_secs.into(), system::monitor_of(self.before), self.config().film);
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
    pub fn install(&mut self, waker: cpui::Waker) {
        if !std::mem::replace(&mut self.installing, true) {
            // `update` looks again and again whether it is time.
            std::thread::spawn(move || {
                loop {
                    waker.wake();
                    std::thread::sleep(Duration::from_millis(200));
                }
            });
        }
    }

    fn busy(&self) -> bool {
        self.popup.is_some() || !self.pending.is_empty() || self.library.trim.as_ref().is_some_and(trim::Trim::working)
    }

    /// Tags of the clips so far, the most used first and, of those, the latest.
    fn known_tags(&self) -> Vec<String> {
        let mut known: Vec<(String, usize)> = Vec::new();
        for tag in self.clips.iter().rev().flat_map(|c| &c.tags) {
            match known.iter_mut().find(|(t, _)| t == tag) {
                Some((_, n)) => *n += 1,
                None => known.push((tag.clone(), 1)),
            }
        }
        known.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        known.into_iter().map(|k| k.0).collect()
    }

    /// Says how saving the clip `id` went, in its own window if that is still there.
    fn finish(&mut self, id: u64, text: String, bad: bool) {
        match self.leaving.as_mut().filter(|p| p.id == id) {
            Some(p) => p.finish(text, bad),
            None => self.notify(text, bad),
        }
    }

    fn save_clip(&mut self, mut p: Popup) {
        let parsed = p.parsed();
        let secs = p.secs(&parsed);
        let sources = p.marked.as_ref().map(|m| popup::sources(&m.1, secs)).unwrap_or_default();
        // The last game in it, or else whatever there was.
        let about = sources.iter().rfind(|s| *s != "Desktop").or(sources.last()).cloned().unwrap_or_else(|| p.suggested.clone());
        let folder = config::file_name(&about);
        let name = config::file_name(&format!("{} {}", system::local_time(), if parsed.title.is_empty() { &about } else { &parsed.title }));
        let path = self.config().folder.join(if folder.is_empty() { "Desktop" } else { &folder }).join(format!("{name}.mp4"));
        let sent = self.send(json!({ "cmd": "save", "id": p.id, "secs": secs, "path": path }));
        let tags = parsed.tags.into_iter().map(|t| t.0).collect();
        p.leave();
        if sent && !p.dead {
            self.pending.insert(p.id, Pending { title: parsed.title, tags, sources, face: p.face(secs), test: false });
        } else {
            p.finish(t::not_saved(t::not_running()), true);
        }
        self.leaving = Some(p);
    }

    fn notify(&mut self, text: String, bad: bool) {
        let monitor = system::monitor_of(system::front_window());
        let until = Instant::now() + Duration::from_millis(if bad { 6000 } else { 2200 });
        self.toast = Some(Toast { text, bad, until, monitor, placed: false });
    }

    pub fn run_test(&mut self) {
        let id = self.new_id();
        self.test = None;
        let path = std::env::temp_dir().join(format!("clipper-test-{}.mp4", std::process::id()));
        if self.send(json!({ "cmd": "mark", "id": id })) && self.send(json!({ "cmd": "save", "id": id, "secs": 5.0, "path": path })) {
            self.pending.insert(id, Pending { title: String::new(), tags: Vec::new(), sources: Vec::new(), face: None, test: true });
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
                    self.notify(t::updated_to(update::VERSION), false);
                    std::thread::spawn(|| update::clean(&config::base()));
                }
                (self.monitors, self.microphones, self.failed_encoders) = (monitors, microphones, failed_encoders);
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
                }
            }
            Event::Frames { id, frames } => {
                if let Some(p) = self.popup.as_mut().filter(|p| p.id == id) {
                    p.set_frames(frames.iter().filter_map(|(ago, hex)| film::Frame::new(*ago, hex)).collect());
                }
            }
            Event::Saved { id, path, secs, bytes } => {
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
                self.finish(id, t::saved(nlu::clock_text(secs), bytes as f64 / 1048576.0), false);
                if let Some(face) = &p.face {
                    // Only a picture for the list.
                    let _ = film::save_face(&path, face);
                }
                let clip = Clip { path, title: p.title, tags: p.tags, sources: p.sources, secs, bytes, time: system::local_time(), ..Clip::default() };
                if let Err(e) = config::add_clip(&clip) {
                    self.notify(t::not_listed(e), true);
                }
                self.clips.push(clip);
            }
            Event::SaveFailed { id, error } => {
                if self.pending.remove(&id).is_some_and(|p| p.test) {
                    self.test = Some(Err(t::told(&error)));
                } else {
                    self.finish(id, t::not_saved(t::told(&error)), true);
                }
            }
            Event::Fatal { error } => self.fatal = Some(error),
            Event::BadCommand { error } => self.fatal = Some(t::other_recorder(error)),
            Event::Stopped => {
                self.status = None;
                if let Some(p) = &mut self.popup {
                    p.dead = true;
                }
                let lost: Vec<u64> = self.pending.drain().filter(|(_, p)| !p.test).map(|(id, _)| id).collect();
                for id in lost {
                    self.finish(id, t::not_saved(t::restarted()), true);
                }
            }
        }
    }

    fn on_seen(&mut self, seen: Seen) {
        match seen {
            Seen::Front(window, game) => self.front = Some((window, game)),
            Seen::Game(game) => {
                self.game = game;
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
            popup::place(ui, t.monitor, popup::TOAST, 0.03);
            t.placed = true;
        }
        let left = t.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            self.toast = None;
            return ui.close_window();
        }
        ui.request_repaint_after(left);
        popup::toast(ui, &t.text, t.bad);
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
                Pick::Update => self.install(ui.waker()),
                Pick::Quit => ui.quit(),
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
        let mut clip = std::mem::take(&mut self.clip_picked);
        if let Some(keys) = &self.shortcuts {
            keys.wake_with(app.waker());
            clip |= keys.events().into_iter().any(|e| matches!(e, cpui_desktop::Event::Pressed(_)));
        }
        if let Some(instance) = &self.instance {
            instance.wake_with(app.waker());
            for launch in instance.activations() {
                match launch.args().first().and_then(|a| a.to_str()) {
                    Some("--clip") => clip = true,
                    Some("--quit") => app.quit(),
                    Some("--background") => {}
                    _ => app.open_window(Window::MAIN, main_options()),
                }
            }
        }
        let events: Vec<_> = self.tray.iter().flat_map(Tray::events).collect();
        for event in events {
            match event {
                TrayEvent::Menu(id) if id == "quit" => app.quit(),
                TrayEvent::Menu(id) if id == "clip" => clip = true,
                _ => app.open_window(Window::MAIN, main_options()),
            }
        }
        if clip {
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
                Message::Update(state) => self.update = state,
            }
        }
        if self.installing && !self.busy() && !INSTALL.load(Relaxed) {
            INSTALL.store(true, Relaxed);
            if let Some(r) = &self.recorder {
                r.stop();
            }
            app.quit();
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
