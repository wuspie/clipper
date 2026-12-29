//! Settings and the list of clips, kept beside the program so the folder can be copied whole.
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::mp4::boxes;
use crate::stock::Stock;
use crate::system::Screen;
use crate::text as t;

/// What the user said about a program, by the name of its file in lower case.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub game: bool,
    pub name: String,
    /// `game`, `window` or `screen`; empty picks by itself.
    pub method: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub hotkey: String,
    /// Saves the whole buffer at once, without the window; empty for none.
    pub quick_hotkey: String,
    pub folder: PathBuf,
    /// A clip that cannot be written there goes to another disk; else it is lost.
    pub other_disks: bool,
    /// The most a copy for Discord may take, in millions of bytes.
    pub discord_mb: u32,
    /// Pictures along the buffer in the save window, and its start to drag; else a plain bar.
    pub film: bool,
    /// Whether pictures of clips are in colour: all that older versions know of `stock`.
    pub color: bool,
    /// The film they are shown on, a tag of `Stock::ALL`. It is empty in settings of older versions.
    pub stock: String,
    /// Nothing looks like film: see `look::boring`.
    pub boring: bool,
    /// Clips as cards with large pictures; else as a list.
    pub grid: bool,
    pub buffer_secs: u32,
    pub quality: u8,
    pub codec: String,
    pub height: u32,
    pub fps: u32,
    pub monitor: String,
    pub microphone: String,
    /// Records the screen while a game runs but another program is in front of it.
    pub screen_away: bool,
    pub games: BTreeMap<String, Rule>,
    /// Look for new versions, and install them at the next start.
    pub updates: bool,
    /// A tag of `lang::ALL`; empty follows Windows.
    pub lang: String,
    /// Settings of other versions, which are written back as they are.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl Default for Config {
    fn default() -> Config {
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
        Config {
            hotkey: "alt-f8".into(),
            quick_hotkey: "ctrl-f8".into(),
            folder: home.join("Videos").join("Clipper"),
            other_disks: true,
            discord_mb: 20,
            film: true,
            color: false,
            stock: String::new(),
            boring: false,
            grid: false,
            buffer_secs: 300,
            quality: 1,
            codec: "av1".into(),
            height: 1080,
            fps: 60,
            monitor: String::new(),
            microphone: String::new(),
            screen_away: false,
            games: BTreeMap::new(),
            updates: true,
            lang: String::new(),
            rest: Map::new(),
        }
    }
}

pub fn base() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default()
}

/// The file of the clip list. Tests run side by side, each with a list of its own.
fn clip_list() -> PathBuf {
    let name = if cfg!(test) { format!("clips-{:?}.jsonl", std::thread::current().id()) } else { "clips.jsonl".into() };
    base().join(name)
}

/// The widest picture: more than this some video cards do not encode as H.264, which is what is left
/// when the format asked for fails.
const WIDEST: u32 = 4096;
/// The narrowest one, as encoders have a least width too.
const NARROWEST: u32 = 256;

/// The size to record a screen of `screen` pixels in: `height` tall and with its proportions, or 16:9
/// if they are not known. Only one that would be too wide is made less tall, to keep them.
pub fn picture_size(height: u32, screen: Option<(u32, u32)>) -> (u32, u32) {
    let (w, h) = screen.filter(|(w, h)| *w > 0 && *h > 0).unwrap_or((16, 9));
    let (w, h, tall) = (u64::from(w), u64::from(h), u64::from(height));
    // Encoders want even sides.
    let even = |side: u64| side as u32 / 2 * 2;
    let wide = tall * w / h;
    if wide > u64::from(WIDEST) {
        return (WIDEST, even(u64::from(WIDEST) * h / w).max(2));
    }
    (even(wide).max(NARROWEST), even(tall))
}

impl Config {
    pub fn load() -> Config {
        let path = base().join("clipper.json");
        let Ok(text) = fs::read_to_string(&path) else { return Config::default() };
        serde_json::from_str(&text).unwrap_or_else(|_| {
            // Keep what could not be read, so that nothing the user set is lost.
            let _ = fs::rename(&path, path.with_extension("broken.json"));
            Config::default()
        })
    }

