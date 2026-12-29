//! Records the screen or a game into memory with libobs, and writes the last seconds of it to a
//! file when asked. Controlled by lines of JSON on stdin; reports on stdout. Exits with its parent,
//! once the clips asked for are written.
mod buffer;
mod ffi;
mod frames;
mod log;
mod places;
mod shrink;

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use buffer::{AudioTrack, Moment, Packet, Ring, Streams};
use ffi::*;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum Command {
    /// What to record: a game's window as OBS writes it (`title:class:exe`), or the screen.
    Scene { game: Option<Game> },
    /// Freezes what was recorded up to now under `id`.
    Mark { id: u64 },
    /// Writes the last `secs` of it to `path`, or with `spare` to another disk if that fails.
    Save {
        id: u64,
        secs: f64,
        path: PathBuf,
        #[serde(default)]
        spare: bool,
    },
    Drop { id: u64 },
    /// Records black and silence, as while the session is locked.
    Pause { on: bool },
    Quit,
}

#[derive(Deserialize, Clone)]
struct Game {
    name: String,
    window: String,
    pid: u32,
    /// `auto`, `game`, `window` or `screen`.
    method: String,
    /// Another program is in front of it, and the screen is to be recorded meanwhile.
    #[serde(default)]
    away: bool,
}

impl Game {
    /// Whether what captures this one captures the other as well: the same process, whatever the
    /// title of its window says.
    fn runs_on(&self, other: &Game) -> bool {
        let kind = |g: &Game| g.window.split_once(':').map(|(_, kind)| kind.to_owned());
        self.pid == other.pid && self.method == other.method && kind(self) == kind(other)
    }
}

#[derive(Deserialize)]
struct Config {
    width: u32,
    height: u32,
    fps: u32,
    max_secs: i64,
    codec: String,
    /// 0 small files, 1 balanced, 2 high quality.
    quality: i64,
    monitor: String,
    microphone: String,
}

static RING: Mutex<Option<Ring>> = Mutex::new(None);
static OUTPUT: AtomicPtr<obs_output> = AtomicPtr::new(null_mut());
static FAILED: AtomicBool = AtomicBool::new(false);
/// Loudest sample since the last status of the mix, game, microphone and Discord, as f32 bits.
static PEAKS: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
const TRACKS: [&str; 4] = ["Mix", "Game", "Microphone", "Discord"];
const AUDIO_KBPS: i64 = 160;

fn emit(value: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{value}");
    let _ = out.flush();
}

fn save_failed(id: u64, error: &str) {
    emit(json!({ "ev": "save_failed", "id": id, "error": error }));
    log::line(&format!("clip {id} was not saved: {error}"));
}

fn fatal(error: &str) {
    emit(json!({ "ev": "fatal", "error": error }));
    log::last(&format!("fatal: {error}"));
}

fn c(text: &str) -> CString {
    CString::new(text.replace('\0', "")).expect("no zero bytes")
}

fn text(p: *const c_char) -> String {
    if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
}

struct Data(*mut obs_data);
impl Data {
    fn new() -> Data {
        Data(unsafe { obs_data_create() })
    }
    fn str(self, name: &str, value: &str) -> Data {
        unsafe { obs_data_set_string(self.0, c(name).as_ptr(), c(value).as_ptr()) };
        self
    }
    fn int(self, name: &str, value: i64) -> Data {
        unsafe { obs_data_set_int(self.0, c(name).as_ptr(), value) };
        self
    }
    fn bool(self, name: &str, value: bool) -> Data {
        unsafe { obs_data_set_bool(self.0, c(name).as_ptr(), value) };
        self
    }
}
impl Drop for Data {
    fn drop(&mut self) {
        unsafe { obs_data_release(self.0) }
    }
}

/// The text of a message of libobs, which comes as for `vprintf`.
fn message(format: *const c_char, args: *mut c_void) -> String {
    let mut s = dstr { array: null_mut(), len: 0, capacity: 0 };
    unsafe {
        dstr_vprintf(&mut s, format, args);
        let line = text(s.array);
        bfree(s.array.cast());
        line
    }
}

extern "C" fn on_log(level: c_int, format: *const c_char, args: *mut c_void, _: *mut c_void) {
    if level > 300 {
        return;
    }
    let line = message(format, args);
    // A program that is not running, such as Discord, is looked for all day.
    if line.contains("invalidated.  Retrying") || line.contains("Failed to find window") || line.contains("Device '' failed to start") {
        return;
    }
    log::line(&line);
}

/// libobs cannot go on, and ends the process once this returns.
extern "C" fn on_crash(format: *const c_char, args: *mut c_void, _: *mut c_void) {
    log::last(&format!("libobs crashed: {}", message(format, args)));
}

// The output libobs hands encoded packets to.
extern "C" fn output_name(_: *mut c_void) -> *const c_char {
    c"Clipper".as_ptr()
}
extern "C" fn output_create(_: *mut obs_data, output: *mut obs_output) -> *mut c_void {
    OUTPUT.store(output, Relaxed);
    output.cast()
}
extern "C" fn output_destroy(_: *mut c_void) {}
extern "C" fn output_start(data: *mut c_void) -> bool {
    let output = data.cast::<obs_output>();
    unsafe {
        obs_output_can_begin_data_capture(output, 0)
            && obs_output_initialize_encoders(output, 0)
            && obs_output_begin_data_capture(output, 0)
    }
}
extern "C" fn output_stop(data: *mut c_void, _: u64) {
    unsafe { obs_output_end_data_capture(data.cast()) }
}
extern "C" fn output_packet(_: *mut c_void, packet: *mut encoder_packet) {
    let Some(p) = (unsafe { packet.as_ref() }) else {
        FAILED.store(true, Relaxed);
        return;
    };
    let now = unsafe { os_gettime_ns() } as i64 / 1000;
    let packet = Packet {
        data: unsafe { std::slice::from_raw_parts(p.data, p.size) }.into(),
        pts: p.pts,
        dts: p.dts,
        timebase: i64::from(p.timebase_den) / i64::from(p.timebase_num.max(1)),
        dts_usec: p.dts_usec,
        at: if p.sys_dts_usec > 0 { p.sys_dts_usec } else { now },
        track: p.track_idx,
        video: p.kind == 1,
        keyframe: p.keyframe,
    };
    if let Some(ring) = RING.lock().unwrap().as_mut() {
        ring.push(packet);
    }
}

