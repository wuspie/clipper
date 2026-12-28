//! Trimming a clip that is already saved: the dialog with its pictures and two grips. What is
//! between them becomes a clip of its own, or takes the place of the one it is from, which goes to the
//! recycle bin.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpui::{Bitmap, CursorIcon, IconName, Key, Place, Rect, Sizing, Spring, Ui};

use crate::config::{self, Clip};
use crate::film::{self, Frame, Offcut};
use crate::frames::{Making, Reader};
use crate::glow::Selection;
use crate::look::{self, BLACK, HANDLE, RAISED, SOFT, SURFACE, WHITE};
use crate::mp4::Movie;
use crate::panel::field;
use crate::stock::Stock;
use crate::text as t;
use crate::{Clipper, Message, clips, nlu, system};

const DIALOG: &str = "trim";
/// The strip of pictures, and the edges of the film above and below it. The grips are beside it.
const HEIGHT: f32 = 40.0;
const BAND: f32 = 8.0;
/// The picture at the grip moved last, from one edge of the dialog to the other, and how many times
/// finer it is decoded.
const LARGE: (f32, f32) = (512.0, 288.0);
/// What the dialog leaves empty at its edges.
const PADDING: f32 = 20.0;
const FINE: f32 = 1.5;
const SHORTEST: f64 = 1.0;
/// Less than a frame: what is shown at the end is the last frame that stays.
const BEFORE: f64 = 0.004;

/// What is cut off falls out of the window: points a second faster each second, how fast it moves
/// aside, and how much later the piece after the end begins.
const FALL: f32 = 2600.0;
const ASIDE: f32 = 50.0;
const LATER: f32 = 0.05;

/// A piece of the film that is cut off, and between which places of the strip it was.
struct Falling {
    piece: Offcut,
    from: f32,
    to: f32,
    /// After the end, and not before the start.
    end: bool,
}

impl Falling {
    /// How far it has come `secs` after the cut, and how it is turned: the end at the cut, which
    /// nothing holds any more, goes first, and a short piece turns faster.
    fn at(&self, secs: f32) -> ((f32, f32), f32) {
        let t = (secs - if self.end { LATER } else { 0.0 }).max(0.0);
        let side = if self.end { 1.0 } else { -1.0 };
        let turn = (240.0 / (self.to - self.from)).clamp(0.8, 4.0);
        ((side * ASIDE * t, FALL * t * t / 2.0), -side * turn * t * t)
    }
}

/// A time that can be typed.
#[derive(Default)]
struct Typed {
    text: String,
    selection: Selection,
    /// It has the keyboard, and shows what is typed and not what is set.
    open: bool,
}

pub struct Trim {
    path: PathBuf,
    /// Filled on another thread, as a disk may be asleep.
    loading: Arc<Mutex<Option<Result<Movie, String>>>>,
    movie: Option<Arc<Movie>>,
    reader: Reader,
    frames: Vec<Frame>,
    /// The strip, and the width it was made for.
    strip: Option<(f32, Bitmap)>,
    /// How many pictures were asked for it.
    cells: usize,
    large: Option<Bitmap>,
    /// The film pictures are shown on.
    stock: Stock,
    from: f64,
    to: f64,
    /// Whether the end was moved last, and not the start.
    end: bool,
    /// The start and the end in figures.
    typed: [Typed; 2],
    /// By which point from the cut a grip is held.
    grip: Option<f32>,
    working: bool,
    /// Since when what is cut off falls, until all of it is out of the window.
    cut: Option<Instant>,
    falling: Vec<Falling>,
    /// The new clip is there, and the dialog waits only for what falls.
    done: bool,
    /// The reader is closed, as an open file cannot be renamed.
    let_go: bool,
    error: Option<String>,
}

/// What was made of a clip.
pub struct Trimmed {
    clip: Clip,
    /// Where the file of the clip it replaced is, and whether it is in the recycle bin.
    old: Option<(PathBuf, bool)>,
}

impl Trim {
    /// Whether the new clip is being written.
    pub fn working(&self) -> bool {
        self.working
    }

    /// Whether it can be changed no more, unless saving fails.
    fn settled(&self) -> bool {
        self.working || self.done
    }

    /// Lets what is not kept fall off the film.
    fn let_fall(&mut self) {
        let (Some((w, _)), Some(movie)) = (&self.strip, &self.movie) else { return };
        let (w, secs) = (*w, movie.secs);
        let place = |t: f64| (t / secs) as f32 * w;
        // The rest is under the grips.
        let grip = HANDLE + look::GAP;
        let parts = [(0.0, place(self.from) - grip, false), (place(self.to) + grip, w, true)];
        let piece = |(from, to, end): (f32, f32, bool)| {
            let piece = (to - from > 1.0).then(|| Offcut::new(&self.frames, secs, (w, HEIGHT), BAND, (from, to), self.stock))??;
            Some(Falling { piece, from, to, end })
        };
        self.falling = parts.into_iter().filter_map(piece).collect();
        self.cut = (!self.falling.is_empty()).then(Instant::now);
    }