    pub fn save(&self) -> Result<(), String> {
        let path = base().join("clipper.json");
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let temp = path.with_extension("tmp");
        fs::write(&temp, text).and_then(|()| fs::rename(&temp, &path)).map_err(|e| t::config_not_saved(e))
    }

    /// The film for pictures of clips; black and white, as the rest of the look, if none is chosen.
    /// Without film they are black and white or in colour, and the one chosen is kept for later.
    pub fn stock(&self) -> Stock {
        // An older version may have changed the colour since.
        let known = Stock::of(&self.stock).filter(|s| s.is_colored() == self.color);
        known.filter(|_| !self.boring).unwrap_or(if self.color { Stock::Color } else { Stock::Grey })
    }

    pub fn set_stock(&mut self, stock: Stock) {
        (self.color, self.stock) = (stock.is_colored(), stock.tag().into());
    }

    /// The one of `screens` that is recorded. The recorder takes the same: the main one if the one that
    /// was chosen is gone.
    pub fn screen<'a>(&self, screens: &'a [Screen]) -> Option<&'a Screen> {
        screens.iter().find(|s| s.id == self.monitor).or_else(|| screens.iter().find(|s| s.main)).or(screens.first())
    }

    /// The size of the picture when recording begins with these `screens`.
    pub fn picture(&self, screens: &[Screen]) -> (u32, u32) {
        picture_size(self.height, self.screen(screens).map(|s| s.size))
    }

    /// Megabytes the recorder takes with a full buffer: usually, and in the busiest scenes. From
    /// clips of Minecraft and Lethal Company: how much they took, and how that changes with the
    /// quality, the size and the rest.
    pub fn memory(&self, screens: &[Screen]) -> (u32, u32) {
        /// What it takes with nothing in the buffer.
        const ITSELF: f64 = 210.0;
        let mbits = [10.0, 16.0, 25.0][usize::from(self.quality.min(2))];
        let size = match self.height {
            ..=720 => 0.55,
            ..=1080 => 1.0,
            _ => 1.45,
        };
        // Beside a picture of 16:9, by the same rule: twice the pixels take about 1.6 times as much.
        let pixels = |(w, h): (u32, u32)| f64::from(w) * f64::from(h);
        let shape = (pixels(self.picture(screens)) / pixels(picture_size(self.height, None))).powf(0.7);
        let rate = if self.fps <= 30 { 0.65 } else { 1.0 };
        let codec = if self.codec == "h264" { 1.1 } else { 1.0 };
        let most = mbits * size * shape * rate * codec * 1e6 / 8.0 * f64::from(self.buffer_secs) / 1048576.0;
        let round = |mb: f64| ((ITSELF + mb) / 10.0).round() as u32 * 10;
        (round(most / 2.0), round(most))
    }

    /// Whether going from `old` needs the recorder started again.
    pub fn needs_restart(&self, old: &Config) -> bool {
        let key = |c: &Config| (c.buffer_secs, c.quality, c.codec.clone(), c.height, c.fps, c.monitor.clone(), c.microphone.clone());
        key(self) != key(old)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub path: PathBuf,
    pub title: String,
    pub tags: Vec<String>,
    /// Everything recorded in it, oldest first.
    pub sources: Vec<String>,
    /// Of the file, which begins at the keyframe before the start that was asked for.
    pub secs: f64,
    /// How much was asked for when it was saved. Clips of older versions and trimmed ones have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<f64>,
    pub bytes: u64,
    /// Local time, as `2026-12-25 22-30-15`.
    pub time: String,
    /// What other versions noted, which is written back as it is.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl Clip {
    /// The length to tell it by. The file is a little longer than what was asked for, which only its
    /// details tell.
    pub fn length(&self) -> f64 {
        self.asked.unwrap_or(self.secs)
    }
}

