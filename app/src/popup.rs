//! The window a clip is saved from: what to call it, what was understood of that, and how much of
//! the buffer it takes. Once saved, it shrinks into a note of how that went.
use std::time::{Duration, Instant};

use cpui::{Bitmap, CursorIcon, IconName, Key, Options, Path, Rect, Response, Sizing, StrokeStyle, Style, Ui, Window};

use crate::doctor::Level;
use crate::film::{self, Frame};
use crate::glow::{self, Found, Glows, Selection};
use crate::look::{self, BLACK, DIM, HANDLE, RAISED, SOFT, STRONG, WHITE};
use crate::nlu::{self, Parsed};
use crate::recorder::Segment;
use crate::roll::Rolling;
use crate::text as t;

/// Room around the card for its shadow, inside the window.
pub const MARGIN: f32 = 20.0;
pub const SIZE: (f32, f32) = (720.0, 178.0);
const CARD: (f32, f32) = (SIZE.0 - 2.0 * MARGIN, SIZE.1 - 2.0 * MARGIN);
/// A note of one line, and how tall one of two is.
const NOTE: (f32, f32) = (300.0, 44.0);
const NOTE_TWO: f32 = 62.0;
/// The window of a note has room for the largest one, as a window that is open keeps its size.
pub const TOAST: (f32, f32) = (SIZE.0, NOTE_TWO + 2.0 * MARGIN);
/// The strip of pictures of the buffer.
const STRIP: (f32, f32) = (640.0, 28.0);
const OUT: f32 = 4.0;
/// The picture shown while it is held, and the room for that under the card.
const LARGE: (f32, f32) = (256.0, 144.0);
const UNDER: f32 = 156.0;
/// How much lower the card is with a plain bar.
const PLAIN: f32 = 24.0;
/// Seconds an arrow key adds or takes.
const STEP: f64 = 15.0;
const SHORTEST: f64 = 3.0;
/// Seconds the window takes to appear, to shrink into the note, and the note to go.
const ENTER: f32 = 0.14;
const SHRINK: f32 = 0.28;
const LEAVE: f32 = 0.2;

pub fn window(id: u64) -> Window {
    Window::named(("clip", id))
}

pub fn toast_window() -> Window {
    Window::named("saved")
}

pub fn options(title: &str, size: (f32, f32), focused: bool) -> Options {
    let o = Options::new(title).size(size.0, size.1).resizable(false).decorations(false).transparent(true).fonts(look::fonts());
    o.always_on_top(true).skip_taskbar(true).focused(focused)
}

/// Of the window of a note. What is under it is to be clicked, and it is opened so: a window that
/// lets the pointer through only once it is shown is black around the card until it is drawn again,
/// and a note is drawn once.
pub fn toast_options() -> Options {
    options(t::window_saved(), TOAST, false).click_through(true)
}

/// The window after Enter.
struct Leaving {
    since: Instant,
    /// How saving went, whether badly, and when that was known.
    result: Option<(String, bool, Instant)>,
}

pub struct Popup {
    pub id: u64,
    pub text: String,
    /// The name it opened with, which is no title of the user's.
    pub suggested: String,
    /// Seconds in the buffer and what they show, once the recorder has answered.
    pub marked: Option<(f64, Vec<Segment>)>,
    /// The most the buffer holds, which stands for what is in it until the recorder has answered.
    buffer_secs: f64,
    /// The recorder did not take the request.
    pub dead: bool,
    /// Tags to complete, the likeliest first.
    pub tags: Vec<String>,
    /// Where to open, in physical pixels.
    monitor: [i32; 4],
    /// Since when it is on the screen.
    shown: Option<Instant>,
    /// Times left to ask for the keyboard, which the system may refuse at first.
    grabs: u8,
    /// The length set with the arrows or the mouse while the text names none.
    picked: Option<f64>,
    frames: Vec<Frame>,
    strip: Option<Bitmap>,
    /// Whether to show them, or a plain bar.
    film: bool,
    /// The middle of the grip in the strip, whether it is held, and by which point from the cut.
    handle: f32,
    dragging: bool,
    grip: Option<f32>,
    /// The picture shown large, and which it is.
    large: Option<(usize, Bitmap)>,
    leaving: Option<Leaving>,
    glows: Glows,
    selection: Selection,
    clock: Rolling,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Save,
    Cancel,
    Doctor,
    /// The note after saving has been up long enough.
    Gone,
}