    /// Draws what falls off the strip at `strip`, over all of the window.
    fn fall(&mut self, ui: &mut Ui<'_>, strip: Rect) {
        let Some(cut) = self.cut else { return };
        let (secs, scale, (wide, tall)) = (cut.elapsed().as_secs_f32(), ui.scale_factor(), ui.window_size());
        let mut left = false;
        ui.overlay(Place::At(0.0, 0.0)).size(wide, tall).overflow_hidden().children(|ui| {
            for f in &self.falling {
                let ((dx, dy), angle) = f.at(secs);
                let (w, h) = f.piece.room(angle);
                let (x, y) = (strip.x + HANDLE + (f.from + f.to) / 2.0 + dx, strip.y + strip.h / 2.0 + dy);
                if y - h / 2.0 > tall {
                    continue;
                }
                left = true;
                // On whole pixels, with the part of one in the picture, so that it does not jerk.
                let corner = |at: f32, size: f32| ((at - size / 2.0) * scale).floor();
                let (cx, cy) = (corner(x, w), corner(y, h));
                let size = ((w * scale).ceil() as usize + 1, (h * scale).ceil() as usize + 1);
                let Some(picture) = f.piece.turned(angle, size, (x * scale - cx, y * scale - cy), scale) else { continue };
                ui.key(f.end, |ui| {
                    let (w, h) = (size.0 as f32 / scale, size.1 as f32 / scale);
                    ui.stack().absolute().left(cx / scale).top(cy / scale).size(w, h).children(|ui| _ = ui.image(&picture).size(w, h));
                });
            }
        });
        if !left {
            self.cut = None;
        }
        ui.request_repaint();
    }

    fn new(path: PathBuf, stock: Stock, waker: cpui::Waker) -> Trim {
        let loading = Arc::new(Mutex::new(None));
        let (to, from) = (loading.clone(), path.clone());
        std::thread::spawn(move || {
            let loaded = Movie::open(&from);
            *to.lock().unwrap() = Some(loaded);
        });
        let reader = read(&path, waker);
        Trim { path, loading, movie: None, reader, typed: Default::default(), frames: Vec::new(), strip: None, cells: 0, large: None, stock, from: 0.0, to: 0.0, end: false, grip: None, working: false, cut: None, falling: Vec::new(), done: false, let_go: false, error: None }
    }

    fn load(&mut self, ui: &mut Ui<'_>) {
        if self.movie.is_some() || self.error.is_some() {
            return;
        }
        match self.loading.lock().unwrap().take() {
            Some(Ok(movie)) => {
                self.to = movie.secs;
                self.movie = Some(Arc::new(movie));
            }
            Some(Err(e)) => self.error = Some(t::cannot_trim(e)),
            None => ui.request_repaint_after(Duration::from_millis(50)),
        }
    }