pub fn load_clips() -> Vec<Clip> {
    let text = fs::read_to_string(clip_list()).unwrap_or_default();
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

pub fn add_clip(clip: &Clip) -> std::io::Result<()> {
    let mut file = fs::OpenOptions::new().create(true).append(true).open(clip_list())?;
    writeln!(file, "{}", serde_json::to_string(clip)?)
}

/// Writes the whole list anew, so that at no moment there is half of one.
pub fn save_clips(clips: &[Clip]) -> std::io::Result<()> {
    let mut text = String::new();
    for c in clips {
        text += &serde_json::to_string(c)?;
        text.push('\n');
    }
    let file = clip_list();
    let new = file.with_extension("jsonl.new");
    fs::write(&new, text)?;
    fs::rename(new, file)
}

/// `text` as a part of a file name.
pub fn file_name(text: &str) -> String {
    let clean: String = text.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).collect();
    let short: String = clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
    short.trim_matches([' ', '.']).to_owned()
}

/// What is in an MP4 file: seconds, and how many tracks of picture and of sound.
pub fn inspect_mp4(path: &Path) -> Option<(f64, usize, usize)> {
    let find = |data, name: &[u8]| boxes(data).into_iter().find(|(n, _)| *n == name).map(|(_, b)| b);
    // The index comes first in our files, and may be followed by a large body.
    let data = fs::read(path).ok()?;
    let moov = find(&data, b"moov")?;
    let head = find(moov, b"mvhd").filter(|h| h.first() == Some(&0))?;
    let number = |at: usize| Some(f64::from(u32::from_be_bytes(head.get(at..at + 4)?.try_into().ok()?)));
    let secs = number(16)? / number(12)?;
    let kinds: Vec<&[u8]> = boxes(moov)
        .into_iter()
        .filter(|(n, _)| *n == b"trak")
        .filter_map(|(_, t)| find(find(t, b"mdia")?, b"hdlr")?.get(8..12))
        .collect();
    let count = |kind: &[u8]| kinds.iter().filter(|k| **k == kind).count();
    Some((secs, count(b"vide"), count(b"soun")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_film_goes_by_the_colour_of_older_versions() {
        let read = |text: &str| serde_json::from_str::<Config>(text).unwrap();
        assert_eq!((read("{}").stock(), read(r#"{"color":false}"#).stock(), read(r#"{"color":true}"#).stock()), (Stock::Grey, Stock::Grey, Stock::Color));
        for (stock, _) in Stock::ALL {
            let mut c = Config::default();
            c.set_stock(stock);
            assert_eq!(read(&serde_json::to_string(&c).unwrap()).stock(), stock);
        }
        // One of them has turned the colour on or off since, and one yet to come has other films.
        assert_eq!((read(r#"{"color":true,"stock":"sepia"}"#).stock(), read(r#"{"color":false,"stock":"two"}"#).stock()), (Stock::Color, Stock::Grey));
        assert_eq!(read(r#"{"color":true,"stock":"neon"}"#).stock(), Stock::Color);
        // Without film only the colour is left of it, until there is film again.
        for (stock, plain) in [(Stock::Sepia, Stock::Grey), (Stock::Contrast, Stock::Grey), (Stock::Two, Stock::Color)] {
            let mut c = Config { boring: true, ..Config::default() };
            c.set_stock(stock);
            assert_eq!(c.stock(), plain);
            c.boring = false;
            assert_eq!(c.stock(), stock);
        }
    }

    #[test]
    fn memory_follows_the_settings() {
        let mut c = Config::default();
        assert_eq!(c.memory(&[]), (500, 780));
        c.quality = 2;
        assert_eq!(c.memory(&[]), (660, 1100));
        // Of the screen that is recorded.
        let screens = [screen("a", true, (1920, 1080)), screen("b", false, (3440, 1440))];
        assert_eq!(c.memory(&screens), (660, 1100));
        c.monitor = "b".into();
        assert!(c.memory(&screens).0 > 660);
        c.monitor.clear();
        c.fps = 30;
        assert!(c.memory(&[]).0 < 660);
    }

    fn screen(id: &str, main: bool, size: (u32, u32)) -> Screen {
        Screen { id: id.into(), main, size }
    }

    #[test]
    fn the_picture_has_the_proportions_of_the_screen() {
        let of = |screen| [720, 1080, 1440].map(|height| picture_size(height, Some(screen)));
        // 16:9, of which 1366 by 768 only nearly is.
        for screen in [(1920, 1080), (2560, 1440), (3840, 2160), (1366, 768), (1280, 720)] {
            assert_eq!(of(screen), [(1280, 720), (1920, 1080), (2560, 1440)]);
        }
        // 16:10, 21:9 as it is sold, and 32:9, which is too wide at the end.
        assert_eq!(of((1920, 1200)), [(1152, 720), (1728, 1080), (2304, 1440)]);
        assert_eq!(of((3440, 1440)), [(1720, 720), (2580, 1080), (3440, 1440)]);
        assert_eq!(of((2560, 1080)), [(1706, 720), (2560, 1080), (3412, 1440)]);
        assert_eq!(of((5120, 1440)), [(2560, 720), (3840, 1080), (4096, 1152)]);
        // Portrait.
        assert_eq!(of((1080, 1920)), [(404, 720), (606, 1080), (810, 1440)]);
        assert_eq!(of((1200, 1920)), [(450, 720), (674, 1080), (900, 1440)]);
        // Not known, or not a screen anybody has.
        assert_eq!([None, Some((0, 0)), Some((1920, 0))].map(|s| picture_size(1080, s)), [(1920, 1080); 3]);
        for screen in [(1, 60000), (60000, 1), (u32::MAX, u32::MAX), (1921, 1081)] {
            assert!(of(screen).iter().all(|(w, h)| w % 2 == 0 && h % 2 == 0 && (NARROWEST..=WIDEST).contains(w) && *h > 0));
        }
    }

    #[test]
    fn the_picture_is_of_the_screen_that_is_recorded() {
        let mut c = Config::default();
        let screens = [screen("wide", false, (3440, 1440)), screen("main", true, (1920, 1200))];
        assert_eq!((c.picture(&screens), c.picture(&screens[..1]), c.picture(&[])), ((1728, 1080), (2580, 1080), (1920, 1080)));
        c.monitor = "wide".into();
        assert_eq!(c.picture(&screens), (2580, 1080));
        c.monitor = "gone".into();
        assert_eq!(c.picture(&screens), (1728, 1080));
    }

    #[test]
    fn names_are_safe_for_files() {
        assert_eq!(file_name("a/b: \"c\"?  д."), "a b c д");
    }

    /// Checks a clip made by the recorder: `CLIP=file cargo test real_clip -- --ignored`.
    #[test]
    #[ignore]
    fn real_clip() {
        let (secs, video, audio) = inspect_mp4(Path::new(&std::env::var("CLIP").unwrap())).unwrap();
        assert!(secs > 3.0 && (video, audio) == (1, 4), "{secs} {video} {audio}");
    }

    #[test]
    fn old_settings_load_with_new_fields() {
        let c: Config = serde_json::from_str(r#"{"hotkey":"f8"}"#).unwrap();
        assert_eq!((c.hotkey.as_str(), c.buffer_secs), ("f8", 300));
        assert_eq!((c.quick_hotkey.as_str(), c.other_disks), ("ctrl-f8", true));
    }

    #[test]
    fn a_clip_is_told_by_what_was_asked_for() {
        let old = r#"{"path":"a.mp4","title":"","tags":[],"sources":[],"secs":31.4,"bytes":1,"time":""}"#;
        let mut c: Clip = serde_json::from_str(old).unwrap();
        assert_eq!((c.asked, c.length()), (None, 31.4));
        c.asked = Some(30.0);
        let c: Clip = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!((c.secs, c.length()), (31.4, 30.0));
    }

    #[test]
    fn what_is_not_known_is_written_back() {
        let clip = r#"{"path":"a.mp4","title":"","tags":[],"sources":[],"secs":1.0,"bytes":1,"time":"","events":[{"at":1.0,"kind":"death"}]}"#;
        let c: Clip = serde_json::from_str(clip).unwrap();
        assert_eq!(serde_json::to_string(&c).unwrap(), clip);
        let c: Config = serde_json::from_str(r#"{"disabled":["a.js"]}"#).unwrap();
        assert!(serde_json::to_string(&c).unwrap().contains(r#""disabled":["a.js"]"#));
        assert!(Config::default().rest.is_empty());
    }
}