extern "C" fn on_meter(param: *mut c_void, _: *const f32, peak: *const f32, _: *const f32) {
    let slot = &PEAKS[param as usize];
    let db = unsafe { (*peak).max(*peak.add(1)) };
    if db.is_finite() {
        // Kept above zero, so that zero means nothing was measured.
        let level = (db + 100.0).max(0.0);
        slot.fetch_max(level.to_bits(), Relaxed);
    }
}

fn source(id: &str, name: &str, settings: Data) -> *mut obs_source {
    unsafe { obs_source_create(c(id).as_ptr(), c(name).as_ptr(), settings.0, null_mut()) }
}

const GAME_CHANNEL: u32 = 2;

// The ways of `monitor_capture` to take the screen.
const SCREEN_AUTO: i64 = 0;
const SCREEN_DXGI: i64 = 1;
const SCREEN_WGC: i64 = 2;

/// How to capture the screen on this build of Windows. Windows Graphics Capture, which OBS chooses
/// by itself on laptops with two video cards, draws a yellow border around the screen, and it can
/// be turned off only since build 20348: Windows 10 has no way to. Desktop duplication has none.
fn screen_method(build: u32) -> i64 {
    if build < 20348 { SCREEN_DXGI } else { SCREEN_AUTO }
}

fn windows_build() -> u32 {
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    unsafe {
        let mut version: OSVERSIONINFOW = std::mem::zeroed();
        version.dwOSVersionInfoSize = size_of::<OSVERSIONINFOW>() as u32;
        RtlGetVersion(&mut version);
        version.dwBuildNumber
    }
}

fn program_sound(window: &str) -> Data {
    Data::new().str("window", window).int("priority", 2)
}

/// Adds a source of sound to the `mixers` tracks and measures it as `slot`. It goes away when its
/// channel is given another.
unsafe fn add_sound(slot: usize, id: &str, name: &str, settings: Data, mixers: u32) {
    static METERS: [AtomicPtr<obs_volmeter>; 4] = [const { AtomicPtr::new(null_mut()) }; 4];
    unsafe {
        let s = source(id, name, settings);
        if s.is_null() {
            return;
        }
        obs_source_set_audio_mixers(s, mixers);
        let mut meter = METERS[slot].load(Relaxed);
        if meter.is_null() {
            meter = obs_volmeter_create(2);
            obs_volmeter_add_callback(meter, on_meter, slot as *mut c_void);
            METERS[slot].store(meter, Relaxed);
        }
        obs_volmeter_attach_source(meter, s);
        obs_set_output_source(slot as u32 + 1, s);
        obs_source_release(s);
    }
}

fn list_property(source: &str, property: &str) -> Vec<(String, String)> {
    unsafe {
        let all = obs_get_source_properties(c(source).as_ptr());
        if all.is_null() {
            return Vec::new();
        }
        let p = obs_properties_get(all, c(property).as_ptr());
        let count = if p.is_null() { 0 } else { obs_property_list_item_count(p) };
        let items = (0..count)
            .map(|i| (text(obs_property_list_item_name(p, i)), text(obs_property_list_item_string(p, i))))
            .collect();
        obs_properties_destroy(all);
        items
    }
}

/// A source stretched over the picture, keeping its proportions.
struct Layer {
    source: *mut obs_source,
    item: *mut obs_sceneitem,
}

impl Layer {
    fn new(scene: *mut obs_scene, source: *mut obs_source, size: (u32, u32)) -> Option<Layer> {
        if source.is_null() {
            return None;
        }
        unsafe {
            let item = obs_scene_add(scene, source);
            obs_sceneitem_set_bounds_type(item, 2);
            obs_sceneitem_set_bounds(item, &vec2 { x: size.0 as f32, y: size.1 as f32 });
            Some(Layer { source, item })
        }
    }
    fn show(&self, visible: bool) {
        unsafe { obs_sceneitem_set_visible(self.item, visible) };
    }
    fn raise(&self) {
        unsafe { obs_sceneitem_set_order(self.item, OBS_ORDER_MOVE_TOP) };
    }
    fn lower(&self) {
        unsafe { obs_sceneitem_set_order(self.item, OBS_ORDER_MOVE_BOTTOM) };
    }
    fn has_picture(&self) -> bool {
        unsafe { obs_source_get_width(self.source) > 0 }
    }
    fn remove(self) {
        unsafe {
            obs_sceneitem_remove(self.item);
            obs_source_release(self.source);
        }
    }
}

/// The buffer is as long as asked for; only this keeps it from taking the whole computer.
fn half_of_memory() -> usize {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetPhysicallyInstalledSystemMemory(kilobytes: *mut u64) -> i32;
    }
    let mut kilobytes = 0;
    if unsafe { GetPhysicallyInstalledSystemMemory(&mut kilobytes) } == 0 { 4 << 30 } else { kilobytes as usize * 512 }
}

/// How much is left empty at the left and at the top, in pixels of a picture of `w` by `h`, when all
/// of it is shown in a place of other proportions.
fn margins((w, h): (u32, u32), place: (u32, u32)) -> (f32, f32) {
    let (w, h, pw, ph) = (w as f32, h as f32, place.0 as f32, place.1 as f32);
    let scale = (w / pw).max(h / ph);
    ((pw * scale - w) / 2.0, (ph * scale - h) / 2.0)
}

/// Draws a source small and reads it back, to tell a black picture from a live one.
struct Probe {
    target: *mut gs_texrender,
    stage: *mut gs_stagesurf,
    size: (u32, u32),
}

impl Probe {
    fn new(w: u32, h: u32) -> Probe {
        unsafe {
            obs_enter_graphics();
            let probe = Probe { target: gs_texrender_create(GS_BGRA, 0), stage: gs_stagesurface_create(w, h, GS_BGRA), size: (w, h) };
            obs_leave_graphics();
            probe
        }
    }