    /// Moves the start to the keyframe nearest to `at`, or the end to that second.
    fn set(&mut self, at: f64) {
        let Some(movie) = &self.movie else { return };
        if self.end {
            // The very end is seldom at a whole second.
            let at = if at > movie.secs - 0.5 { movie.secs } else { at.round() };
            self.to = at.max(self.from + SHORTEST).min(movie.secs);
        } else {
            let keys = movie.keys.iter().copied().filter(|k| *k <= self.to - SHORTEST);
            self.from = keys.min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs())).unwrap_or(self.from);
        }
    }

    /// Moves what was moved last by one step.
    fn step(&mut self, on: bool) {
        let Some(movie) = &self.movie else { return };
        let at = match (self.end, on) {
            (true, true) => self.to.floor() + 1.0,
            (true, false) => self.to.ceil() - 1.0,
            (false, true) => movie.keys.iter().copied().find(|k| *k > self.from + 1e-6).unwrap_or(self.from),
            (false, false) => movie.keys.iter().copied().rfind(|k| *k < self.from - 1e-6).unwrap_or(self.from),
        };
        self.set(at);
    }

    /// Whether there is less between the grips than in the clip.
    fn changed(&self) -> bool {
        self.movie.as_ref().is_some_and(|m| self.from > m.keys[0] + 1e-6 || self.to < m.secs - 1e-6)
    }

    /// Returns whether to save, in place of the clip or not, and whether to open it.
    fn show(&mut self, ui: &mut Ui<'_>) -> (Option<bool>, bool) {
        self.load(ui);
        if self.let_go && !self.settled() {
            // The clip could not be replaced.
            (self.reader, self.let_go) = (read(&self.path, ui.waker()), false);
        }
        // While a time is typed, they move its caret.
        if !self.settled() && !self.typed.iter().any(|t| t.open) {
            for (key, on) in [(Key::Left, false), (Key::Right, true)] {
                if ui.take_key(key) {
                    self.step(on);
                }
            }
        }
        let (mut save, mut open) = (None, false);
        ui.column().w_fill().gap(12).children(|ui| {
            self.picture(ui);
            self.strip(ui);
            ui.row().w_fill().h(32).gap(8).items_center().children(|ui| {
                if let Some(e) = &self.error {
                    ui.text(e).text_sm().w_fill().truncate();
                } else if self.movie.is_some() {
                    self.time(ui, false);
                    self.time(ui, true);
                    ui.spacer();
                    ui.text(t::will_stay(nlu::clock_text(self.to - self.from))).text_sm().tabular_nums(true).text_color(SOFT);
                } else {
                    ui.text(t::reading()).text_sm().muted();
                }
            });
            ui.text(t::trim_hint()).text_sm().line_height(look::SMALL_LINE).muted();
            ui.row().w_fill().gap(8).children(|ui| {
                open = ui.button(t::open_clip()).icon(IconName::Play).icon_only().ghost().tooltip(t::open_clip()).clicked();
                ui.spacer();
                if ui.button(t::cancel()).ghost().clicked() {
                    ui.close_dialog(DIALOG);
                }
                let idle = self.settled() || !self.changed();
                if ui.button(t::replace_clip()).disabled(idle).tooltip(t::replace_about()).clicked() {
                    save = Some(true);
                }
                let name = if self.settled() { t::trimming() } else { t::save_copy() };
                if ui.button(name).primary().disabled(idle).clicked() {
                    save = Some(false);
                }
            });
        });
        (save, open)
    }

    /// The start or the end in figures, to type another.
    fn time(&mut self, ui: &mut Ui<'_>, end: bool) {
        let name = if end { t::end() } else { t::start() };
        let shown = nlu::clock_text(if end { self.to } else { self.from });
        let typed = &mut self.typed[usize::from(end)];
        if !typed.open {
            typed.text = shown;
        }
        ui.text(name).text_sm().text_color(if self.end == end { WHITE } else { SOFT });
        let input = ui.row().w(76).children(|ui| field(ui, &mut typed.text, &mut typed.selection, name, None, false));
        let was = std::mem::replace(&mut typed.open, input.focused());
        if input.focused() && !was {
            self.end = end;
            let all = 0..typed.text.len();
            ui.select_text(&input, all);
            ui.request_repaint();
        }
        if input.submitted() || (was && !input.focused()) {
            let at = seconds(&typed.text);
            typed.open = false;
            if input.submitted() {
                // The arrows are for the grips again.
                ui.clear_focus();
            }
            if let (Some(at), false) = (at, self.settled()) {
                let last = std::mem::replace(&mut self.end, end);
                self.set(at);
                // Leaving it by taking the other grip or time does not take that back.
                self.end = if input.submitted() { end } else { last };
            }
            ui.request_repaint();
        }
    }

    fn picture(&mut self, ui: &mut Ui<'_>) {
        if self.error.is_some() && self.movie.is_none() {
            return;
        }
        if self.movie.is_some() {
            self.reader.show(if self.end { self.to - BEFORE } else { self.from });
        }
        if let Some(frames) = self.reader.take_strip() {
            (self.frames, self.strip) = (frames, None);
        }
        if let Some((size, yuv)) = self.reader.take_large() {
            self.large = film::picture(&self.frames, size, &yuv, 0.0, self.stock);
        }
        if self.reader.failed() && self.large.is_none() {
            ui.text(t::no_frames()).text_sm().muted();
            return;
        }
        let name = if self.end { t::last_frame() } else { t::first_frame() };
        // Its place is kept while the picture is on its way.
        ui.stack().size(LARGE.0, LARGE.1).mx(-PADDING).bg(RAISED).children(|ui| {
            let Some(large) = &self.large else { return };
            ui.image(large).size(LARGE.0, LARGE.1).alt(name);
            ui.row().fill().items_end().px(PADDING).py(12).children(|ui| {
                ui.row().h(22).px(8).items_center().bg(BLACK.alpha(0.78)).rounded(7).children(|ui| {
                    ui.text(name).text_size(13).font_semibold();
                });
            });
        });
    }

    fn strip(&mut self, ui: &mut Ui<'_>) {
        let secs = self.movie.as_ref().map_or(0.0, |m| m.secs);
        let place = |t: f64, w: f32| if secs > 0.0 { HANDLE + (t / secs) as f32 * (w - 2.0 * HANDLE) } else { HANDLE };
        let (from, to, end, ready) = (self.from, self.to, self.end, secs > 0.0);
        // The grips go on a spring to where the keys or a typed time put them, and closer to a pointer
        // that holds one. Not from nowhere, and what is cut off falls from where it is.
        let shown = |ui: &mut Ui<'_>, key: &str, at: f64| {
            let stiff = if self.grip.is_some() { 60.0 } else { 25.0 };
            let part = if secs > 0.0 { (at / secs) as f32 } else { 0.0 };
            let part = if self.settled() { ui.snap_spring(key, part) } else { ui.spring_with(key, part, Spring::critically_damped().frequency(stiff)) };
            f64::from(part) * secs
        };
        let lies = if ready { (shown(ui, "from", from), shown(ui, "to", to)) } else { (from, to) };
        let gone: Vec<(f32, f32)> = self.falling.iter().map(|f| (f.from, f.to)).collect();
        let area = ui.stack().w_fill().h(HEIGHT + 2.0 * BAND).children(|ui| {
            ui.row().fill().px(HANDLE).py(BAND).children(|ui| match &self.strip {
                Some((w, strip)) => drop(ui.image(strip).size(*w, HEIGHT)),
                None => ui.row().fill().bg(RAISED).children(|_| {}),
            });
            ui.canvas(Sizing::FILL, Sizing::FILL).track_pointer().aria_label(t::clip_part()).paint(|p| {
                let w = p.size().0;
                // It has no size yet on the first frame.
                if !ready || w <= 2.0 * HANDLE {
                    return;
                }
                let lit = p.response().hovered() || p.response().pressed();
                let all = Rect::new(HANDLE, 0.0, w - 2.0 * HANDLE, HEIGHT + 2.0 * BAND);
                look::film(p, all, BAND, (place(lies.0, w), place(lies.1, w)), [Some(!end), Some(end)], lit, SURFACE);
                // What is cut off is no longer there.
                for (from, to) in &gone {
                    p.rect(Rect::new(HANDLE + from, 0.0, to - from, all.h), SURFACE);
                }
            })
        });
        let (x0, w) = (area.rect().x, area.rect().w);
        let inner = w - 2.0 * HANDLE;
        if !ready || inner <= 0.0 {
            return;
        }
        if self.cells == 0
            && let Some(movie) = &self.movie
        {
            self.cells = film::cells(inner, HEIGHT);
            // At keyframes, which are decoded at once.
            let near = |t: f64| movie.keys.iter().copied().min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs())).unwrap_or(t);
            let middle = |i: usize| secs * (i as f64 + 0.5) / self.cells as f64;
            self.reader.fill((0..self.cells).map(|i| (secs - middle(i), near(middle(i)))).collect());
        }
        if self.strip.as_ref().is_none_or(|s| s.0 != inner) && !self.frames.is_empty() {
            self.strip = film::strip(&self.frames, secs, inner, HEIGHT, self.stock).map(|b| (inner, b));
            ui.request_repaint();
        }
        if self.settled() {
            return self.fall(ui, area.rect());
        }
        if area.hovered() || area.pressed() {
            ui.set_cursor(CursorIcon::ResizeHorizontal);
        }
        let pointer = ui.pointer().map(|p| p.0 - x0);
        if !area.pressed() {
            self.grip = None;
            return;
        }
        let Some(x) = pointer else { return };
        let (left, right) = (place(from, w), place(to, w));
        let grip = *self.grip.get_or_insert_with(|| {
            // Taken by a grip it does not jump; elsewhere the nearer one comes to the pointer.
            self.end = (x - right).abs() < (x - left).abs();
            let cut = if self.end { right } else { left };
            let held = if self.end { right..right + HANDLE } else { left - HANDLE..left };
            if held.contains(&x) { x - cut } else { 0.0 }
        });
        let was = (self.from, self.to);
        self.set((f64::from((x - grip - HANDLE) / inner) * secs).clamp(0.0, secs));
        if was != (self.from, self.to) {
            ui.request_repaint();
        }
    }
}