/// What is recorded in the last `secs`, oldest first, each once. Glimpses are left out.
pub fn sources(timeline: &[Segment], secs: f64) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in timeline {
        if s.from.min(secs) - s.to >= 0.5 && !out.contains(&s.name) {
            out.push(s.name.clone());
        }
    }
    out
}

/// The rest of the likeliest tag that begins as the last word of `text` does.
fn completion(text: &str, tags: &[String]) -> Option<String> {
    let word = &text[text.rfind(char::is_whitespace).map_or(0, |i| i + 1)..];
    let start = word.strip_prefix('#')?.to_lowercase();
    let used: Vec<String> = nlu::parse(text).tags.into_iter().map(|t| t.0).filter(|t| *t != start).collect();
    let tag = tags.iter().find(|t| t.starts_with(&start) && t.len() > start.len() && !used.contains(t))?;
    Some(tag[start.len()..].to_owned())
}

pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

impl Popup {
    pub fn new(id: u64, suggested: String, buffer_secs: f64, monitor: [i32; 4], film: bool) -> Popup {
        Popup {
            id,
            text: suggested.clone(),
            suggested,
            marked: None,
            buffer_secs,
            dead: false,
            tags: Vec::new(),
            monitor,
            shown: None,
            grabs: 20,
            picked: None,
            frames: Vec::new(),
            strip: None,
            film,
            handle: 0.0,
            dragging: false,
            grip: None,
            large: None,
            leaving: None,
            glows: Glows::default(),
            selection: Selection::default(),
            clock: Rolling::default(),
        }
    }

    /// Of the window.
    pub fn size(&self) -> (f32, f32) {
        (SIZE.0, if self.film { SIZE.1 + UNDER } else { SIZE.1 - PLAIN })
    }

    pub fn parsed(&self) -> Parsed {
        if self.text == self.suggested { Parsed::default() } else { nlu::parse(&self.text) }
    }

    /// The length asked for, if any was.
    fn asked(&self, parsed: &Parsed) -> Option<f64> {
        parsed.secs.or(self.picked)
    }

    /// How much will be kept: what was asked for, as far as the buffer reaches, or else all of it.
    pub fn secs(&self, parsed: &Parsed) -> f64 {
        let have = self.marked.as_ref().map(|m| m.0);
        match (self.asked(parsed), have) {
            (Some(asked), Some(have)) => asked.min(have),
            (Some(asked), None) => asked,
            (None, have) => have.unwrap_or(self.buffer_secs),
        }
    }

    pub fn set_frames(&mut self, frames: Vec<Frame>) {
        let secs = self.marked.as_ref().map_or(0.0, |m| m.0);
        self.strip = film::strip(&frames, secs, STRIP.0, STRIP.1);
        self.frames = frames;
    }

    /// The picture to know the clip by.
    pub fn face(&self, secs: f64) -> Option<Vec<u8>> {
        film::face(&self.frames, secs)
    }

    /// Turns the window into a note: the clip is being saved.
    pub fn leave(&mut self) {
        self.grabs = 0;
        self.leaving = Some(Leaving { since: Instant::now(), result: None });
    }

    /// How saving went.
    pub fn finish(&mut self, text: String, bad: bool) {
        if let Some(l) = &mut self.leaving {
            l.result = Some((text, bad, Instant::now()));
        }
    }

    /// Changes the length, in the text if it is written there.
    fn set_secs(&mut self, ui: &mut Ui<'_>, input: &Response, parsed: &Parsed, secs: f64) {
        let have = self.marked.as_ref().map_or(self.buffer_secs, |m| m.0);
        let secs = secs.min(have).max(SHORTEST.min(have));
        if nlu::clock_text(secs) == nlu::clock_text(self.asked(parsed).unwrap_or_else(|| self.secs(parsed))) {
            return;
        }
        if let Some(range) = parsed.length.first() {
            let last = nlu::lead_for(&self.text[range.clone()]);
            ui.replace_text(input, range.clone(), &format!("{last} {}", nlu::clock_text(secs)));
        } else {
            self.picked = Some(secs);
        }
        ui.request_repaint();
    }