    /// The picture as `read` makes it out of its rows of BGRA, with black bars if it has other
    /// proportions.
    fn read<T>(&self, source: *mut obs_source, read: impl FnOnce(&[&[u8]]) -> T) -> Option<T> {
        let mut out = None;
        let (width, height) = self.size;
        unsafe {
            let (w, h) = (obs_source_get_width(source), obs_source_get_height(source));
            if w == 0 || h == 0 {
                return None;
            }
            obs_enter_graphics();
            gs_texrender_reset(self.target);
            if gs_texrender_begin(self.target, width, height) {
                gs_clear(GS_CLEAR_COLOR, &vec4([0.0; 4]), 0.0, 0);
                let (x, y) = margins((w, h), self.size);
                gs_ortho(-x, w as f32 + x, -y, h as f32 + y, -100.0, 100.0);
                obs_source_video_render(source);
                gs_texrender_end(self.target);
                gs_stage_texture(self.stage, gs_texrender_get_texture(self.target));
                let (mut data, mut stride) = (null_mut::<u8>(), 0u32);
                if gs_stagesurface_map(self.stage, &mut data, &mut stride) {
                    let rows: Vec<&[u8]> = (0..height).map(|y| std::slice::from_raw_parts(data.add((y * stride) as usize), width as usize * 4)).collect();
                    out = Some(read(&rows));
                    gs_stagesurface_unmap(self.stage);
                }
            }
            obs_leave_graphics();
        }
        out
    }

    /// The brightest channel of any pixel, 0 to 255.
    fn brightest(&self, source: *mut obs_source) -> Option<u8> {
        self.read(source, |rows| rows.iter().flat_map(|row| row.chunks_exact(4)).map(|p| p[0].max(p[1]).max(p[2])).max())?
    }

    /// A small picture, a quarter of the size on each side: every pixel is the mean of sixteen, so
    /// that fine detail does not turn into noise.
    fn yuv(&self, source: *mut obs_source) -> Option<Vec<u8>> {
        self.read(source, |rows| {
            let mut means = Vec::with_capacity(rows.len() / 4 * self.size.0 as usize / 4);
            for four in rows.chunks_exact(4) {
                for x in (0..self.size.0 as usize * 4).step_by(16) {
                    let mut sum = [0u32; 3];
                    for p in four.iter().flat_map(|row| row[x..x + 16].chunks_exact(4)) {
                        (0..3).for_each(|i| sum[i] += u32::from(p[i]));
                    }
                    means.push(sum.map(|s| s as f32 / 16.0));
                }
            }
            yuv(&means, self.size.0 as usize / 4)
        })
    }
}

/// A picture of pixels of blue, green and red, `w` wide, in YUV 4:2:0 as `frames.rs` has it. Its sides
/// are even.
fn yuv(pixels: &[[f32; 3]], w: usize) -> Vec<u8> {
    let bright = |[b, g, r]: [f32; 3]| 0.0722 * b + 0.7152 * g + 0.2126 * r;
    let mut out: Vec<u8> = pixels.iter().map(|p| bright(*p).round() as u8).collect();
    // Of the blue and of the red.
    for (channel, whole) in [(0, 1.8556), (2, 1.5748)] {
        for two in pixels.chunks_exact(w * 2) {
            for x in (0..w).step_by(2) {
                let difference: f32 = [x, x + 1, x + w, x + w + 1].iter().map(|i| two[*i][channel] - bright(two[*i])).sum();
                out.push((difference / 4.0 / whole + 128.0).round() as u8);
            }
        }
    }
    out
}

/// A picture of what was being recorded at a moment.
struct Shot {
    at: i64,
    yuv: Vec<u8>,
}

struct Mark {
    moment: Moment,
    since: Instant,
    /// Nothing more is waited for.
    whole: bool,
    /// How many seconds to write, where, and whether another disk will do, once it is whole.
    save: Option<(f64, PathBuf, bool)>,
}

/// How long the last pictures of a mark are waited for. The encoder is behind by less than a second,
/// so after this it is stuck.
const LATE: Duration = Duration::from_secs(3);

/// How long a hook that has never given a picture is tried beside the capture of the window. Some
/// games create their picture late.
const HOOK_TRIES: Duration = Duration::from_secs(60);

/// Whether a game should have a hook. With `auto`, one that never `gave` a picture is dropped once
/// the window has been captured for a while, as each try injects into the game again. It gets
/// another while when the window loses its picture or has it back: the game may have opened another
/// window. A minimized game looks the same, so that try ends too. `steady` is how long `mode` has
/// lasted.
fn wants_hook(has: bool, method: &str, gave: bool, mode: &str, steady: Duration) -> bool {
    if method != "auto" || gave || !matches!(mode, "window" | "hidden") {
        return has;
    }
    steady < HOOK_TRIES
}

/// How long the recorder, once it is to end, goes on for clips on their way to a file. `FINISH` in
/// `app/src/recorder.rs` says the same.
const FINISH: Duration = Duration::from_secs(60);

/// The threads that write clips.
#[derive(Default)]
struct Writes(Vec<std::thread::JoinHandle<()>>);

impl Writes {
    fn begin(&mut self, work: impl FnOnce() + Send + 'static) {
        self.0.push(std::thread::spawn(work));
    }

    /// Whether one is still at work. What it has to tell is told before it ends.
    fn any(&mut self) -> bool {
        self.0.retain(|w| !w.is_finished());
        !self.0.is_empty()
    }
}

/// Whether the recorder, which was to end this long ago, has nothing to wait for any more.
fn may_end(ago: Duration, finishing: bool) -> bool {
    !finishing || ago >= FINISH
}

