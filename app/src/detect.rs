//! Watches which window is in front and tells games from other programs.
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::config::Config;
use crate::system;
use crate::text as t;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub pid: u32,
    pub path: PathBuf,
    pub title: String,
    pub class: String,
    pub fullscreen: bool,
    pub elevated: bool,
}

impl WindowInfo {
    pub fn exe(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
    /// How OBS names a window.
    pub fn obs_window(&self) -> String {
        let e = |s: &str| s.replace('#', "#22").replace(':', "#3A");
        format!("{}:{}:{}", e(&self.title), e(&self.class), e(&self.exe()))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub window: WindowInfo,
    pub name: String,
    /// Why it counts as a game, for the Doctor.
    pub why: Why,
}

#[derive(Debug)]
pub enum Seen {
    /// Another program came to the front; whether it is a game.
    Front(WindowInfo, bool),
    /// The user has just come to a game, or there is none any more.
    Game(Option<Game>),
    /// The user has gone from the game to another program on the recorded screen, or is back.
    Away(bool),
    Locked(bool),
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn from_wide(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())])
}

pub fn registry_string(root: HKEY, key: &str, name: &str) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = size_of_val(&buf) as u32;
    let code = unsafe { RegGetValueW(root, wide(key).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr().cast(), &mut size) };
    (code == 0).then(|| from_wide(&buf))
}