    pub fn show(&mut self, ui: &mut Ui<'_>) -> Option<Outcome> {
        let first = self.shown.is_none();
        if first {
            // By the card: the room under it does not count.
            place(ui, self.monitor, SIZE, 0.3);
        }
        let now = Instant::now();
        let still = ui.theme().motion == 0.0;
        let part = |since: Instant, secs: f32| if still { 1.0 } else { ((now - since).as_secs_f32() / secs).min(1.0) };
        let enter = part(*self.shown.get_or_insert(now), ENTER);
        let (mut shrink, mut fade) = (0.0, 0.0);
        if let Some(l) = &self.leaving {
            // The game under it gets the mouse back at once.
            ui.set_click_through(true);
            shrink = part(l.since, SHRINK);
            if let Some((_, bad, at)) = &l.result {
                // Not before it has become a note.
                let hold = Duration::from_millis(if *bad { 5000 } else { 1500 });
                let until = (*at).max(l.since + Duration::from_secs_f32(SHRINK)) + hold;
                if now >= until {
                    fade = part(until, LEAVE);
                } else {
                    ui.request_repaint_after(until - now);
                }
                if fade >= 1.0 {
                    return Some(Outcome::Gone);
                }
            } else {
                ui.request_repaint_after(Duration::from_millis(50));
            }
        }
        if enter < 1.0 || (shrink > 0.0 && shrink < 1.0) || fade > 0.0 {
            ui.request_repaint();
        }

        let mut outcome = None;
        let note = match &self.leaving {
            Some(Leaving { result: Some((text, ..)), .. }) => note_size(text),
            _ => NOTE,
        };
        let note = (ui.spring("note", note.0), ui.spring("note tall", note.1));
        let s = ease_out(shrink);
        let tall = if self.film { CARD.1 } else { CARD.1 - PLAIN };
        let size = (CARD.0 + (note.0 - CARD.0) * s, tall + (note.1 - tall) * s);
        let lift = 8.0 * (1.0 - ease_out(enter)) - 6.0 * fade;
        // Around the middle of the card, not of the window, which has room under it.
        let top = MARGIN + (tall - size.1) / 2.0;
        ui.stack().fill().children(|ui| {
        ui.column().fill().items_center().pt(top).translate(0, lift).children(|ui| {
            // Never quite unseen, for a frame drawn late would then show nothing.
            let light = Style::stack().opacity(ease_out(enter).max(0.05) * (1.0 - fade));
            let card = ui.stack().style(light).size(size.0, size.1).bg(BLACK).border(1, look::LINE).rounded(16).shadow_lg().drag_window();
            // Inside it, as what clips its content would clip its shadow too.
            card.children(|ui| ui.stack().fill().rounded(16).overflow_hidden().children(|ui| {
                let form = 1.0 - shrink / 0.4;
                if form > 0.0 {
                    let light = Style::column().opacity(form);
                    ui.column().style(light).size(CARD.0, tall).pl(20).pr(14).pt(10).pb(if self.film { 14.0 - OUT } else { 14.0 }).gap(4).children(|ui| outcome = self.form(ui, first));
                }
                if let Some(l) = &self.leaving {
                    let light = Style::row().opacity(((shrink - 0.4) / 0.6).max(0.0));
                    ui.row().style(light).fill().px(14).gap(8).items_center().children(|ui| match &l.result {
                        Some((text, bad, _)) => note_ui(ui, text, if *bad { Level::Bad } else { Level::Good }),
                        None => note_ui(ui, t::saving(), Level::Waiting),
                    });
                }
            }));
        });
        self.closer(ui);
        });
        if first {
            return None;
        }
        if in_front(ui) {
            // Only until it has it once: after that the user may well have gone elsewhere.
            self.grabs = 0;
        } else if self.grabs > 0 {
            self.grabs -= 1;
            ui.focus_window();
        }
        if self.grabs > 0 {
            ui.request_repaint_after(Duration::from_millis(40));
        }
        outcome.filter(|_| self.leaving.is_none())
    }