struct Recorder {
    size: (u32, u32),
    fps: u32,
    scene: *mut obs_scene,
    screen: Layer,
    /// The screen lies over the game, which is away.
    screen_raised: bool,
    /// Desktop duplication was asked for and has not given a picture yet.
    screen_untried: bool,
    /// Since when it has been shown without one.
    screen_empty: Option<Instant>,
    game: Option<ActiveGame>,
    probe: Probe,
    camera: Probe,
    shots: Vec<Shot>,
    /// Microseconds between them.
    shot_every: i64,
    paused: bool,
    marks: HashMap<u64, Mark>,
    writes: Writes,
    /// When each thing started being recorded, newest last.
    timeline: Vec<(i64, String)>,
    video: *mut obs_encoder,
    audio: Vec<*mut obs_encoder>,
    encoder: String,
}

struct ActiveGame {
    info: Game,
    since: Instant,
    hook: Option<Layer>,
    /// The hook has given a picture before.
    hook_gave: bool,
    window: Option<Layer>,
    /// Since when the game's own picture has been black.
    black: Option<Instant>,
    mode: &'static str,
    /// Since when, without the time on pause.
    mode_since: Instant,
    /// It has given a picture before.
    seen: bool,
}

fn now_usec() -> i64 {
    unsafe { os_gettime_ns() as i64 / 1000 }
}

impl Recorder {
    fn set_scene(&mut self, game: Option<Game>) {
        let label = game.as_ref().filter(|g| !g.away).map_or("Desktop".to_owned(), |g| g.name.clone());
        if let (Some(new), Some(active)) = (&game, &mut self.game)
            && new.runs_on(&active.info)
        {
            let turned = active.info.away != new.away;
            active.info = new.clone();
            self.show_in_timeline(label);
            if turned {
                self.arrange();
            }
            return;
        }
        if let Some(old) = self.game.take() {
            old.hook.into_iter().chain(old.window).for_each(Layer::remove);
        }
        // Made only while there is a game: without one it would look for it every second.
        unsafe {
            obs_set_output_source(GAME_CHANNEL, null_mut());
            if let Some(g) = &game {
                add_sound(1, "wasapi_process_output_capture", "game-audio", program_sound(&g.window), 0b0010);
                mute(GAME_CHANNEL, self.paused);
            }
        }
        if let Some(info) = game {
            let hook = if info.method == "auto" || info.method == "game" { self.hook_layer(&info.window) } else { None };
            let now = Instant::now();
            let mut active = ActiveGame { info, since: now, hook, hook_gave: false, window: None, black: None, mode: "screen", mode_since: now, seen: false };
            if active.info.method == "window" {
                active.window = self.window_layer(&active.info.window);
            }
            self.game = Some(active);
        }
        self.show_in_timeline(label);
        self.arrange();
    }

    fn show_in_timeline(&mut self, label: String) {
        if self.timeline.last().is_none_or(|(_, last)| *last != label) {
            self.timeline.push((now_usec(), label));
        }
    }

    fn hook_layer(&self, window: &str) -> Option<Layer> {
        let s = Data::new().str("capture_mode", "window").str("window", window).int("priority", 2).bool("capture_cursor", true);
        Layer::new(self.scene, source("game_capture", "game", s), self.size)
    }

    fn window_layer(&self, window: &str) -> Option<Layer> {
        let s = Data::new().str("window", window).int("priority", 2).int("method", 2).bool("cursor", true).bool("client_area", true);
        Layer::new(self.scene, source("window_capture", "window", s), self.size)
    }

    /// Picks the best capture that works: the game, then its window, then the screen. While the game is
    /// away the screen lies over it. The game is captured on below: it is seen until the screen has its
    /// first picture, and is there at once when the user is back, without a new hook.
    fn arrange(&mut self) {
        let mut mode = "screen";
        if let Some(mut game) = self.game.take() {
            let hooked = game.hook.as_ref().is_some_and(Layer::has_picture);
            if hooked {
                game.hook_gave = true;
                let dark = self.probe.brightest(game.hook.as_ref().unwrap().source).is_some_and(|b| b < 6);
                game.black = if dark { game.black.or(Some(Instant::now())) } else { None };
            }
            let black = game.black.is_some_and(|t| t.elapsed() > Duration::from_secs(10));
            let failed = game.since.elapsed() > Duration::from_secs(8) && !hooked;
            if game.info.method == "auto" && game.window.is_none() && (black || failed) {
                game.window = self.window_layer(&game.info.window);
            }
            let windowed = game.window.as_ref().is_some_and(Layer::has_picture);
            if hooked && !(black && windowed) {
                mode = "game";
            } else if windowed {
                mode = "window";
            }
            if mode == "game" && game.info.method == "auto" && game.black.is_none() && let Some(spare) = game.window.take() {
                spare.remove();
            }
            // A game that stops giving a picture is minimized: what is on the screen then was not
            // meant for a clip of it, unless the user asked for that with `away`.
            game.seen |= mode != "screen";
            if mode == "screen" && game.seen {
                mode = "hidden";
            }
            // A capture works only while it is shown, so one still being tried is shown too: it
            // draws nothing until it has a picture. One that gives only black is given up.
            if mode == "window" && black && let Some(hook) = game.hook.take() {
                hook.remove();
                game.black = None;
            }
            // While paused nothing is captured, so that time is no try.
            if mode != game.mode || (self.paused && game.hook.is_some()) {
                game.mode_since = Instant::now();
            }
            if !wants_hook(game.hook.is_some(), &game.info.method, game.hook_gave, mode, game.mode_since.elapsed()) {
                game.hook.take().into_iter().for_each(Layer::remove);
            } else if game.hook.is_none() {
                game.hook = self.hook_layer(&game.info.window);
                // Below the window, so that a black picture does not cover it.
                if let Some(hook) = &game.hook {
                    hook.lower();
                }
            }
            for layer in game.hook.iter().chain(&game.window) {
                layer.show(!self.paused);
            }
            game.mode = mode;
            self.game = Some(game);
        }
        let away = self.game.as_ref().is_some_and(|g| g.info.away);
        // Each time, as captures of the game made meanwhile come on top.
        if away {
            self.screen.raise();
        } else if self.screen_raised {
            self.screen.lower();
        }
        self.screen_raised = away;
        // Not kept running while the user plays: that may slow down a full-screen game.
        let shown = (mode == "screen" || away) && !self.paused;
        self.screen.show(shown);
        self.check_screen(shown);
    }

