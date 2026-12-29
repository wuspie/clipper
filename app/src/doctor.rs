//! Looks at everything that has to work for a clip to come out right, and says how to mend it.
use std::time::Duration;

use crate::config::Config;
use crate::detect::{Game, WindowInfo};
use crate::recorder::Status;
use crate::system::Screen;
use crate::text as t;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    Good,
    /// Works, but not as well as it could.
    Warning,
    Bad,
    Waiting,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fix {
    ThisIsAGame,
    NotAGame,
    NextMethod,
    RestartRecorder,
    RunAsAdmin,
    Settings,
    SmallerBuffer,
    Autostart,
}

impl Fix {
    pub fn label(&self) -> &'static str {
        match self {
            Fix::ThisIsAGame => t::this_is_a_game(),
            Fix::NotAGame => t::not_a_game(),
            Fix::NextMethod => t::another_way(),
            Fix::RestartRecorder => t::restart(),
            Fix::RunAsAdmin => t::run_as_admin(),
            Fix::Settings => t::set_up(),
            Fix::SmallerBuffer => t::shrink_buffer(),
            Fix::Autostart => t::turn_on(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Check {
    pub name: &'static str,
    pub level: Level,
    pub text: String,
    pub fix: Option<Fix>,
    /// The track whose loudness goes with it.
    pub track: Option<usize>,
}

pub struct Facts<'a> {
    pub config: &'a Config,
    pub screens: &'a [Screen],
    pub status: Option<&'a Status>,
    /// Since the last word from the recorder.
    pub silent: Duration,
    pub fatal: Option<&'a str>,
    pub restarts: u64,
    pub game: Option<&'a Game>,
    /// The last other program in front, and whether it counts as a game.
    pub front: Option<&'a (WindowInfo, bool)>,
    pub elevated: bool,
    pub hotkey_error: Option<&'a str>,
    /// Of the one that saves at once.
    pub quick_error: Option<&'a str>,
    pub free_bytes: Option<u64>,
    pub autostart: bool,
    /// Loudest sound of each track lately, in dB; `None` where nothing was measured.
    pub sound: [Option<f32>; 4],
}

pub fn method_name(method: &str) -> &'static str {
    match method {
        "game" => t::game_capture(),
        "window" => t::window_capture(),
        "screen" | "away" => t::screen_capture(),
        _ => t::automatic(),
    }
}

pub fn checks(f: &Facts<'_>) -> Vec<Check> {
    let mut out = Vec::new();
    let mut add = |name, level, text: String, fix| {
        let track = [t::all_sound(), t::game_sound(), t::microphone(), "Discord"].iter().position(|t| *t == name);
        out.push(Check { name, level, text, fix, track });
    };
    let status = f.status.filter(|_| f.silent < Duration::from_secs(5));

    match (f.fatal, status) {
        (Some(e), _) => add(t::recorder(), Level::Bad, t::told(e), Some(Fix::RestartRecorder)),
        (None, None) => add(t::recorder(), Level::Waiting, t::starts().into(), None),
        (None, Some(s)) if !s.active => add(t::recorder(), Level::Bad, t::recording_stopped().into(), Some(Fix::RestartRecorder)),
        (None, Some(_)) if f.restarts > 3 => add(t::recorder(), Level::Warning, t::works_restarted(f.restarts), None),
        (None, Some(_)) => add(t::recorder(), Level::Good, t::works().into(), None),
    }

    match (f.game, f.front) {
        (Some(g), _) => add(t::game(), Level::Good, format!("{} · {} · {}", g.name, g.window.exe(), g.why.text()), Some(Fix::NotAGame)),
        (None, Some((w, _))) => add(t::game(), Level::Good, t::no_game(w.exe()), Some(Fix::ThisIsAGame)),
        (None, None) => add(t::game(), Level::Good, t::no_game_screen().into(), None),
    }

    if let Some(s) = status {
        let method = method_name(&s.mode);
        let waited = s.hook_secs.unwrap_or(0);
        let wants_game = f.game.is_some_and(|g| f.config.games.get(&g.window.exe().to_lowercase()).is_none_or(|r| r.method.is_empty() || r.method == "game"));
        if s.paused {
            add(t::picture(), Level::Waiting, t::paused_locked().into(), None);
        } else if s.mode == "hidden" {
            add(t::picture(), Level::Waiting, t::game_hidden().into(), None);
        } else if s.bright.is_some_and(|b| b < 6) {
            add(t::picture(), Level::Warning, t::black(method), f.game.filter(|_| s.mode != "away").map(|_| Fix::NextMethod).or(Some(Fix::Settings)));
        } else if s.mode == "away" {
            add(t::picture(), Level::Good, t::game_away().into(), None);
        } else if wants_game && s.mode != "game" && waited < 20 {
            add(t::picture(), Level::Waiting, t::hooking(method), None);
        } else if wants_game && s.mode != "game" {
            add(t::picture(), Level::Warning, t::not_hooked(method), Some(Fix::NextMethod));
        } else {
            add(t::picture(), Level::Good, t::picture_good(method), f.game.map(|_| Fix::NextMethod));
        }
        if let Some(g) = f.game.filter(|g| g.window.elevated && !f.elevated) {
            add(t::rights(), Level::Bad, t::game_is_admin(&g.name), Some(Fix::RunAsAdmin));
        }

        let soft = s.encoder == "obs_x264";
        let codec = ["av1", "hevc", "h265"].iter().find(|c| s.encoder.contains(*c)).map_or("H.264", |c| if *c == "av1" { "AV1" } else { "HEVC" });
        let by = if s.encoder.contains("nvenc") { "NVIDIA" } else if s.encoder.contains("amf") { "AMD" } else if s.encoder.contains("qsv") { "Intel" } else { t::processor() };
        add(t::encoder(), if soft { Level::Warning } else { Level::Good }, format!("{codec}, {by}"), soft.then_some(Fix::Settings));
        let lost = s.lagged as f64 / s.frames.max(1) as f64 * 100.0;
        if s.frames > 600 && lost > 2.0 {
            add(t::smoothness(), Level::Warning, t::lagging(lost), Some(Fix::Settings));
        }

        let mbits = if s.secs > 1.0 { s.bytes as f64 * 8.0 / s.secs / 1e6 } else { 0.0 };
        let text = t::buffer_state(crate::nlu::clock_text(s.secs), crate::nlu::clock_text(f.config.buffer_secs.into()), s.bytes >> 20, mbits);
        add(t::buffer(), Level::Good, text, None);

        let ram = s.ram >> 20;
        let much = ram > u64::from(f.config.memory(f.screens).1) + 400;
        add(t::memory(), if much { Level::Warning } else { Level::Good }, t::recorder_takes(ram), much.then_some(Fix::SmallerBuffer));
    }

    let sound = |db: Option<f32>| match db {
        Some(db) if db > -60.0 => t::heard(db),
        Some(_) => t::quiet().into(),
        None => t::silence().into(),
    };
    add(t::all_sound(), Level::Good, sound(f.sound[0]), None);
    if f.game.is_some() {
        add(t::game_sound(), if f.sound[1].is_some() { Level::Good } else { Level::Waiting }, sound(f.sound[1]), None);
    }
    add(t::microphone(), if f.sound[2].is_some() { Level::Good } else { Level::Warning }, sound(f.sound[2]), f.sound[2].is_none().then_some(Fix::Settings));
    add("Discord", Level::Good, sound(f.sound[3]), None);

    match (f.hotkey_error, f.quick_error) {
        (Some(e), _) => add(t::hotkey(), Level::Bad, e.to_owned(), Some(Fix::Settings)),
        (None, Some(e)) => add(t::hotkey(), Level::Warning, e.to_owned(), Some(Fix::Settings)),
        (None, None) if f.config.quick_hotkey.is_empty() => add(t::hotkey(), Level::Good, f.config.hotkey.clone(), None),
        (None, None) => add(t::hotkey(), Level::Good, format!("{} · {}", f.config.hotkey, f.config.quick_hotkey), None),
    }
    let folder = f.config.folder.display();
    match f.free_bytes.map(|b| b as f64 / 1073741824.0) {
        None => add(t::clip_folder(), Level::Bad, t::folder_gone(folder), Some(Fix::Settings)),
        Some(gb) if gb < 10.0 => add(t::clip_folder(), if gb < 1.0 { Level::Bad } else { Level::Warning }, t::folder_left(folder, gb), Some(Fix::Settings)),
        Some(gb) => add(t::clip_folder(), Level::Good, t::folder_free(folder, gb), None),
    }
    let (level, text) = if f.autostart { (Level::Good, t::autostart_on()) } else { (Level::Warning, t::autostart_off()) };
    add(t::autostart(), level, text.into(), (!f.autostart).then_some(Fix::Autostart));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts<'a>(config: &'a Config, status: Option<&'a Status>) -> Facts<'a> {
        Facts {
            config, screens: &[], status, silent: Duration::ZERO, fatal: None, restarts: 0, game: None, front: None, elevated: false, hotkey_error: None, quick_error: None,
            free_bytes: Some(100 << 30), autostart: true, sound: [Some(-20.0); 4],
        }
    }

    fn level(checks: &[Check], name: &str) -> (Level, Option<Fix>) {
        checks.iter().find(|c| c.name == name).map(|c| (c.level, c.fix.clone())).unwrap()
    }

    #[test]
    fn healthy_and_broken() {
        let config = Config::default();
        let good = Status { active: true, bright: Some(200), mode: "screen".into(), encoder: "obs_nvenc_hevc_tex".into(), ..Status::default() };
        assert!(checks(&facts(&config, Some(&good))).iter().all(|c| c.level == Level::Good));

        let black = Status { bright: Some(0), ..good.clone() };
        assert_eq!(level(&checks(&facts(&config, Some(&black))), "Картинка").0, Level::Warning);

        let taken = checks(&Facts { quick_error: Some("занята"), ..facts(&config, Some(&good)) });
        assert_eq!(level(&taken, "Горячая клавиша"), (Level::Warning, Some(Fix::Settings)));

        let late = Facts { silent: Duration::from_secs(9), ..facts(&config, Some(&good)) };
        assert_eq!(level(&checks(&late), "Рекордер").0, Level::Waiting);

        let game = Game { window: WindowInfo { path: r"C:\g.exe".into(), elevated: true, ..WindowInfo::default() }, name: "G".into(), why: crate::detect::Why::Title };
        let away = Status { mode: "away".into(), hook_secs: Some(60), ..good.clone() };
        assert_eq!(level(&checks(&Facts { game: Some(&game), ..facts(&config, Some(&away)) }), "Картинка"), (Level::Good, None));

        let stuck = Status { mode: "window".into(), hook_secs: Some(60), ..good };
        let all = checks(&Facts { game: Some(&game), ..facts(&config, Some(&stuck)) });
        assert_eq!(level(&all, "Картинка"), (Level::Warning, Some(Fix::NextMethod)));
        assert_eq!(level(&all, "Права"), (Level::Bad, Some(Fix::RunAsAdmin)));
    }
}