    fn form(&mut self, ui: &mut Ui<'_>, first: bool) -> Option<Outcome> {
        let mut outcome = None;
        if ui.take_key(Key::Escape) {
            outcome = Some(Outcome::Cancel);
        }
        let parsed = self.parsed();
        if parsed.secs.is_some() {
            self.picked = None;
        }
        // The arrows go to the next whole step.
        let now = self.secs(&parsed);
        let mut wanted = None;
        if ui.take_key(Key::Up) {
            wanted = Some(((now + 0.5) / STEP).floor() * STEP + STEP);
        }
        if ui.take_key(Key::Down) {
            wanted = Some(((now - 0.5) / STEP).ceil() * STEP - STEP);
        }
        let at_end = self.selection.caret == Some(self.text.len()) && !self.selection.any();
        let rest = completion(&self.text, &self.tags).filter(|_| at_end);
        let complete = rest.is_some() && ui.take_key(Key::Tab);

        // Brighter for the length, which decides what is kept.
        let length = parsed.length.iter().map(|r| Found { key: 0, range: r.clone(), value: parsed.secs.unwrap_or(0.0).to_bits(), alpha: 0.26 });
        let tags = parsed.tags.iter().enumerate().map(|(i, (_, r))| Found { key: i + 1, range: r.clone(), value: 0, alpha: 0.14 });
        let found: Vec<Found> = length.chain(tags).collect();
        let len = self.text.len();
        let input = ui
            .row()
            .w_fill()
            .h(46)
            .gap(12)
            .items_center()
            .children(|ui| {
                // An input takes its text size from the theme only.
                let mut theme = ui.theme();
                theme.font_size = 26.0;
                let input = ui.with_theme(theme, |ui| {
                    let glows = &mut self.glows;
                    let under = |p: &mut cpui::Painter<'_>, font, text: &str| {
                        if let Some(rest) = &rest {
                            let x = p.measure(font, text) - glows.scroll;
                            p.text(font, (x, 0.0), rest, STRONG);
                            let hint = cpui::Font::ui(11.0);
                            p.text(hint, (x + p.measure(font, rest) + 8.0, p.size().1 / 2.0 - 5.0), "Tab", DIM);
                        }
                        glows.paint(p, font, text, &found);
                    };
                    glow::over(ui, &mut self.selection, &mut self.text, under, |ui, text| {
                        ui.text_input(text).unframed().w_fill().autofocus().aria_label(t::clip_name()).response()
                    })
                });
                if round(ui, IconName::Check, t::save_enter(), 40.0, true).clicked() {
                    outcome = Some(Outcome::Save);
                }
                input
            });
        self.glows.scroll = ui.scroll_offset(&input);
        if self.glows.moving {
            ui.request_repaint();
        }
        if first {
            ui.focus(&input);
            ui.select_text(&input, 0..len);
        }
        if input.submitted() {
            outcome = Some(Outcome::Save);
        }
        if let Some(rest) = rest.filter(|_| complete) {
            ui.replace_text(&input, len..len, &format!("{rest} "));
        }
        ui.row().w_fill().h(24).gap(8).items_center().children(|ui| {
            self.info(ui, &parsed);
            ui.row().gap(2).children(|ui| {
                if round(ui, IconName::Settings, t::open_clipper(), 24.0, false).clicked() {
                    outcome = Some(Outcome::Doctor);
                }
                if round(ui, IconName::Close, t::cancel_esc(), 24.0, false).clicked() {
                    outcome = Some(Outcome::Cancel);
                }
            });
        });
        ui.spacer();
        if let Some(secs) = self.buffer(ui, &input, &parsed) {
            wanted = Some(secs);
        }
        if let Some(secs) = wanted {
            self.set_secs(ui, &input, &parsed, secs);
        }
        outcome
    }

    /// The buffer with the part to keep, whose start can be dragged. Returns the length asked for.
    fn buffer(&mut self, ui: &mut Ui<'_>, input: &Response, parsed: &Parsed) -> Option<f64> {
        let secs = self.secs(parsed);
        let (have, parts) = self.marked.as_ref().map_or((0.0, &[][..]), |(secs, parts)| (*secs, parts));
        // The part to keep flows to what was asked for.
        let kept = f64::from(ui.spring("kept", secs as f32));
        if !self.film {
            ui.row().w(STRIP.0).children(|ui| look::timeline(ui, 4.0, have, parts, kept));
            return None;
        }
        let cut = if have > 0.0 { (1.0 - kept / have).clamp(0.0, 1.0) as f32 * STRIP.0 } else { 0.0 };
        // Outside of what is kept, while there is room.
        let handle = (cut - HANDLE).max(0.0);
        self.handle = handle + HANDLE / 2.0;
        let film = ui.animate("film", if self.strip.is_some() { 1.0 } else { 0.0 });
        // The grip stands out of the strip, above and below.
        let area = ui.stack().size(STRIP.0, STRIP.1 + 2.0 * OUT).children(|ui| {
            if film < 1.0 {
                ui.column().style(Style::column().opacity(1.0 - film)).fill().justify_center().children(|ui| look::timeline(ui, 6.0, have, parts, kept));
            }
            if let Some(strip) = &self.strip {
                ui.column().style(Style::column().opacity(film)).fill().py(OUT).children(|ui| {
                    ui.image(strip).size(STRIP.0, STRIP.1);
                });
            }
            ui.canvas(Sizing::FILL, Sizing::FILL).track_pointer().aria_label(t::clip_start()).paint(|p| {
                let (w, h) = (p.size().0, STRIP.1);
                // It has no size yet on the first frame.
                if have <= 0.0 || w < STRIP.0 {
                    return;
                }
                let lit = p.response().hovered() || p.response().pressed();
                if film > 0.0 {
                    p.rounded(Rect::new(0.0, OUT, cut, h), [film::RADIUS, 0.0, 0.0, film::RADIUS], BLACK.alpha(0.68 * film));
                    // Where one thing gave way to another.
                    for s in parts.iter().skip(1) {
                        p.rect(Rect::new((1.0 - s.from / have) as f32 * w - 1.0, OUT, 2.0, h), BLACK.alpha(film));
                    }
                    let mut frame = Path::new();
                    frame.rounded_rect(Rect::new(handle + 1.0, OUT + 1.0, w - handle - 2.0, h - 2.0), film::RADIUS - 1.0);
                    p.stroke_path(&frame, StrokeStyle::new(2.0), WHITE.alpha(film));
                }
                look::grip(p, (handle + HANDLE / 2.0, OUT + h / 2.0), h + OUT * 2.0 - 4.0, lit, true);
            })
        });
        if area.hovered() || area.pressed() {
            ui.set_cursor(CursorIcon::ResizeHorizontal);
        }
        let pointer = ui.pointer().map(|p| p.0 - area.rect().x);
        self.dragging = area.pressed() && have > 0.0;
        if !self.dragging {
            self.grip = None;
            return None;
        }
        // The keyboard stays with the text.
        ui.focus(input);
        let x = pointer?;
        // Taken by the handle it does not jump; elsewhere it comes to the pointer.
        let held = (handle..handle + HANDLE).contains(&x);
        let grip = *self.grip.get_or_insert(if held { x - cut } else { 0.0 });
        Some((have * (1.0 - f64::from((x - grip) / STRIP.0))).round())
    }

    /// What the clip will begin with, large, under the handle while that is held.
    fn closer(&mut self, ui: &mut Ui<'_>) {
        let open = ui.animate("closer", if self.dragging && self.leaving.is_none() { 1.0 } else { 0.0 });
        if open <= 0.0 {
            return;
        }
        let secs = self.secs(&self.parsed());
        if let Some(i) = film::nearest(&self.frames, secs)
            && self.large.as_ref().is_none_or(|l| l.0 != i)
        {
            self.large = film::large(&self.frames, i).map(|b| (i, b));
        }
        let Some((_, large)) = &self.large else { return };
        // It grows out of the handle.
        let part = 0.35 + 0.65 * ease_out(open);
        let (w, h) = (LARGE.0 * part, LARGE.1 * part);
        let left = (MARGIN + 20.0 + self.handle - w / 2.0).clamp(MARGIN, SIZE.0 - MARGIN - w);
        let place = Style::stack().absolute().left(left).top(SIZE.1 - MARGIN + 8.0).opacity(open);
        ui.stack().style(place).size(w, h).bg(BLACK).rounded(12).shadow_lg().children(|ui| {
            ui.image(large).size(w, h).alt(t::clip_first_frame());
            ui.row().fill().items_end().p(8).children(|ui| {
                ui.row().h(22).px(8).items_center().bg(BLACK.alpha(0.78)).rounded(7).children(|ui| {
                    ui.text(format_args!("−{}", nlu::clock_text(secs))).text_size(13).font_semibold().tabular_nums(true);
                });
            });
        });
    }

    fn info(&mut self, ui: &mut Ui<'_>, parsed: &Parsed) {
        if self.dead {
            look::mark(ui, Level::Bad);
            ui.text(t::see_doctor()).text_size(13).w_fill().truncate();
            return;
        }
        let secs = self.secs(parsed);
        self.clock.show(ui, &nlu::clock_text(secs));
        if self.marked.is_some()
            && let Some(asked) = self.asked(parsed).filter(|a| *a > secs + 1.0)
        {
            ui.text(t::all_there_is(nlu::clock_text(asked))).text_size(13).text_color(WHITE);
        }
        for (tag, _) in parsed.tags.iter().take(4) {
            ui.text(format_args!("#{tag}")).text_size(13).font_medium().text_color(WHITE);
        }
        if parsed.tags.len() > 4 {
            ui.text(format_args!("+{}", parsed.tags.len() - 4)).text_size(13).text_color(SOFT);
        }
        let from = self.marked.as_ref().map(|(_, timeline)| sources(timeline, secs).join(" + "));
        ui.text(from.as_deref().unwrap_or("…")).text_size(13).text_color(DIM).w_fill().truncate();
    }
}