/// Folders of installed games and the games' names, from Steam and Epic.
#[derive(Default)]
pub struct Installed(Vec<(PathBuf, String, &'static str)>);

/// Steam's own tools, and programs sold there that are not games.
const NOT_GAMES: [&str; 9] = ["wallpaper engine", "steamworks common redistributables", "steamvr", "soundpad", "blender", "obs studio", "lossless scaling", "aseprite", "proton"];

fn vdf_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let mut parts = line.trim().split('"').skip(1).step_by(2);
    (parts.next()?.eq_ignore_ascii_case(key)).then(|| parts.next())?
}

impl Installed {
    pub fn read() -> Installed {
        let mut out = Vec::new();
        let steam = registry_string(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath").map(PathBuf::from);
        if let Some(steam) = steam {
            let list = std::fs::read_to_string(steam.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
            let mut libraries: Vec<PathBuf> = list.lines().filter_map(|l| vdf_value(l, "path")).map(|p| p.replace(r"\\", r"\").into()).collect();
            libraries.push(steam);
            for library in libraries {
                let apps = library.join("steamapps");
                for entry in std::fs::read_dir(&apps).into_iter().flatten().flatten() {
                    if entry.path().extension().is_none_or(|e| e != "acf") {
                        continue;
                    }
                    let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
                    let get = |key| text.lines().find_map(|l| vdf_value(l, key));
                    if let (Some(name), Some(dir)) = (get("name"), get("installdir")) {
                        out.push((apps.join("common").join(dir), name.to_owned(), "Steam"));
                    }
                }
            }
        }
        let data = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_default();
        for entry in std::fs::read_dir(data.join("Epic/EpicGamesLauncher/Data/Manifests")).into_iter().flatten().flatten() {
            let item = std::fs::read(entry.path()).ok().and_then(|t| serde_json::from_slice::<serde_json::Value>(&t).ok());
            let Some(item) = item else { continue };
            if let (Some(name), Some(dir)) = (item["DisplayName"].as_str(), item["InstallLocation"].as_str()) {
                out.push((dir.into(), name.to_owned(), "Epic"));
            }
        }
        Installed(out)
    }

    fn find(&self, exe: &Path) -> Option<(&str, &'static str)> {
        let norm = |p: &Path| p.to_string_lossy().to_lowercase().replace('/', "\\");
        let exe = norm(exe);
        let hit = self.0.iter().find(|(dir, ..)| exe.strip_prefix(&norm(dir)).is_some_and(|rest| rest.starts_with('\\')));
        hit.map(|(_, name, store)| (name.as_str(), *store))
    }
}

/// Programs that fill the screen without being games.
const APPS: [&str; 52] = [
    "explorer.exe", "chrome.exe", "firefox.exe", "msedge.exe", "opera.exe", "brave.exe", "vivaldi.exe", "zen.exe", "browser.exe", "arc.exe", "vlc.exe",
    "mpv.exe", "mpc-hc64.exe", "potplayermini64.exe", "code.exe", "zed.exe", "discord.exe", "telegram.exe", "spotify.exe", "steam.exe",
    "steamwebhelper.exe", "epicgameslauncher.exe", "obs64.exe", "applicationframehost.exe", "searchhost.exe", "startmenuexperiencehost.exe",
    "shellexperiencehost.exe", "lockapp.exe", "logonui.exe", "taskmgr.exe", "windowsterminal.exe", "powerpnt.exe", "photos.exe", "mstsc.exe",
    "parsecd.exe", "moonlight.exe", "blender.exe", "fl64.exe", "devenv.exe", "idea64.exe", "claude.exe", "textinputhost.exe",
    "sharex.exe", "snippingtool.exe", "screenclippinghost.exe", "lightshot.exe", "greenshot.exe", "flameshot.exe", "powertoys.exe",
    "powertoys.screenruler.exe", "nvidia overlay.exe", "rainmeter.exe",
];

/// Why a window is taken for a game's.
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    Marked,
    Store(&'static str),
    Title,
    Folder,
    /// The weakest reason. An overlay may look the same for a moment, so it has to last, and it
    /// takes no place of a game that is running.
    Guess,
}

impl Why {
    pub fn text(&self) -> String {
        match self {
            Why::Marked => t::why_marked().into(),
            Why::Store(store) => t::why_store(store),
            Why::Title => t::why_title().into(),
            Why::Folder => t::why_folder().into(),
            Why::Guess => t::why_guess().into(),
        }
    }
}

/// How long a guess has to last.
const LASTS: Duration = Duration::from_secs(5);

const GAME_FOLDERS: [&str; 6] = [r"\riot games\", r"\xboxgames\", r"\gog galaxy\games\", r"\ubisoft game launcher\games\", r"\ea games\", r"\roblox\versions\"];

/// The name and the reason, if the window is a game's.
pub fn classify(w: &WindowInfo, config: &Config, installed: &Installed, description: impl Fn(&Path) -> Option<String>) -> Option<(String, Why)> {
    let exe = w.exe().to_lowercase();
    if exe.is_empty() || exe == "clipper.exe" {
        return None;
    }
    let guess = || description(&w.path).filter(|d| d.len() > 1).or_else(|| Some(w.title.clone()).filter(|t| !t.is_empty())).unwrap_or_else(|| exe.trim_end_matches(".exe").to_owned());
    let store = installed.find(&w.path);
    if let Some(rule) = config.games.get(&exe) {
        let named = Some(rule.name.clone()).filter(|n| !n.is_empty());
        return rule.game.then(|| (named.or_else(|| store.map(|s| s.0.to_owned())).unwrap_or_else(guess), Why::Marked));
    }
    if let Some((name, store)) = store {
        let lower = name.to_lowercase();
        return (!NOT_GAMES.iter().any(|n| lower.starts_with(n))).then(|| (name.to_owned(), Why::Store(store)));
    }
    if APPS.contains(&exe.as_str()) {
        return None;
    }
    if matches!(exe.as_str(), "javaw.exe" | "java.exe") {
        return w.title.starts_with("Minecraft").then(|| ("Minecraft".into(), Why::Title));
    }
    let path = w.path.to_string_lossy().to_lowercase();
    if GAME_FOLDERS.iter().any(|f| path.contains(f)) && !exe.contains("launcher") && !exe.contains("client") {
        return Some((guess(), Why::Folder));
    }
    let system = path.contains(r"\windows\") || path.contains(r"\windowsapps\");
    (w.fullscreen && !system).then(|| (guess(), Why::Guess))
}

pub fn file_description(path: &Path) -> Option<String> {
    let path = wide(&path.to_string_lossy());
    unsafe {
        let size = GetFileVersionInfoSizeW(path.as_ptr(), null_mut());
        let mut data = vec![0u8; size as usize];
        if size == 0 || GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let (mut p, mut len) = (null_mut(), 0);
        if VerQueryValueW(data.as_ptr().cast(), wide(r"\VarFileInfo\Translation").as_ptr(), &mut p, &mut len) == 0 || len < 4 {
            return None;
        }
        let lang = *p.cast::<[u16; 2]>();
        let key = format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", lang[0], lang[1]);
        if VerQueryValueW(data.as_ptr().cast(), wide(&key).as_ptr(), &mut p, &mut len) == 0 || len == 0 {
            return None;
        }
        Some(from_wide(std::slice::from_raw_parts(p.cast::<u16>(), len as usize)).trim().to_owned())
    }
}

pub fn is_elevated(process: HANDLE) -> bool {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            // Refused only by a process with more rights than ours.
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut n = 0;
        GetTokenInformation(token, TokenElevation, (&raw mut e).cast(), size_of::<TOKEN_ELEVATION>() as u32, &mut n);
        CloseHandle(token);
        e.TokenIsElevated != 0
    }
}

fn window_info(hwnd: HWND) -> Option<WindowInfo> {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut path = [0u16; 1024];
        let mut len = path.len() as u32;
        QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len);
        let elevated = is_elevated(process);
        CloseHandle(process);
        let (mut title, mut class) = ([0u16; 512], [0u16; 256]);
        GetWindowTextW(hwnd, title.as_mut_ptr(), 512);
        GetClassNameW(hwnd, class.as_mut_ptr(), 256);
        let mut rect: RECT = std::mem::zeroed();
        GetWindowRect(hwnd, &mut rect);
        let m = monitor_rect(hwnd);
        let covers = rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom;
        let captioned = GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION;
        Some(WindowInfo {
            hwnd: hwnd as isize,
            pid,
            path: from_wide(&path).into(),
            title: from_wide(&title),
            class: from_wide(&class),
            fullscreen: covers && !captioned,
            elevated,
        })
    }
}

pub fn monitor_rect(hwnd: HWND) -> RECT {
    rect_of(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY) })
}

pub fn rect_of(monitor: HMONITOR) -> RECT {
    unsafe {
        let mut m: MONITORINFO = std::mem::zeroed();
        m.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut m);
        m.rcMonitor
    }
}

/// How long another program has to be in front before the game is left for it. Some windows come
/// forward only for a moment.
const SETTLES: Duration = Duration::from_millis(250);

/// Whether the user is away from the game.
#[derive(Default)]
struct Focus {
    away: bool,
    /// Since when another program has been in front.
    since: Option<Instant>,
}

impl Focus {
    /// Takes in whether another program is in front, and tells whether `away` has changed. Coming back
    /// counts at once.
    fn turn(&mut self, out: bool, now: Instant) -> bool {
        self.since = out.then(|| self.since.unwrap_or(now));
        let away = self.since.is_some_and(|since| now - since >= SETTLES);
        std::mem::replace(&mut self.away, away) != away
    }

    /// Another program is in front, but not for long enough yet.
    fn settles(&self) -> bool {
        self.since.is_some() && !self.away
    }
}

/// Whether going to the window `front` leaves the game for something on the recorded screen. Going to
/// another screen does not: the game can still be seen on its own.
fn leaves(front: &WindowInfo, game: &WindowInfo, config: &Config) -> bool {
    if !config.screen_away || front.pid == game.pid {
        return false;
    }
    // The desktop is one window over all screens.
    if matches!(front.class.as_str(), "Progman" | "WorkerW") {
        return true;
    }
    let screens = system::screens();
    config.screen(&screens).map(|s| &s.id) == system::screen_of(front.hwnd).as_ref()
}

/// Runs for as long as the program does.
pub fn watch(config: Arc<Mutex<Config>>, report: impl Fn(Seen)) {
    // The system posts the event to this thread; looking is done by the loop below.
    unsafe extern "system" fn woken(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {}
    unsafe { SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, null_mut(), Some(woken), 0, 0, WINEVENT_OUTOFCONTEXT) };
    let mut installed = Installed::read();
    let mut current: Option<Game> = None;
    let mut last = WindowInfo::default();
    // Since when a window has been in front that is only guessed to be a game.
    let mut guessed: Option<Instant> = None;
    let mut last_rules = config.lock().unwrap().games.clone();
    let mut locked = false;
    let mut focus = Focus::default();
    // Milliseconds until the next look.
    let mut wait = 1000;
    loop {
        unsafe {
            // Wakes at once when another window comes forward. Once a second it also notices a
            // game ending, or a window that has turned full-screen.
            MsgWaitForMultipleObjects(0, null(), 0, wait, QS_ALLINPUT);
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&msg);
            }
        }
        wait = 1000;
        if current.as_ref().is_some_and(|g| !running(g.window.pid)) {
            current = None;
            focus = Focus::default();
            report(Seen::Game(None));
        }
        let front = window_info(unsafe { GetForegroundWindow() });
        let lock = front.as_ref().is_some_and(|w| matches!(w.exe().to_lowercase().as_str(), "lockapp.exe" | "logonui.exe"));
        if lock != locked && (lock || front.is_some()) {
            locked = lock;
            report(Seen::Locked(locked));
        }
        let Some(front) = front.filter(|w| !lock && w.exe().to_lowercase() != "clipper.exe" && !w.path.as_os_str().is_empty()) else { continue };
        let snapshot = config.lock().unwrap().clone();
        let out = current.as_ref().is_some_and(|g| leaves(&front, &g.window, &snapshot));
        if focus.turn(out, Instant::now()) {
            report(Seen::Away(focus.away));
        }
        if focus.settles() {
            wait = 50;
        }
        let same = (front.pid, front.fullscreen, &front.title) == (last.pid, last.fullscreen, &last.title);
        let rules_changed = snapshot.games != last_rules;
        if rules_changed && let Some(g) = &current {
            // A rule for the running game counts even while Clipper's own window is in front.
            let verdict = classify(&g.window, &snapshot, &installed, file_description);
            if verdict.is_none() {
                current = None;
                focus = Focus::default();
                report(Seen::Game(None));
            }
        }
        let stays = front.pid == last.pid && front.fullscreen == last.fullscreen;
        let ripe = stays && guessed.is_some_and(|since| since.elapsed() >= LASTS);
        if same && !rules_changed && !ripe {
            continue;
        }
        if front.path != last.path {
            installed = Installed::read();
        }
        last_rules = snapshot.games.clone();
        last = front.clone();
        let verdict = classify(&front, &snapshot, &installed, file_description);
        report(Seen::Front(front.clone(), verdict.is_some()));
        let guess = verdict.as_ref().is_some_and(|v| v.1 == Why::Guess) && current.as_ref().is_none_or(|g| g.window.pid != front.pid);
        guessed = (guess && !ripe && current.is_none()).then(|| guessed.filter(|_| stays).unwrap_or_else(Instant::now));
        if guess && (!ripe || current.is_some()) {
            continue;
        }
        if let Some((name, why)) = verdict {
            let changed = current.as_ref().is_none_or(|g| g.window.pid != front.pid || g.name != name) || rules_changed;
            let game = Game { window: front, name, why };
            current = Some(game.clone());
            focus = Focus::default();
            if changed {
                report(Seen::Game(Some(game)));
            }
        }
    }
}