/// `1:05`, `65` or `1:05,5` in seconds.
fn seconds(text: &str) -> Option<f64> {
    let text = text.trim().replace(',', ".");
    let (minutes, rest) = text.split_once(':').unwrap_or(("0", &text));
    let plain = |t: &str| t.starts_with(|c: char| c.is_ascii_digit()) && t.chars().all(|c| c.is_ascii_digit() || c == '.');
    if !plain(minutes) || !plain(rest) {
        return None;
    }
    Some(f64::from(minutes.parse::<u32>().ok()?) * 60.0 + rest.parse::<f64>().ok()?)
}

fn read(path: &Path, waker: cpui::Waker) -> Reader {
    Reader::start(path, ((LARGE.0 * FINE) as usize, (LARGE.1 * FINE) as usize), move || waker.wake())
}

/// A free name beside `clip`, which is its own with `more`.
fn beside(clip: &Clip, more: &str) -> PathBuf {
    let stem = clip.path.file_stem().unwrap_or_default().to_string_lossy();
    clips::free_path(&clip.path, &format!("{stem}{more}"), |_| false)
}

/// Puts the part of `clip` in its place. Until that is there, the whole one is not touched; then it
/// goes to the recycle bin by a name of its own, so that it can be restored beside its part.
fn replace(movie: &Movie, clip: &Clip, from: f64, to: f64, recycle: impl Fn(&Path) -> bool) -> Result<Trimmed, String> {
    let part = cut(movie, clip, from, to, beside(clip, "~"))?;
    let old = beside(clip, "");
    let swapped = std::fs::rename(&clip.path, &old).and_then(|()| {
        std::fs::rename(&part.path, &clip.path).inspect_err(|_| drop(std::fs::rename(&old, &clip.path)))
    });
    if let Err(e) = swapped {
        let _ = std::fs::remove_file(&part.path);
        return Err(format!("{e} {}", t::maybe_open()));
    }
    film::move_face(&clip.path, &old);
    let recycled = recycle(&old);
    Ok(Trimmed { clip: Clip { path: clip.path.clone(), ..part }, old: Some((old, recycled)) })
}