/// Of a note with this text: one line if it fits, or else two, and wider if they need it.
fn note_size(text: &str) -> (f32, f32) {
    // The mark and the room at the sides, and a letter of the font at its widest on average.
    const REST: f32 = 56.0;
    const LETTER: f32 = 8.2;
    let long = text.chars().count() as f32 * LETTER;
    if long + REST <= NOTE.0 {
        return NOTE;
    }
    // The first line ends before a word that does not fit, so half is not enough.
    let longest = text.split_whitespace().map(|w| w.chars().count()).max().unwrap_or(0) as f32 * LETTER;
    ((long / 2.0 + longest / 2.0 + REST).clamp(NOTE.0, CARD.0), NOTE_TWO)
}

fn note_ui(ui: &mut Ui<'_>, text: &str, level: Level) {
    look::mark(ui, level);
    ui.text(text).text_size(14).line_height(18).font_semibold().tabular_nums(true).w_fill().line_clamp(2);
}

/// A note in a window of its own, for what no save window is there to say.
pub fn toast(ui: &mut Ui<'_>, text: &str, bad: bool) {
    let size = note_size(text);
    ui.column().fill().pt(MARGIN).items_center().children(|ui| {
        ui.row().size(size.0, size.1).px(14).gap(8).items_center().bg(BLACK).border(1, look::LINE).rounded(16).shadow_lg().children(|ui| {
            note_ui(ui, text, if bad { Level::Bad } else { Level::Good });
        });
    });
}