    /// Desktop duplication cannot take a screen that belongs to another video card. Such a screen
    /// is captured with the border, as that is better than a black clip.
    fn check_screen(&mut self, shown: bool) {
        if !self.screen_untried {
            return;
        }
        if self.screen.has_picture() {
            self.screen_untried = false;
        } else if !shown {
            self.screen_empty = None;
        } else if self.screen_empty.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(8) {
            self.screen_untried = false;
            unsafe { obs_source_update(self.screen.source, Data::new().int("method", SCREEN_WGC).0) };
        }
    }

    fn status(&mut self) {
        let (secs, bytes, packets) = RING.lock().unwrap().as_ref().map_or((0.0, 0, 0), |r| (r.seconds(), r.bytes, r.packets.len()));
        // Forget what is older than the buffer, but keep what its start shows.
        let oldest = now_usec() - (secs * 1e6) as i64;
        while self.timeline.len() > 1 && self.timeline[1].0 < oldest && self.marks.is_empty() {
            self.timeline.remove(0);
        }
        let scene = unsafe { obs_scene_get_source(self.scene) };
        let peaks: Vec<Option<f32>> = PEAKS
            .iter()
            .map(|p| p.swap(0, Relaxed))
            .map(|bits| (bits != 0).then(|| f32::from_bits(bits) - 100.0))
            .collect();
        emit(json!({
            "ev": "status", "timeline": self.timeline_until(now_usec()).1, "secs": secs, "bytes": bytes, "packets": packets, "encoder": self.encoder,
            "mode": self.game.as_ref().map_or("screen", |g| if g.info.away && self.screen.has_picture() { "away" } else { g.mode }),
            "game": self.game.as_ref().map(|g| &g.info.name),
            "hook_secs": self.game.as_ref().map(|g| g.since.elapsed().as_secs()),
            "bright": self.probe.brightest(scene), "peaks": peaks, "paused": self.paused, "ram": memory_bytes(),
            "fps": unsafe { obs_get_active_fps() },
            "lagged": unsafe { obs_get_lagged_frames() }, "frames": unsafe { obs_get_total_frames() },
            "active": unsafe { obs_output_active(OUTPUT.load(Relaxed)) } && !FAILED.load(Relaxed),
        }));
    }

    /// How many seconds before `until` the buffer starts, and what it shows, oldest first.
    fn timeline_until(&self, until: i64) -> (f64, Vec<Value>) {
        let from = RING.lock().unwrap().as_ref().and_then(|r| r.start(until)).unwrap_or(until);
        let ends = self.timeline.iter().skip(1).map(|(at, _)| *at).chain([until]);
        let ago = |at: i64| (until - at) as f64 / 1e6;
        let parts = self.timeline.iter().zip(ends).filter(|(_, end)| *end > from);
        (ago(from), parts.map(|((start, name), end)| json!({ "name": name, "from": ago((*start).max(from)), "to": ago(end) })).collect())
    }

    /// Takes a picture if it is time for the next one, and forgets those older than the buffer.
    fn shoot(&mut self) {
        let now = now_usec();
        let secs = RING.lock().unwrap().as_ref().map_or(0.0, Ring::seconds);
        let oldest = now - (secs * 1e6) as i64 - self.shot_every;
        self.shots.retain(|s| s.at >= oldest);
        if !self.paused && self.shots.last().is_none_or(|s| now - s.at >= self.shot_every) {
            self.shots.extend(self.camera.yuv(unsafe { obs_scene_get_source(self.scene) }).map(|yuv| Shot { at: now, yuv }));
        }
    }

    /// Sends the pictures of the buffer.
    fn send_shots(&self, id: u64, until: i64) {
        // The newest first, as they matter most.
        let frames: Vec<Value> = (self.shots.iter().rev())
            .map(|s| {
                let hex: String = s.yuv.iter().flat_map(|v| [v >> 4, v & 15]).map(|d| char::from_digit(d.into(), 16).unwrap()).collect();
                json!([(until - s.at).max(0) as f64 / 1e6, hex])
            })
            .collect();
        emit(json!({ "ev": "frames", "id": id, "frames": frames }));
    }

    fn mark(&mut self, id: u64) {
        let until = now_usec();
        let (secs, timeline) = self.timeline_until(until);
        emit(json!({ "ev": "marked", "id": id, "secs": secs, "timeline": timeline }));
        self.send_shots(id, until);
        let Some(moment) = RING.lock().unwrap().as_ref().map(|r| Moment::new(r, until)) else { return };
        self.marks.insert(id, Mark { moment, since: Instant::now(), whole: false, save: None });
    }

    /// Gives the marks what has left the encoder since, and writes those that waited for it.
    fn settle(&mut self) {
        for mark in self.marks.values_mut().filter(|m| !m.whole) {
            let whole = RING.lock().unwrap().as_ref().is_none_or(|r| mark.moment.take(r));
            mark.whole = whole || mark.since.elapsed() >= LATE;
        }
        let ready: Vec<u64> = self.marks.iter().filter(|(_, m)| m.whole && m.save.is_some()).map(|(id, _)| *id).collect();
        for id in ready {
            if let Some(Mark { moment, save: Some((secs, path, spare)), .. }) = self.marks.remove(&id) {
                self.write(id, moment, secs, path, spare);
            }
        }
    }

    fn save(&mut self, id: u64, secs: f64, path: PathBuf, spare: bool) {
        match self.marks.get_mut(&id) {
            Some(mark) => mark.save = Some((secs, path, spare)),
            None => save_failed(id, "the recording of this moment is already dropped"),
        }
    }

    /// Whether a clip that was asked for is not in its file yet.
    fn finishing(&mut self) -> bool {
        self.writes.any() || self.marks.values().any(|m| m.save.is_some())
    }