/// Makes the part of `clip` a clip with a file of its own at `path`.
fn cut(movie: &Movie, clip: &Clip, from: f64, to: f64, path: PathBuf) -> Result<Clip, String> {
    let (secs, bytes) = movie.cut(from, to, &path)?;
    // What is known of moments of the whole clip does not fit its part.
    Ok(Clip { path, secs, asked: None, bytes, rest: Default::default(), ..clip.clone() })
}

impl Clipper {
    pub fn open_trim(&mut self, ui: &mut Ui<'_>, path: PathBuf) {
        self.library.trim = Some(Trim::new(path, self.config().stock(), ui.waker()));
        ui.open_dialog(DIALOG);
    }

    pub fn trim_dialog(&mut self, ui: &mut Ui<'_>) {
        let Some(mut trim) = self.library.trim.take() else {
            // It is done.
            if ui.is_dialog_open(DIALOG) {
                ui.close_dialog(DIALOG);
            }
            return;
        };
        let (save, open) = ui.dialog(DIALOG).title(t::trim_title()).children(|ui| trim.show(ui)).unwrap_or_default();
        if open && !system::open(&trim.path, "open", "") {
            trim.error = Some(t::clip_not_opened().into());
        }
        // As it is by now: it could be renamed since, but not while the dialog is open.
        let clip = self.clips.iter().find(|c| c.path == trim.path);
        if let (Some(in_place), Some(clip), Some(movie)) = (save, clip, trim.movie.clone()) {
            (trim.working, trim.error) = (true, None);
            if ui.theme().motion > 0.0 {
                trim.let_fall();
                ui.request_repaint();
            }
            let reader = in_place.then(|| std::mem::replace(&mut trim.reader, Reader::closed()));
            let mut making = None;
            if in_place {
                trim.let_go = true;
                self.library.fold();
                making = self.library.release(&clip.path);
            }
            let clip = clip.clone();
            let (from, to, post, waker) = (trim.from, trim.to, self.post.clone(), ui.waker());
            std::thread::spawn(move || {
                let result = if in_place {
                    reader.into_iter().for_each(Reader::close);
                    making.into_iter().for_each(Making::close);
                    replace(&movie, &clip, from, to, system::recycle)
                } else {
                    cut(&movie, &clip, from, to, beside(&clip, "")).map(|clip| Trimmed { clip, old: None })
                };
                let _ = post.send(Message::Trimmed(clip.path, result));
                waker.wake();
            });
        }
        if trim.done && trim.cut.is_none() {
            ui.request_repaint();
            return;
        }
        // Closed while it works, it goes on without the dialog.
        if ui.is_dialog_open(DIALOG) {
            self.library.trim = Some(trim);
        }
    }