/// Whether the window has the keyboard, asked of the system: CPUI takes it as given until told.
pub fn in_front(ui: &Ui<'_>) -> bool {
    use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match ui.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get() == crate::system::front_window(),
        _ => true,
    }
}

/// The screen that is at this place in physical pixels.
pub fn monitor(ui: &Ui<'_>, [x, y, w, h]: [i32; 4]) -> Option<cpui::Monitor> {
    // Screens are told apart by where they are in pixels, which only roughly is their place in
    // logical ones when they differ in scale.
    let far = |m: &&cpui::Monitor| {
        let (b, s) = (m.bounds, m.scale);
        [b.x * s - x as f32, b.y * s - y as f32, b.w * s - w as f32, b.h * s - h as f32].iter().map(|d| d.abs()).sum::<f32>()
    };
    ui.monitors().iter().min_by(|a, b| far(a).total_cmp(&far(b))).copied()
}

/// Puts a window that is opening in the middle of a screen, `down` of the way from its top.
pub fn place(ui: &mut Ui<'_>, screen: [i32; 4], size: (f32, f32), down: f32) {
    if let Some(b) = monitor(ui, screen).map(|m| m.bounds) {
        ui.set_window_position(b.x + (b.w - size.0) / 2.0, b.y + (b.h - size.1) * down);
    }
}