    fn write(&mut self, id: u64, moment: Moment, secs: f64, path: PathBuf, spare: bool) {
        let streams = self.streams();
        self.writes.begin(move || {
            let result = buffer::cut(&moment.packets, moment.until, (secs * 1e6) as i64)
                .ok_or_else(|| "the buffer is empty".to_owned())
                .and_then(|(packets, seconds)| {
                    let streams = streams?;
                    // The index takes less than this for each packet.
                    let bytes = packets.iter().map(|p| p.data.len() as u64 + 32).sum::<u64>() + (1 << 20);
                    let spares = || if spare { places::spares(&path) } else { Vec::new() };
                    let (path, elsewhere) = places::write(&path, bytes, spares, places::free_bytes, |path| buffer::write_file(path, &streams, &packets))?;
                    let bytes = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
                    Ok(json!({ "ev": "saved", "id": id, "path": path, "secs": seconds, "bytes": bytes, "elsewhere": elsewhere }))
                });
            match result {
                Ok(saved) => emit(saved),
                Err(e) => save_failed(id, &e),
            }
        });
    }

    fn streams(&self) -> Result<Streams, String> {
        let header = |e: *mut obs_encoder| unsafe {
            let (mut data, mut size) = (null_mut(), 0);
            (obs_encoder_get_extra_data(e, &mut data, &mut size) && !data.is_null())
                .then(|| std::slice::from_raw_parts(data, size).to_vec())
                .ok_or_else(|| "the encoder gave no header".to_owned())
        };
        let audio = self.audio.iter().zip(TRACKS).map(|(&e, name)| {
            Ok(AudioTrack {
                name,
                bitrate: AUDIO_KBPS,
                frame_size: unsafe { obs_encoder_get_frame_size(e) },
                priming: unsafe { obs_encoder_get_priming_samples(e) },
                header: header(e)?,
            })
        });
        Ok(Streams {
            video_codec: text(unsafe { obs_encoder_get_codec(self.video) }),
            width: self.size.0,
            height: self.size.1,
            fps: self.fps,
            video_header: header(self.video)?,
            audio: audio.collect::<Result<_, String>>()?,
        })
    }
}

fn memory_bytes() -> usize {
    use windows_sys::Win32::System::ProcessStatus::*;
    unsafe {
        let mut m: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        let size = size_of_val(&m) as u32;
        let me = windows_sys::Win32::System::Threading::GetCurrentProcess();
        GetProcessMemoryInfo(me, (&raw mut m).cast(), size);
        m.WorkingSetSize
    }
}

/// Encoders to try, best first: smaller files before older formats, the video card before the
/// processor.
fn encoder_settings(id: &str, quality: i64) -> Data {
    let level = [29, 25, 21][quality.clamp(0, 2) as usize];
    let s = Data::new().int("keyint_sec", 2);
    if id.starts_with("obs_nvenc") {
        let level = if id.contains("av1") { level + 6 } else { level };
        s.str("rate_control", "CQVBR").int("target_quality", level).int("bitrate", 0).int("max_bitrate", 50_000).str("preset", "p5")
    } else if id.contains("qsv") {
        s.str("rate_control", "ICQ").int("icq_quality", level)
    } else if id.contains("amf") {
        s.str("rate_control", "CQP").int("cqp", level)
    } else {
        s.str("rate_control", "CRF").int("crf", level).str("preset", "veryfast")
    }
}

const ENCODERS: [(&str, &str); 10] = [
    ("av1", "obs_nvenc_av1_tex"),
    ("av1", "av1_texture_amf"),
    ("av1", "obs_qsv11_av1"),
    ("hevc", "obs_nvenc_hevc_tex"),
    ("hevc", "h265_texture_amf"),
    ("hevc", "obs_qsv11_hevc"),
    ("h264", "obs_nvenc_h264_tex"),
    ("h264", "h264_texture_amf"),
    ("h264", "obs_qsv11_v2"),
    ("h264", "obs_x264"),
];