    pub fn on_trimmed(&mut self, from: &Path, result: Result<Trimmed, String>) {
        let dialog = self.library.trim.as_mut().filter(|t| t.working && t.path == from);
        match result {
            Ok(Trimmed { clip, old }) => {
                match dialog {
                    Some(t) if t.cut.is_some() => (t.working, t.done) = (false, true),
                    Some(_) => self.library.trim = None,
                    None => {}
                }
                self.new_face(&clip.path, clip.secs);
                if let Some((old, recycled)) = old {
                    return self.take_place(clip, old, recycled);
                }
                if let Err(e) = config::add_clip(&clip) {
                    self.panel.error = Some(t::trimmed_not_listed(e));
                }
                self.clips.push(clip);
            }
            Err(e) => {
                let e = t::not_trimmed(e);
                match dialog {
                    Some(t) => {
                        (t.working, t.error, t.cut) = (false, Some(e), None);
                        t.falling.clear();
                    }
                    None => self.panel.error = Some(e),
                }
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::frames::Source;
    use crate::panel::Page;
    use cpui_test::{Harness, Role, Setup};

    struct Host(Clipper);
    impl cpui::App for Host {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            while let Ok(Message::Trimmed(from, result)) = self.0.messages.try_recv() {
                self.0.on_trimmed(&from, result);
            }
            self.0.panel_ui(ui);
        }
    }

    /// Opens the dialog for a clip in its first frame.
    struct Opening(Host, Option<PathBuf>);
    impl cpui::App for Opening {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if let Some(clip) = self.1.take() {
                self.0.0.open_trim(ui, clip);
            }
            self.0.ui(ui);
        }
    }

    /// Frames until `done`, while other threads work.
    fn wait(h: &mut Harness<Host>, done: impl Fn(&Clipper) -> bool) {
        for _ in 0..200 {
            h.frame();
            if done(&h.app.0) {
                h.settle();
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it takes too long");
    }

    /// Removes a folder of clips. The process that decodes pictures may have one open for a moment,
    /// also when the dialog is closed.
    fn remove(dir: &Path) {
        for _ in 0..200 {
            if std::fs::remove_dir_all(dir).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_clip_is_trimmed_into_another() {
        let dir = std::env::temp_dir().join(format!("clipper-trim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("2026-12-25 22-30-15 Клатч.mp4");
        crate::mp4::tests::sample_file(&path, 20);
        let whole = std::fs::read(&path).unwrap();
        let mut app = Clipper::new(None, true);
        app.clips = vec![Clip { path: path.clone(), title: "Клатч".into(), tags: vec!["ace".into()], sources: vec!["Minecraft".into()], secs: 20.0, asked: Some(19.0), bytes: 1, time: "2026-12-25 22-30-15".into(), rest: [("events".to_owned(), "x".into())].into_iter().collect() }];
        app.panel.page = Page::Clips;
        let mut h = Harness::with(Setup::new().size(760.0, 720.0), Host(app));
        h.click(Role::Button, "Действия с клипом");
        h.click(Role::MenuItem, "Обрезать…");
        wait(&mut h, |a| a.library.trim.as_ref().is_some_and(|t| t.movie.is_some()));
        let range = |h: &Harness<Host>| h.app.0.library.trim.as_ref().map(|t| (t.from, t.to)).unwrap();
        assert_eq!((range(&h), h.app.0.library.trim.as_ref().unwrap().changed()), ((0.0, 20.0), false));

        // The start goes by keyframes, two seconds apart, and the end by seconds.
        h.key(Key::Right);
        h.key(Key::Right);
        h.key(Key::Left);
        assert_eq!(range(&h), (2.0, 20.0));
        let strip = h.all(Role::Canvas).into_iter().chain(h.all(Role::Image)).find(|e| e.name() == Some("Часть клипа")).unwrap().rect();
        let (inner, y) = (strip.w - 2.0 * HANDLE, strip.y + strip.h / 2.0);
        let x = |t: f32| strip.x + HANDLE + t / 20.0 * inner;
        // Held by its middle, the grip of the end does not jump.
        let half = HANDLE / 2.0;
        h.press_at((x(20.0) + half, y));
        assert_eq!(range(&h), (2.0, 20.0));
        h.move_to((x(15.0) + half, y));
        h.release_at((x(15.0) + half, y));
        assert_eq!(range(&h), (2.0, 15.0));
        h.key(Key::Left);
        assert_eq!(range(&h), (2.0, 14.0));
        // A press between them brings the nearer one, and they do not pass each other.
        h.click_at((x(6.7), y));
        assert_eq!(range(&h), (6.0, 14.0));
        h.drag_at((x(6.0) - half, y), (x(19.0), y));
        assert_eq!(range(&h), (12.0, 14.0));
        h.drag_at((x(12.0) - half, y), (x(6.0) - half, y));

        // Typed, each goes where it can; what is no time changes nothing.
        let enter = |h: &mut Harness<Host>, name: &str, text: &str| {
            h.click(Role::TextInput, name);
            h.shortcut(cpui::Shortcut::command('a'));
            h.type_text(text);
            h.key(Key::Enter);
        };
        enter(&mut h, "Конец", "0:17");
        assert_eq!(range(&h), (6.0, 17.0));
        h.key(Key::Left);
        assert_eq!(range(&h), (6.0, 16.0));
        enter(&mut h, "Начало", "7,4");
        assert_eq!(range(&h), (8.0, 16.0));
        enter(&mut h, "Начало", "потом");
        enter(&mut h, "Конец", "9:99");
        assert_eq!(range(&h), (8.0, 20.0));
        // Left for the other one without Enter, it counts too, and in it the arrows move the caret.
        h.click(Role::TextInput, "Конец");
        h.shortcut(cpui::Shortcut::command('a'));
        h.type_text("14");
        h.click(Role::TextInput, "Начало");
        h.key(Key::Left);
        assert_eq!((range(&h), h.app.0.library.trim.as_ref().unwrap().end), ((8.0, 14.0), false));
        h.shortcut(cpui::Shortcut::command('a'));
        h.type_text("0:06");
        h.key(Key::Enter);

        h.click(Role::Button, "Сохранить копию");
        wait(&mut h, |a| a.clips.len() == 2);
        let c = &h.app.0.clips[1];
        assert_eq!(c.asked, None);
        assert_eq!((c.path.clone(), c.secs, c.title.as_str(), &c.tags), (dir.join("2026-12-25 22-30-15 Клатч (2).mp4"), 8.0, "Клатч", &vec!["ace".to_owned()]));
        assert!(c.rest.is_empty());
        assert_eq!(c.bytes, std::fs::metadata(&c.path).unwrap().len());
        assert!(h.find(Role::Button, "Отмена").is_none());
        assert_eq!(std::fs::read(&path).unwrap(), whole);

        // What cannot be read says so and is not saved.
        std::fs::write(&path, "x").unwrap();
        h.app.0.clips.pop();
        h.frame();
        h.click(Role::Button, "Действия с клипом");
        h.click(Role::MenuItem, "Обрезать…");
        wait(&mut h, |a| a.library.trim.as_ref().is_some_and(|t| t.error.is_some()));
        h.click(Role::Button, "Отмена");
        assert!(h.app.0.library.trim.is_none());
        remove(&dir);
    }

    #[test]
    fn a_clip_is_replaced_by_its_part() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("clipper-replace-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("2026-12-25 22-30-15 Клатч.mp4");
        let old = dir.join("2026-12-25 22-30-15 Клатч (2).mp4");
        crate::mp4::tests::sample_file(&path, 20);
        let whole = std::fs::read(&path).unwrap();
        let files = || std::fs::read_dir(&dir).unwrap().count();
        let mut app = Clipper::new(None, true);
        let clip = Clip { path: path.clone(), title: "Клатч".into(), secs: 20.0, bytes: whole.len() as u64, ..Clip::default() };
        app.clips = vec![clip.clone()];
        app.panel.page = Page::Clips;
        let mut h = Harness::with(Setup::new().size(760.0, 720.0), Host(app));

        // While another program has it open, nothing changes, and the dialog says why.
        h.click(Role::Button, "Действия с клипом");
        h.click(Role::MenuItem, "Обрезать…");
        wait(&mut h, |a| a.library.trim.as_ref().is_some_and(|t| t.movie.is_some()));
        assert!(!h.app.0.library.trim.as_ref().unwrap().changed());
        h.key(Key::Right);
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&path).unwrap();
        h.click(Role::Button, "Заменить");
        wait(&mut h, |a| a.library.trim.as_ref().is_some_and(|t| t.error.is_some() && !t.working && !t.let_go));
        assert!(h.app.0.library.trim.as_ref().unwrap().error.as_ref().unwrap().contains("файл открыт"));
        assert_eq!((std::fs::read(&path).unwrap() == whole, files(), h.app.0.clips.len()), (true, 1, 1));
        drop(held);

        // The recycle bin of the user is left alone here.
        let movie = Movie::open(&path).unwrap();
        let done = replace(&movie, &clip, 2.0, 10.0, |p| p == old).unwrap();
        assert_eq!((std::fs::read(&old).unwrap() == whole, Movie::open(&path).unwrap().secs, files()), (true, 8.0, 2));
        h.app.0.library.trim.as_mut().unwrap().working = true;
        h.app.0.on_trimmed(&path, Ok(done));
        let app = &mut h.app.0;
        let list = |app: &Clipper| app.clips.iter().map(|c| (c.path.clone(), c.title.clone(), c.secs)).collect::<Vec<_>>();
        assert_eq!(list(app), [(old.clone(), "Клатч".into(), 20.0), (path.clone(), "Клатч".into(), 8.0)]);
        assert!(app.library.trim.is_none() && app.panel.error.is_none());

        // Where there is no bin, the whole one stays in sight.
        let done = replace(&Movie::open(&path).unwrap(), &app.clips[1].clone(), 0.0, 4.0, |_| false).unwrap();
        app.on_trimmed(&path, Ok(done));
        assert!(app.panel.error.as_ref().is_some_and(|e| e.contains("(3).mp4")) && app.clips.len() == 3 && files() == 3);
        remove(&dir);
    }

    #[test]
    fn what_is_cut_off_falls_before_the_dialog_closes() {
        let frames: Vec<Frame> = (0..13).map(|i| film::tests::scene(f64::from(i) * 5.0)).collect();
        let trim = example(frames, false, Stock::Grey);
        let path = trim.path.clone();
        let mut app = Clipper::new(None, true);
        app.clips = vec![Clip { path: path.clone(), secs: 60.0, ..Clip::default() }];
        app.panel.page = Page::Clips;
        app.library.trim = Some(trim);
        struct Open(Host, bool);
        impl cpui::App for Open {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                if !std::mem::replace(&mut self.1, true) {
                    ui.open_dialog(DIALOG);
                }
                self.0.ui(ui);
            }
        }
        let mut h = Harness::with(Setup::new().size(760.0, 720.0).motion(true), Open(Host(app), false));
        h.settle();
        let trim = |h: &mut Harness<Open>| h.app.0.0.library.trim.take().unwrap();
        // If saving fails, the film is whole again.
        let mut t = trim(&mut h);
        t.let_fall();
        assert_eq!((t.falling.len(), t.cut.is_some()), (2, true));
        t.working = true;
        h.app.0.0.library.trim = Some(t);
        h.app.0.0.on_trimmed(&path, Err("x".into()));
        h.frame();
        let mut t = trim(&mut h);
        assert_eq!((t.falling.len(), t.cut, t.working), (0, None, false));

        t.let_fall();
        t.working = true;
        h.app.0.0.library.trim = Some(t);
        let part = Clip { path: "part.mp4".into(), ..Clip::default() };
        // As it is once the new clip is there.
        let t = h.app.0.0.library.trim.as_mut().unwrap();
        (t.working, t.done) = (false, true);
        h.app.0.0.clips.push(part);
        h.frame();
        assert!(h.app.0.0.library.trim.is_some() && !h.app.0.0.trimming());
        let began = Instant::now();
        while h.app.0.0.library.trim.is_some() {
            assert!(began.elapsed().as_secs() < 5);
            std::thread::sleep(Duration::from_millis(10));
            h.frame();
        }
        h.settle();
        assert!(h.find(Role::Button, "Отмена").is_none());
    }

    #[test]
    fn times_are_understood() {
        assert_eq!(["1:05", "65", " 0:07,5 ", "2.5"].map(seconds), [Some(65.0), Some(65.0), Some(7.5), Some(2.5)]);
        assert_eq!(["", ":", "1:", "a", "-3", "1:2:3", "1.5:00", "+1"].map(seconds), [None; 8]);
    }

    /// The dialog as it is with a clip of a minute.
    pub fn example(frames: Vec<Frame>, end: bool, stock: Stock) -> Trim {
        let path = std::env::temp_dir().join(format!("clipper-example-{}.mp4", std::process::id()));
        crate::mp4::tests::sample_file(&path, 60);
        let movie = Movie::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let large = (!frames.is_empty()).then(|| (0..768 * 432).map(|i| (i / 768 * 200 / 432 + i % 768 / 12) as u8).chain((0..768 * 432 / 2).map(|i| (100 + i % 384 / 5) as u8)).collect());
        let reader = Reader::still((768, 432), large, frames);
        let loading = Arc::default();
        Trim { path, loading, to: 48.0, from: 14.0, movie: Some(Arc::new(movie)), reader, typed: Default::default(), frames: Vec::new(), strip: None, cells: 0, large: None, stock, end, grip: None, working: false, cut: None, falling: Vec::new(), done: false, let_go: false, error: None }
    }

    /// Shows a real clip with the recorder's program and its libraries, which are looked for in
    /// `engine` beside the tests, and draws it into `OUT`: `CLIP=file OUT=folder cargo test real_frames -- --ignored`.
    /// `STOCK=sepia` shows it on that film.
    #[test]
    #[ignore]
    fn real_frames() {
        let [clip, out] = ["CLIP", "OUT"].map(|v| PathBuf::from(std::env::var(v).unwrap()));
        let movie = Movie::open(&clip).unwrap();
        let mut source = Source::start(&clip).unwrap();
        let size = (768, 432);
        // Forth and back, at keyframes and just before them.
        let key = movie.keys[movie.keys.len() / 2];
        for (i, at) in [0.0, key, key - BEFORE, key + 1.0, key + 1.5, movie.secs - BEFORE, 1.0].into_iter().enumerate() {
            let began = std::time::Instant::now();
            let yuv = source.yuv(at, size).unwrap();
            println!("{at:.3} {:?}", began.elapsed());
            std::fs::write(out.join(format!("frame-{i}-{at:.3}.yuv")), yuv).unwrap();
        }
        // And the dialog itself, once all its pictures are there.
        let stock = crate::stock::tests::asked();
        let mut app = Clipper::new(None, true);
        app.config.lock().unwrap().set_stock(stock);
        app.clips = Vec::new();
        app.panel.page = Page::Clips;
        let mut target = cpui::Offscreen::with_fonts(760.0, 720.0, 1.5, &look::fonts()).unwrap();
        let mut ctx = cpui::Context::new(look::theme());
        let mut host = Opening(Host(app), Some(clip));
        for _ in 0..300 {
            ctx.frame(&mut target, &mut host);
            std::thread::sleep(Duration::from_millis(10));
        }
        let trim = host.0.0.library.trim.as_ref().unwrap();
        assert!(!trim.reader.failed() && trim.large.is_some() && trim.strip.is_some() && trim.frames.len() == trim.cells);
        let s = target.snapshot();
        let bytes: Vec<u8> = s.pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
        std::fs::write(out.join(format!("trim-real-{}x{}.bgra", s.width, s.height)), bytes).unwrap();

        // Its face, in the list and unfolded. The file is let go of as soon as that is given up.
        let clip = Clip { path: host.1.take().unwrap_or(host.0.0.library.trim.take().unwrap().path), secs: movie.secs, ..Clip::default() };
        let copy = out.join("face.mp4");
        std::fs::copy(&clip.path, &copy).unwrap();
        let making = Making::start(&copy, clip.secs, || panic!("given up"));
        std::thread::sleep(Duration::from_millis(100));
        assert!(std::fs::remove_file(&copy).is_err());
        making.close();
        std::fs::remove_file(&copy).unwrap();
        let mut app = Clipper::new(None, true);
        app.config.lock().unwrap().set_stock(stock);
        app.panel.page = Page::Clips;
        app.new_face(&clip.path, clip.secs);
        let began = std::time::Instant::now();
        let Ok(Message::Faced(path)) = app.messages.recv_timeout(Duration::from_secs(20)) else { panic!() };
        println!("face {:?}", began.elapsed());
        app.on_faced(&path);
        app.clips = vec![clip];
        let mut ctx = cpui::Context::new(look::theme());
        let mut host = Host(app);
        for (name, at) in [("list", None), ("unfolded", Some((400.0, 128.0)))] {
            for (pressed, released) in [(at.is_some(), false), (false, at.is_some())].into_iter().chain([(false, false); 40]) {
                ctx.input.pointer = at;
                (ctx.input.pressed, ctx.input.released, ctx.input.down) = (pressed, released, pressed);
                ctx.frame(&mut target, &mut host);
                std::thread::sleep(Duration::from_millis(10));
            }
            let s = target.snapshot();
            let bytes: Vec<u8> = s.pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
            std::fs::write(out.join(format!("face-{name}-{}x{}.bgra", s.width, s.height)), bytes).unwrap();
        }
        film::drop_face(&path);
    }
}