fn running(pid: u32) -> bool {
    unsafe {
        let p = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if p.is_null() {
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let alive = WaitForSingleObject(p, 0) == WAIT_TIMEOUT;
        CloseHandle(p);
        alive
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::Rule;

    fn window(path: &str, title: &str, fullscreen: bool) -> WindowInfo {
        WindowInfo { path: path.into(), title: title.into(), fullscreen, ..WindowInfo::default() }
    }

    fn name(w: &WindowInfo, config: &Config) -> Option<String> {
        let installed = Installed(vec![
            (r"D:\Steam/steamapps\common\Lethal Company".into(), "Lethal Company".into(), "Steam"),
            (r"D:\Steam\steamapps\common\wallpaper_engine".into(), "Wallpaper Engine".into(), "Steam"),
        ]);
        classify(w, config, &installed, |_| None).map(|v| v.0)
    }

    #[test]
    fn games_and_other_programs() {
        let c = Config::default();
        assert_eq!(name(&window(r"d:\steam\steamapps\common\Lethal Company\Lethal Company.exe", "", false), &c).as_deref(), Some("Lethal Company"));
        assert_eq!(name(&window(r"D:\Steam\steamapps\common\Lethal Company 2\x.exe", "x", false), &c), None);
        assert_eq!(name(&window(r"D:\Steam\steamapps\common\wallpaper_engine\w.exe", "", true), &c), None);
        assert_eq!(name(&window(r"C:\Program Files\Google\chrome.exe", "YouTube", true), &c), None);
        assert_eq!(name(&window(r"C:\Games\Foo\foo.exe", "Foo", true), &c).as_deref(), Some("Foo"));
        assert_eq!(name(&window(r"C:\Games\Foo\foo.exe", "Foo", false), &c), None);
        assert_eq!(name(&window(r"C:\jdk\javaw.exe", "Minecraft 1.21", false), &c).as_deref(), Some("Minecraft"));
    }

    #[test]
    fn a_glance_away_from_the_game_does_not_count() {
        let (mut focus, start) = (Focus::default(), Instant::now());
        assert!(!focus.turn(true, start) && focus.settles());
        assert!(!focus.turn(false, start + SETTLES / 2) && !focus.settles());
        // Counted anew.
        assert!(!focus.turn(true, start + SETTLES) && !focus.away);
        assert!(focus.turn(true, start + SETTLES * 2) && focus.away && !focus.settles());
        assert!(!focus.turn(true, start + SETTLES * 3) && focus.away);
        // Back at once.
        assert!(focus.turn(false, start + SETTLES * 3) && !focus.away);
    }

    #[test]
    fn the_game_is_left_only_if_the_user_wants_it() {
        let game = WindowInfo { pid: 1, ..WindowInfo::default() };
        let desktop = WindowInfo { pid: 2, class: "Progman".into(), ..WindowInfo::default() };
        let mut config = Config::default();
        assert!(!leaves(&desktop, &game, &config));
        config.screen_away = true;
        assert!(leaves(&desktop, &game, &config));
        // Another window of the game.
        assert!(!leaves(&WindowInfo { pid: 1, ..desktop }, &game, &config));
    }

    #[test]
    fn the_users_word_wins() {
        let mut c = Config::default();
        c.games.insert("foo.exe".into(), Rule { game: false, ..Rule::default() });
        c.games.insert("chrome.exe".into(), Rule { game: true, name: "Web game".into(), ..Rule::default() });
        assert_eq!(name(&window(r"C:\Foo\Foo.exe", "Foo", true), &c), None);
        assert_eq!(name(&window(r"C:\chrome.exe", "", false), &c).as_deref(), Some("Web game"));
    }

    #[test]
    fn window_names_for_obs_are_escaped() {
        let w = WindowInfo { class: "Unity".into(), ..window(r"C:\a.exe", "A: #1", false) };
        assert_eq!(w.obs_window(), "A#3A #221:Unity:a.exe");
    }

    #[test]
    fn steam_files() {
        assert_eq!(vdf_value("\t\"path\"\t\t\"D:\\\\Steam\"", "path"), Some(r"D:\\Steam"));
        assert_eq!(vdf_value("\"name\" \"X\"", "path"), None);
    }
}