fn start(cfg: &Config) -> Result<Recorder, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let root = exe.ancestors().nth(3).ok_or("the recorder is in a wrong folder")?.to_path_buf();
    let slashes = |p: PathBuf| p.to_string_lossy().replace('\\', "/");
    unsafe {
        base_set_log_handler(on_log, null_mut());
        base_set_crash_handler(on_crash, null_mut());
        if !obs_startup(c"en-US".as_ptr(), c(&slashes(root.join("config"))).as_ptr(), null_mut()) {
            return Err("libobs did not start".into());
        }
        let mut ovi = obs_video_info {
            graphics_module: c"libobs-d3d11".as_ptr(),
            fps_num: cfg.fps,
            fps_den: 1,
            base_width: cfg.width,
            base_height: cfg.height,
            output_width: cfg.width,
            output_height: cfg.height,
            output_format: 2, // NV12
            adapter: 0,
            gpu_conversion: true,
            colorspace: 2, // BT.709
            range: 1,      // limited
            scale_type: 2,
        };
        let code = obs_reset_video(&mut ovi);
        if code != 0 {
            return Err(format!("video did not start: {code}"));
        }
        if !obs_reset_audio2(&obs_audio_info2 { samples_per_sec: 48000, speakers: 2, max_buffering_ms: 0, fixed_buffering: false }) {
            return Err("audio did not start".into());
        }
        for name in ["win-capture", "win-wasapi", "obs-ffmpeg", "obs-nvenc", "obs-qsv11", "obs-x264"] {
            let dir = root.join("core").join(name);
            let mut module = null_mut();
            // A driver missing, such as NVIDIA's, is no error: its encoders just stay unlisted.
            if obs_open_module(&mut module, c(&slashes(dir.join(format!("{name}.dll")))).as_ptr(), c(&slashes(dir.join("data"))).as_ptr()) == 0 {
                obs_init_module(module);
            }
        }
        obs_post_load_modules();
    }

    let monitors = list_property("monitor_capture", "monitor_id");
    let monitor = monitors
        .iter()
        .find(|(_, id)| *id == cfg.monitor)
        .or_else(|| monitors.iter().find(|(name, _)| name.contains("Primary")))
        .or_else(|| monitors.iter().find(|(_, id)| id != "DUMMY"))
        .map(|(_, id)| id.clone())
        .unwrap_or_default();
    let microphones = list_property("wasapi_input_capture", "device_id");

    let size = (cfg.width, cfg.height);
    unsafe {
        let scene = obs_scene_create(c"main".as_ptr());
        let method = screen_method(windows_build());
        let s = Data::new().str("monitor_id", &monitor).bool("capture_cursor", true).int("method", method);
        let screen = Layer::new(scene, source("monitor_capture", "screen", s), size).ok_or("there is no screen capture")?;
        obs_set_output_source(0, obs_scene_get_source(scene));

        let mic = if cfg.microphone.is_empty() { "default" } else { &cfg.microphone };
        add_sound(0, "wasapi_output_capture", "desktop", Data::new().str("device_id", "default"), 0b0001);
        add_sound(2, "wasapi_input_capture", "microphone", Data::new().str("device_id", mic), 0b0101);
        add_sound(3, "wasapi_process_output_capture", "discord", program_sound("Discord:Chrome_WidgetWin_1:Discord.exe"), 0b1000);

        let info = obs_output_info {
            id: c"clipper_buffer".as_ptr(),
            flags: OUTPUT_FLAGS,
            get_name: Some(output_name),
            create: Some(output_create),
            destroy: Some(output_destroy),
            start: Some(output_start),
            stop: Some(output_stop),
            raw_video: null(),
            raw_audio: null(),
            encoded_packet: Some(output_packet),
            update: null(),
            get_defaults: null(),
            get_properties: null(),
            unused1: null(),
            get_total_bytes: null(),
            get_dropped_frames: null(),
            type_data: null(),
            free_type_data: null(),
            get_congestion: null(),
            get_connect_time_ms: null(),
            encoded_video_codecs: c"h264;hevc;av1".as_ptr(),
            encoded_audio_codecs: c"aac".as_ptr(),
            raw_audio2: null(),
            protocols: null(),
        };
        obs_register_output_s(&info, size_of::<obs_output_info>());

        let audio: Vec<_> = (0..4)
            .map(|i| {
                let e = obs_audio_encoder_create(c"ffmpeg_aac".as_ptr(), c(TRACKS[i]).as_ptr(), Data::new().int("bitrate", AUDIO_KBPS).0, i, null_mut());
                obs_encoder_set_audio(e, obs_get_audio());
                e
            })
            .collect();

        let mut available = Vec::new();
        let mut id = null();
        while obs_enum_encoder_types(available.len(), &mut id) {
            available.push(text(id));
        }
        let usable = |(_, id): &&(&str, &str)| available.iter().any(|a| a == id);
        // The format asked for first, then every other as a fallback.
        let wanted = ENCODERS.iter().filter(|(codec, _)| *codec == cfg.codec);
        let mut errors = Vec::new();
        let mut started = None;
        for (_, id) in wanted.chain(ENCODERS.iter().filter(|(codec, _)| *codec != cfg.codec)).filter(usable) {
            let video = obs_video_encoder_create(c(id).as_ptr(), c"video".as_ptr(), encoder_settings(id, cfg.quality).0, null_mut());
            if video.is_null() {
                continue;
            }
            obs_encoder_set_video(video, obs_get_video());
            let output = obs_output_create(c"clipper_buffer".as_ptr(), c"buffer".as_ptr(), null_mut(), null_mut());
            obs_output_set_video_encoder(output, video);
            for (i, &e) in audio.iter().enumerate() {
                obs_output_set_audio_encoder(output, e, i);
            }
            if obs_output_start(output) {
                started = Some((video, (*id).to_owned()));
                break;
            }
            errors.push(format!("{id}: {}", text(obs_output_get_last_error(output))));
            obs_output_release(output);
            obs_encoder_release(video);
        }
        let (video, encoder) = started.ok_or_else(|| format!("no encoder started: {}", errors.join("; ")))?;
        emit(json!({
            "ev": "ready", "encoder": encoder, "monitor": monitor, "failed_encoders": errors,
            "monitors": monitors.iter().filter(|(_, id)| id != "DUMMY").collect::<Vec<_>>(), "microphones": microphones,
        }));
        Ok(Recorder {
            size,
            fps: cfg.fps,
            scene,
            screen,
            screen_raised: false,
            screen_untried: method == SCREEN_DXGI,
            screen_empty: None,
            game: None,
            probe: Probe::new(64, 36),
            camera: Probe::new(1024, 576),
            shots: Vec::new(),
            shot_every: (cfg.max_secs * 1_000_000 / 60).max(2_000_000),
            paused: false,
            marks: HashMap::new(),
            writes: Writes::default(),
            timeline: Vec::new(),
            video,
            audio,
            encoder,
        })
    }
}