fn round(ui: &mut Ui<'_>, icon: IconName, name: &str, size: f32, solid: bool) -> cpui::Response {
    let area = ui.canvas(size, size).focusable().rounded(size / 2.0).aria_label(name).aria_role(cpui::accesskit::Role::Button);
    let response = area.paint(|p| {
        let hovered = p.response().hovered();
        let (back, front) = match (solid, hovered) {
            (true, false) => (Some(WHITE), BLACK),
            (true, true) => (Some(SOFT), BLACK),
            (false, true) => (Some(RAISED), WHITE),
            (false, false) => (None, DIM),
        };
        if let Some(back) = back {
            p.rounded(Rect::new(0.0, 0.0, size, size), size / 2.0, back);
        }
        let (side, at) = (size / 2.0, size / 4.0);
        p.icon(icon, Rect::new(at, at, side, side), front);
    });
    ui.tooltip_with(&response, name);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Host(Popup, Option<Outcome>);
    impl cpui::App for Host {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if let Some(o) = self.0.show(ui) {
                self.1 = Some(o);
            }
        }
    }

    fn host() -> cpui_test::Harness<Host> {
        let mut popup = Popup::new(1, "Lethal Company".into(), 300.0, [0, 0, 1920, 1080], true);
        popup.marked = Some((300.0, vec![seg("Desktop", 300.0, 100.0), seg("Lethal Company", 100.0, 0.0)]));
        popup.tags = vec!["ace".into(), "смешное".into(), "смех".into()];
        cpui_test::Harness::with(cpui_test::Setup::new().size(SIZE.0, SIZE.1 + UNDER), Host(popup, None))
    }

    #[test]
    fn typing_replaces_the_name_and_enter_saves() {
        let mut h = host();
        assert!(h.find(cpui_test::Role::Label, "5:00").is_some());
        assert!(h.find(cpui_test::Role::Label, "Desktop + Lethal Company").is_some());
        h.type_text("Клатч последние 3 минуты #ace");
        assert_eq!(h.app.0.text, "Клатч последние 3 минуты #ace");
        for shown in ["3:00", "#ace", "Desktop + Lethal Company"] {
            assert!(h.find(cpui_test::Role::Label, shown).is_some(), "{shown}");
        }
        h.key(Key::Enter);
        assert_eq!(h.app.1, Some(Outcome::Save));
    }

    #[test]
    fn a_note_is_opened_click_through() {
        let o = toast_options();
        assert!(o.transparent && o.click_through && !o.focused);
    }

    #[test]
    fn a_note_grows_with_its_text() {
        assert_eq!(note_size("Сохранено · 3:01 · 84.2 МБ"), NOTE);
        assert_eq!(note_size("Клип не сохранён: рекордер не запущен"), (NOTE.0, NOTE_TWO));
        let long = note_size("Клип сохранён, но не попал в список: Отказано в доступе. (os error 5)");
        assert!(long.0 > NOTE.0 && long.0 < CARD.0 && long.1 == NOTE_TWO);
        assert_eq!(note_size(&"слово ".repeat(100)).0, CARD.0);
    }

    #[test]
    fn escape_and_the_buttons() {
        let mut h = host();
        h.key(Key::Escape);
        assert_eq!(h.app.1.take(), Some(Outcome::Cancel));
        for (name, outcome) in [("Сохранить (Enter)", Outcome::Save), ("Отмена (Esc)", Outcome::Cancel), ("Открыть Clipper", Outcome::Doctor)]  {
            h.click(cpui_test::Role::Button, name);
            assert_eq!(h.app.1.take(), Some(outcome), "{name}");
        }
    }

    #[test]
    fn ctrl_backspace_deletes_a_word() {
        let mut h = host();
        h.type_text("Клатч 1в4 #ace");
        for left in ["Клатч 1в4 ", "Клатч ", "", ""] {
            h.shortcut(cpui::Shortcut::command(Key::Backspace));
            assert_eq!(h.app.0.text, left);
        }
        h.type_text("Один два");
        h.shortcut(cpui::Shortcut::command('a'));
        h.shortcut(cpui::Shortcut::command(Key::Backspace));
        assert_eq!(h.app.0.text, "");
    }

    #[test]
    fn the_handle_does_not_jump() {
        let mut h = host();
        h.app.0.picked = Some(30.0);
        h.key(Key::End);
        // At 0:30 of 5:00 it is just left of 576.
        let (left, y) = (MARGIN + 20.0, SIZE.1 - MARGIN - 28.0);
        h.press_at((left + 566.0, y));
        assert_eq!(h.app.0.secs(&h.app.0.parsed()), 30.0);
        h.move_to((left + 246.0, y));
        h.release_at((left + 246.0, y));
        assert_eq!(h.app.0.secs(&h.app.0.parsed()), 180.0);
    }

    #[test]
    fn tab_completes_a_tag() {
        let mut h = host();
        h.type_text("Клатч #СМ");
        h.key(Key::Tab);
        assert_eq!(h.app.0.text, "Клатч #СМешное ");
        h.type_text("#см");
        h.key(Key::Tab);
        assert_eq!(h.app.0.text, "Клатч #СМешное #смех ");
        assert_eq!(completion("ace", &["ace".into()]), None);
        assert_eq!(completion("#", &["ace".into()]).as_deref(), Some("ace"));
    }

    #[test]
    fn arrows_change_the_length() {
        let mut h = host();
        let secs = |h: &cpui_test::Harness<Host>| h.app.0.secs(&h.app.0.parsed());
        // There is nothing past the whole buffer.
        h.key(Key::Up);
        assert_eq!(secs(&h), 300.0);
        h.key(Key::Down);
        assert_eq!(secs(&h), 285.0);
        h.app.0.picked = Some(30.0);
        h.key(Key::Up);
        assert_eq!((secs(&h), h.app.0.text.as_str()), (45.0, "Lethal Company"));
        for _ in 0..5 {
            h.key(Key::Down);
        }
        assert_eq!(secs(&h), SHORTEST);
        // Written in the text, it changes there.
        h.type_text("Клатч 100 секунд #ace");
        h.key(Key::Up);
        assert_eq!((secs(&h), h.app.0.text.as_str()), (105.0, "Клатч последние 1:45 #ace"));
        h.key(Key::Down);
        assert_eq!((secs(&h), h.app.0.text.as_str()), (90.0, "Клатч последние 1:30 #ace"));
    }

    #[test]
    fn without_a_length_the_whole_buffer_is_kept() {
        let mut h = host();
        let secs = |h: &cpui_test::Harness<Host>| h.app.0.secs(&h.app.0.parsed());
        h.type_text("Клатч #ace");
        for have in [300.0, 42.0, 301.5] {
            h.app.0.marked = Some((have, vec![seg("Desktop", have, 0.0)]));
            assert_eq!(secs(&h), have);
        }
        h.app.0.marked = None;
        assert_eq!(secs(&h), 300.0);
        h.type_text(" 30с");
        assert_eq!(secs(&h), 30.0);
    }

    #[test]
    fn dragging_the_start_changes_the_length() {
        let mut h = host();
        for _ in 0..3 {
            h.key(Key::End);
        }
        // The strip is 640 wide and ends 20 from the edge of the card.
        let (left, y) = (MARGIN + 20.0, SIZE.1 - MARGIN - 28.0);
        h.drag_at((left + 576.0, y), (left + 320.0, y));
        assert_eq!(h.app.0.secs(&h.app.0.parsed()), 150.0);
        // The keyboard is still with the text, its caret where End put it.
        h.type_text("Клатч");
        assert_eq!((h.app.0.text.as_str(), h.app.0.secs(&h.app.0.parsed())), ("Lethal CompanyКлатч", 150.0));
    }

    #[test]
    fn leaves_with_a_note() {
        let mut h = host();
        h.app.0.leave();
        h.app.0.finish("Сохранено".into(), false);
        std::thread::sleep(Duration::from_millis(400));
        h.key(Key::Enter);
        assert!(h.find(cpui_test::Role::Label, "Сохранено").is_some());
        assert_eq!(h.app.1, None);
        std::thread::sleep(Duration::from_millis(1800));
        h.key(Key::Enter);
        assert_eq!(h.app.1, Some(Outcome::Gone));
    }

    fn seg(name: &str, from: f64, to: f64) -> Segment {
        Segment { name: name.into(), from, to }
    }

    #[test]
    fn sources_follow_the_length() {
        let t = [seg("Desktop", 300.0, 100.0), seg("Lethal Company", 100.0, 20.0), seg("Desktop", 20.0, 0.0)];
        assert_eq!(sources(&t, 180.0), ["Desktop", "Lethal Company"]);
        assert_eq!(sources(&t, 60.0), ["Lethal Company", "Desktop"]);
        assert_eq!(sources(&t, 10.0), ["Desktop"]);
        assert_eq!(sources(&t, 20.2), ["Desktop"]);
    }
}