fn main() {
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
    use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
    }
    let mut args = std::env::args().skip(1).peekable();
    if args.next_if_eq("--frames").is_some() {
        return frames::serve(&args.next().unwrap_or_default());
    }
    if args.next_if_eq("--shrink").is_some() {
        return shrink::run(&args.next().unwrap_or_default());
    }
    let cfg = args.next().and_then(|a| serde_json::from_str::<Config>(&a).ok());
    let Some(cfg) = cfg else {
        eprintln!("clipper-rec is started by Clipper");
        std::process::exit(2);
    };
    if let Some(path) = args.next() {
        log::start(path.into());
        log::line(concat!("===== the recorder of Clipper v", env!("CARGO_PKG_VERSION_MAJOR"), " starts ====="));
    }
    *RING.lock().unwrap() = Some(Ring { max_usec: cfg.max_secs * 1_000_000, max_bytes: half_of_memory(), ..Ring::default() });

    let (sender, commands) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            match serde_json::from_str::<Command>(&line) {
                Ok(command) => drop(sender.send(command)),
                Err(e) => emit(json!({ "ev": "bad_command", "error": e.to_string() })),
            }
        }
        // The parent is gone.
        let _ = sender.send(Command::Quit);
    });

    let mut rec = match start(&cfg) {
        Ok(rec) => rec,
        Err(error) => {
            fatal(&error);
            std::process::exit(1);
        }
    };
    rec.set_scene(None);
    let mut tick = Instant::now();
    // Since when it is to end. Until then it goes on as usual, so that it is heard and the marks get
    // their last pictures.
    let mut ending: Option<Instant> = None;
    loop {
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&msg);
            }
        }
        match commands.recv_timeout(Duration::from_millis(100)) {
            Ok(Command::Scene { game }) => rec.set_scene(game),
            Ok(Command::Mark { id }) => rec.mark(id),
            Ok(Command::Save { id, secs, path, spare }) => rec.save(id, secs, path, spare),
            Ok(Command::Drop { id }) => drop(rec.marks.remove(&id)),
            Ok(Command::Pause { on }) => {
                rec.paused = on;
                for i in 1..5 {
                    mute(i, on);
                }
                rec.arrange();
            }
            Ok(Command::Quit) => _ = ending.get_or_insert_with(Instant::now),
            // It comes at once, as `Quit` was the last that could come.
            Err(mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        rec.settle();
        if FAILED.load(Relaxed) && ending.is_none() {
            fatal("the encoder stopped");
            ending = Some(Instant::now());
        }
        if ending.is_some_and(|since| may_end(since.elapsed(), rec.finishing())) {
            break;
        }
        if tick.elapsed() >= Duration::from_secs(1) {
            tick = Instant::now();
            rec.arrange();
            rec.status();
            rec.shoot();
        }
    }
    unsafe { obs_output_stop(OUTPUT.load(Relaxed)) };
    if let Some(ring) = RING.lock().unwrap().as_mut() {
        ring.clear();
    }
    // A run with neither this line in the log nor a fatal error was killed or crashed.
    log::last("===== the recorder ends =====");
    // The system frees the rest at once; libobs taking itself apart only risks hanging here.
    std::process::exit(0);
}

fn mute(channel: u32, on: bool) {
    unsafe {
        let s = obs_get_output_source(channel);
        if !s.is_null() {
            obs_source_set_muted(s, on);
            obs_source_release(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_told_from_brightness() {
        // Two by two of grey, of blue and of red.
        let (grey, blue, red) = ([90.0; 3], [255.0, 0.0, 0.0], [0.0, 0.0, 255.0]);
        let row = [grey, grey, blue, blue, red, red];
        assert_eq!(yuv(&[row, row].concat(), 6), [90, 90, 18, 18, 54, 54, 90, 90, 18, 18, 54, 54, 128, 255, 99, 128, 116, 255]);
    }

    #[test]
    fn no_border_around_the_screen_on_windows_10() {
        assert_eq!(screen_method(19045), SCREEN_DXGI);
        assert_eq!(screen_method(22000), SCREEN_AUTO);
        assert!(windows_build() >= 10240);
    }

    #[test]
    fn small_pictures_are_not_stretched() {
        for size in [(1280, 720), (1920, 1080), (2560, 1440)] {
            assert_eq!((margins(size, (1024, 576)), margins(size, (64, 36))), ((0.0, 0.0), (0.0, 0.0)));
        }
        // Three times as wide as tall, and as tall as wide: in 16 by 9.
        assert_eq!(margins((3200, 900), (1600, 900)), (0.0, 450.0));
        assert_eq!(margins((900, 900), (1600, 900)), (350.0, 0.0));
    }

    #[test]
    fn a_hook_without_a_picture_is_given_up() {
        let (early, late) = (HOOK_TRIES / 2, HOOK_TRIES);
        assert!(wants_hook(true, "auto", false, "window", early));
        assert!(!wants_hook(true, "auto", false, "window", late));
        assert!(!wants_hook(false, "auto", false, "window", late));
        // Nothing else has a picture yet.
        assert!(wants_hook(true, "auto", false, "screen", late * 10));
        // The window lost its picture or got it back.
        assert!(wants_hook(false, "auto", false, "hidden", Duration::ZERO));
        assert!(!wants_hook(true, "auto", false, "hidden", late));
        assert!(wants_hook(false, "auto", false, "window", Duration::ZERO));
    }

    #[test]
    fn a_hook_that_worked_or_was_chosen_stays() {
        for mode in ["game", "window", "hidden", "screen"] {
            assert!(wants_hook(true, "auto", true, mode, HOOK_TRIES * 10));
            assert!(wants_hook(true, "game", false, mode, HOOK_TRIES * 10));
            // One dropped for a black picture, and methods without a hook.
            assert!(!wants_hook(false, "auto", true, mode, Duration::ZERO));
            assert!(!wants_hook(false, "window", false, mode, Duration::ZERO));
        }
    }

    #[test]
    fn a_new_title_is_the_same_game() {
        let game = |window: &str, pid, method: &str| Game { name: window.into(), window: window.into(), pid, method: method.into(), away: false };
        let old = game("Menu:Unity:a.exe", 1, "auto");
        assert!(game("Level 1#3A x:Unity:a.exe", 1, "auto").runs_on(&old));
        assert!(!game("Menu:Unity:a.exe", 2, "auto").runs_on(&old));
        assert!(!game("Menu:Unity:a.exe", 1, "game").runs_on(&old));
        assert!(!game("Menu:Splash:a.exe", 1, "auto").runs_on(&old));
        // Its captures stay while the user is elsewhere.
        assert!(Game { away: true, ..old.clone() }.runs_on(&old));
    }

    #[test]
    fn the_end_waits_for_clips_being_written() {
        let mut writes = Writes::default();
        assert!(may_end(Duration::ZERO, writes.any()));
        let (done, wait) = mpsc::channel::<()>();
        writes.begin(move || _ = wait.recv());
        // One that broke is not waited for.
        writes.begin(|| std::panic::resume_unwind(Box::new(())));
        assert!(!may_end(Duration::from_secs(5), writes.any()));
        assert!(may_end(FINISH, writes.any()), "not for ever");
        done.send(()).unwrap();
        let start = Instant::now();
        while writes.any() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(may_end(Duration::ZERO, writes.any()));
    }
}
