//! The window a clip is saved from: what to call it, what was understood of that, and how much of
//! the buffer it takes. Once saved, it shrinks into a note of how that went.
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use cpui::{Bitmap, CursorIcon, IconName, Key, Options, Rect, Response, Sizing, Style, Ui, Window};

use crate::doctor::Level;
use crate::film::{self, Frame, Scrap};
use crate::glow::{self, Found, Glows, Selection};
use crate::look::{self, BLACK, DIM, HANDLE, RAISED, SOFT, STRONG, WHITE};
use crate::nlu::{self, Parsed};
use crate::recorder::Segment;
use crate::roll::Rolling;
use crate::stock::Stock;
use crate::text as t;

/// Room around the card for its shadow, inside the window.
pub const MARGIN: f32 = 20.0;
pub const SIZE: (f32, f32) = (720.0, 190.0);
const CARD: (f32, f32) = (SIZE.0 - 2.0 * MARGIN, SIZE.1 - 2.0 * MARGIN);
/// A note of one line, and how tall one of two is.
const NOTE: (f32, f32) = (300.0, 44.0);
const NOTE_TWO: f32 = 62.0;
/// The window of a note has room for the largest one, as a window that is open keeps its size.
pub const TOAST: (f32, f32) = (SIZE.0, NOTE_TWO + 2.0 * MARGIN);
/// The strip of pictures of the buffer, and the edges of the film above and below it.
const STRIP: (f32, f32) = (640.0, 28.0);
const BAND: f32 = 8.0;
/// The picture shown while it is held, and the room for that under the card.
const LARGE: (f32, f32) = (256.0, 144.0);
const UNDER: f32 = 156.0;
/// The room above the card, and on each side of it, for the picture that flies into the note.
pub const OVER: f32 = 112.0;
pub const BESIDE: f32 = 112.0;
/// How much lower the card is with a plain bar.
const PLAIN: f32 = 36.0;
/// Seconds an arrow key adds or takes.
const STEP: f64 = 15.0;
const SHORTEST: f64 = 3.0;
/// Seconds the window takes to appear, to shrink into the note, and the note to go.
const ENTER: f32 = 0.22;
const SHRINK: f32 = 0.32;
/// With pictures it takes longer: the film is cut, what is kept of it runs faster and faster into its
/// last picture, and that is knocked away and lands in the note in an arc. When the film starts to
/// run, and when it hits; the window takes `SETTLES` to shrink, a little after the hit.
const CUT: f32 = 0.18;
const RUN: f32 = 0.12;
const HIT: f32 = 0.38;
const SETTLES: f32 = 0.6;
const AFTER: f32 = 0.05;
/// The picture flies on one spring from the hit until it lies still, so the bounce goes on in the
/// curve of the arc. How stiff it is and how damped: with less of the second it bounces further.
const SPRING: (f32, f32) = (7.5, 0.66);
/// How fast it is knocked away, to the right and up, in points a second, and how fast it is turned, as
/// a part of the whole way it turns. The knock goes on for a moment, in points a second faster each
/// second, less and less by `FADE`: so it leaves far to the right, almost level, before it rises.
const KNOCK: (f32, f32) = (2400.0, -300.0);
const PUSH: (f32, f32) = (32000.0, -36000.0);
const FADE: f32 = 12.0;
const SPIN: f32 = -1.5;
/// Until it lies still, and until it has landed well enough to be read beside.
const FLIGHT: f32 = 1.6;
const LANDED: f32 = 0.95;
/// If the clip is not saved, the picture misses its place: from then on, or once that is known, it
/// falls faster and faster until it is off the screen. Points a second faster each second, to the
/// left and down, and the same for how it turns, in radians.
const MISS: f32 = 0.38;
const FALL: (f32, f32) = (-500.0, 3000.0);
const TUMBLE: f32 = -8.0;
/// One that lies still already is knocked out of its place first.
const HOP: (f32, f32) = (-260.0, -420.0);
/// The most seconds it falls, and the side of the window that falls with it.
const FALLS: f32 = 1.5;
const FALLING: f32 = 112.0;
/// How many times larger than in the strip that picture is in the note. It grows as one thing with its
/// edges and holes: they would seem to come loose if they did not grow alike. There it is a little
/// askew and larger than the note is high, and its middle is this far from the left.
const GROWN: f32 = 1.3;
const ASKEW: f32 = -0.12;
const SCRAP_AT: f32 = 34.0;
/// How much wider a note is with it, and where its text begins.
const SCRAP_ROOM: f32 = 46.0;
const SCRAP_TEXT: f32 = 86.0;
const LEAVE: f32 = 0.2;

pub fn window(id: u64) -> Window {
    Window::named(("clip", id))
}

/// The window of the picture that falls off the screen, which the save window ends long before.
pub fn falling_window(id: u64) -> Window {
    Window::named(("falling", id))
}

pub fn falling_options() -> Options {
    options(t::window_saved(), (FALLING, FALLING), false).click_through(true)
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
    /// How saving went, how well, and when that was known.
    result: Option<(String, Level, Instant)>,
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
    /// The film they are shown on.
    stock: Stock,
    /// The middle of the grip in the strip, whether it is held, and by which point from the cut.
    handle: f32,
    dragging: bool,
    grip: Option<f32>,
    /// The picture shown large, and which it is.
    large: Option<(usize, Bitmap)>,
    leaving: Option<Leaving>,
    /// Where the film is in the window, and where it is cut.
    lies: Option<(f32, f32)>,
    cut: f32,
    /// The last picture of the clip, once it is saved, and how it was drawn last.
    scrap: Option<Scrap>,
    turned: Option<([f32; 4], Bitmap)>,
    /// Where that picture is knocked away and where its place is, in the window, and where this is.
    way: Option<((f32, f32), (f32, f32))>,
    corner: Option<(f32, f32)>,
    /// How often it was drawn in a window of its own, once that is asked for.
    falling: Option<u32>,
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

/// How far a spring without bounce (critically damped) has come after `t` seconds from rest: 99% of
/// the way after `secs`, and never past its goal. By time and not by frames, so late ones do no harm.
pub fn spring(t: f32, secs: f32) -> f32 {
    let x = SETTLE * (t / secs).max(0.0);
    if x >= REST { 1.0 } else { 1.0 - (1.0 + x) * (-x).exp() }
}

/// How far from its goal the picture is `t` seconds after it was hit `far` from it at this speed, and
/// its speed then.
fn flung(t: f32, far: f32, speed: f32) -> (f32, f32) {
    if t >= FLIGHT {
        return (0.0, 0.0);
    }
    let (stiff, damped) = SPRING;
    let (rate, loss) = (stiff * (1.0 - damped * damped).sqrt(), stiff * damped);
    let (sin, cos) = (rate * t).sin_cos();
    let (left, side) = ((-loss * t).exp(), (speed + loss * far) / rate);
    let at = left * (far * cos + side * sin);
    (at, left * rate * (side * cos - far * sin) - loss * at)
}

/// The same if besides something pushes it, less and less.
fn pushed(t: f32, far: f32, speed: f32, push: f32) -> (f32, f32) {
    if t >= FLIGHT {
        return (0.0, 0.0);
    }
    let (stiff, damped) = SPRING;
    // What the push alone holds it at, and the spring brings it there from where it is.
    let held = push / (FADE * FADE - 2.0 * damped * stiff * FADE + stiff * stiff);
    let (at, fast) = flung(t, far - held, speed + FADE * held);
    let left = held * (-FADE * t).exp();
    (at + left, fast - FADE * left)
}

/// Where the picture is so many seconds after it was hit: it goes on in the way of the film, and
/// the spring brings it back over the note and down into it.
fn flight(secs: f32, from: (f32, f32), to: (f32, f32)) -> (f32, f32) {
    (to.0 + pushed(secs, from.0 - to.0, KNOCK.0, PUSH.0).0, to.1 + pushed(secs, from.1 - to.1, KNOCK.1, PUSH.1).0)
}

/// How far it is turned then.
fn turned(secs: f32) -> f32 {
    (ASKEW - TAU) * (1.0 - flung(secs, 1.0, SPIN).0)
}

/// How many times larger than in the strip it is then.
fn grown(secs: f32) -> f32 {
    1.0 + (GROWN - 1.0) * spring(secs, SETTLES)
}

/// The picture at the end of the strip as large as it is there, but for the line beside it.
fn last_picture() -> (f32, f32) {
    (STRIP.0 / film::cells(STRIP.0, STRIP.1) as f32 - 4.0, STRIP.1)
}

/// Where the picture is and how it is turned if it falls since `falls`: it goes on as fast as it was.
fn fall(secs: f32, falls: f32, from: (f32, f32), to: (f32, f32)) -> ((f32, f32), f32) {
    let (start, t) = (flight(secs.min(falls), from, to), (secs - falls).max(0.0));
    let hop = ((falls - MISS) / (LANDED - MISS)).clamp(0.0, 1.0);
    let on = |at: f32, far: f32, (knock, push): (f32, f32), hopped: f32, pull: f32| at + (pushed(falls, far, knock, push).1 + hopped * hop) * t + pull * t * t / 2.0;
    let x = on(start.0, from.0 - to.0, (KNOCK.0, PUSH.0), HOP.0, FALL.0);
    let y = on(start.1, from.1 - to.1, (KNOCK.1, PUSH.1), HOP.1, FALL.1);
    let spin = (TAU - ASKEW) * flung(falls, 1.0, SPIN).1;
    ((x, y), turned(secs.min(falls)) + spin * t + TUMBLE * t * t / 2.0)
}

/// Where what is kept begins in the strip while it is wound up to its last picture, which begins at
/// `end`. A clip shorter than that picture is only a part of it, which opens to the whole instead, and
/// sooner, as it has nothing to run.
fn wound(cut: f32, end: f32, wind: f32) -> f32 {
    cut + (end - cut) * if cut > end { wind.sqrt() } else { wind }
}

/// The time of a spring, in units of its stiffness, until 1% is left, and until nothing can be seen
/// of what is.
const SETTLE: f32 = 6.64;
const REST: f32 = 10.0;

impl Popup {
    pub fn new(id: u64, suggested: String, buffer_secs: f64, monitor: [i32; 4], film: bool, stock: Stock) -> Popup {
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
            stock,
            handle: 0.0,
            dragging: false,
            grip: None,
            large: None,
            leaving: None,
            lies: None,
            cut: 0.0,
            scrap: None,
            turned: None,
            way: None,
            corner: None,
            falling: None,
            glows: Glows::default(),
            selection: Selection::default(),
            clock: Rolling::default(),
        }
    }

    /// Of the window.
    pub fn size(&self) -> (f32, f32) {
        if self.film { (SIZE.0 + 2.0 * BESIDE, OVER + SIZE.1 + UNDER) } else { (SIZE.0, SIZE.1 - PLAIN) }
    }

    /// Where the middle of the card is.
    fn middle(&self) -> f32 {
        if self.film { OVER + SIZE.1 / 2.0 } else { (SIZE.1 - PLAIN) / 2.0 }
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
        self.strip = film::strip(&frames, secs, STRIP.0, STRIP.1, self.stock);
        self.frames = frames;
    }

    /// Turns the window into a note: the clip is being saved.
    pub fn leave(&mut self) {
        self.grabs = 0;
        if self.film && self.strip.is_some() && self.lies.is_some() {
            // The one at the end of the strip.
            let ago = self.marked.as_ref().map_or(0.0, |m| m.0) * 0.5 / film::cells(STRIP.0, STRIP.1) as f64;
            self.scrap = film::nearest(&self.frames, ago).and_then(|i| Scrap::new(&self.frames, i, self.stock));
        }
        self.leaving = Some(Leaving { since: Instant::now(), result: None });
    }

    /// How saving went.
    pub fn finish(&mut self, text: String, level: Level) {
        if let Some(l) = &mut self.leaving {
            l.result = Some((text, level, Instant::now()));
        }
    }

    /// Since when the last picture falls, in seconds after it was hit, if the clip is not saved.
    fn falls(&self) -> Option<f32> {
        let l = self.leaving.as_ref().filter(|_| self.scrap.is_some())?;
        let (.., at) = l.result.as_ref().filter(|r| r.1 == Level::Bad)?;
        Some(((*at - l.since).as_secs_f32() - HIT).max(MISS))
    }

    /// Whether to open the window for it, told once.
    pub fn lets_go(&mut self, ui: &Ui<'_>) -> bool {
        let opens = self.falling.is_none() && self.falls().is_some() && ui.theme().motion > 0.0;
        if opens {
            self.falling = Some(0);
        }
        opens
    }

    /// The window of the falling picture, which moves along with it, as only so it gets to the edge of
    /// the screen without a window over all of that. Returns whether it is gone.
    pub fn fall(&mut self, ui: &mut Ui<'_>) -> bool {
        let (Some(falls), Some((from, to)), Some(corner), Some(l), Some(scrap)) = (self.falls(), self.way, self.corner, &self.leaving, &self.scrap) else { return true };
        let secs = l.since.elapsed().as_secs_f32() - HIT;
        let ((x, y), angle) = fall(secs, falls, from, to);
        let (x, y) = (corner.0 + x - FALLING / 2.0, corner.1 + y - FALLING / 2.0);
        let screen = monitor(ui, self.monitor).map(|m| m.bounds);
        if secs > falls + FALLS || secs > falls && screen.is_some_and(|b| y > b.y + b.h || x + FALLING < b.x) {
            return true;
        }
        ui.set_window_position(x, y);
        ui.request_repaint();
        let drawn = self.falling.unwrap_or(0);
        // The first time it is not yet in its place.
        if secs >= falls && drawn > 0 {
            let scale = ui.scale_factor();
            let side = (FALLING * scale).round() as usize;
            let middle = side as f32 / 2.0;
            if let Some(picture) = scrap.turned(last_picture(), BAND, angle, side, (middle, middle), scale * grown(secs)) {
                ui.image(&picture).size(FALLING, FALLING).alt(t::clip_frame());
            }
        }
        if secs >= falls || drawn == 0 {
            self.falling = Some(drawn + 1);
        }
        false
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
            // By the card: the room above and under it does not count.
            place(ui, self.monitor, (self.size().0, SIZE.1), 0.3, if self.film { OVER } else { 0.0 });
        }
        let now = Instant::now();
        let still = ui.theme().motion == 0.0;
        let part = |since: Instant, secs: f32| if still { 1.0 } else { spring((now - since).as_secs_f32(), secs) };
        let enter = part(*self.shown.get_or_insert(now), ENTER);
        let (mut shrink, mut fade) = (0.0, 0.0);
        // How far the film is cut and wound up, before the window shrinks.
        let (mut cut, mut wind) = (0.0, 0.0);
        // Seconds since the last picture was hit.
        let mut flies = 0.0;
        let (whole, landed) = if self.scrap.is_some() { (HIT + FLIGHT, HIT + LANDED) } else { (SHRINK * REST / SETTLE, SHRINK) };
        let mut moving = false;
        let falls = self.falls();
        self.corner = ui.window_position().or(self.corner);
        if let Some(l) = &self.leaving {
            // The game under it gets the mouse back at once.
            ui.set_click_through(true);
            if still {
                (cut, wind, shrink, flies) = (1.0, 1.0, 1.0, FLIGHT);
            } else {
                let t = (now - l.since).as_secs_f32();
                if self.scrap.is_some() {
                    cut = spring(t, CUT);
                    wind = ((t - RUN) / (HIT - RUN)).clamp(0.0, 1.0).powi(3);
                    flies = (t - HIT).max(0.0);
                    shrink = spring(flies - AFTER, SETTLES - AFTER);
                } else {
                    shrink = spring(t, SHRINK);
                }
                moving = t < whole || falls.is_some_and(|f| flies < f + FALLS);
            }
            if let Some((_, level, at)) = &l.result {
                // Not before it has become a note.
                let hold = Duration::from_millis(if *level == Level::Good { 1500 } else { 5000 });
                let until = (*at).max(l.since + Duration::from_secs_f32(landed)) + hold;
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
        if enter < 1.0 || moving || fade > 0.0 {
            ui.request_repaint();
        }

        let mut outcome = None;
        let room = if self.scrap.is_some() && falls.is_none() { SCRAP_ROOM } else { 0.0 };
        let note = match &self.leaving {
            Some(Leaving { result: Some((text, ..)), .. }) => note_size(text, room),
            _ => note_size("", room),
        };
        let note = (ui.spring("note", note.0), ui.spring("note tall", note.1));
        let text_left = ui.spring("note text", if room > 0.0 { SCRAP_TEXT } else { 14.0 });
        let tall = if self.film { CARD.1 } else { CARD.1 - PLAIN };
        let size = (CARD.0 + (note.0 - CARD.0) * shrink, tall + (note.1 - tall) * shrink);
        let lift = 8.0 * (1.0 - enter) - 6.0 * fade;
        // Around the middle of the card, not of the window, which has room under it.
        let top = self.middle() - size.1 / 2.0;
        ui.stack().fill().children(|ui| {
        ui.column().fill().items_center().pt(top).translate(0, lift).children(|ui| {
            // Never quite unseen, for a frame drawn late would then show nothing.
            let light = Style::stack().opacity(enter.max(0.05) * (1.0 - fade));
            let card = ui.stack().style(light).size(size.0, size.1).bg(BLACK).border(1, look::LINE).rounded(16).shadow_lg().drag_window();
            // Inside it, as what clips its content would clip its shadow too.
            card.children(|ui| ui.stack().fill().rounded(16).overflow_hidden().children(|ui| {
                let form = if self.scrap.is_some() { 1.0 - (cut + wind) / 2.0 } else { 1.0 - shrink / 0.75 };
                if form > 0.0 {
                    let light = Style::column().opacity(form);
                    ui.column().style(light).size(CARD.0, tall).pl(20).pr(14).pt(10).pb(14).gap(4).children(|ui| outcome = self.form(ui, first));
                }
            }));
        });
        // Beside the card and not in it, so that it stands still while that takes its last points.
        ui.column().fill().absolute().left(0).top(0).items_center().pt(self.middle() - note.1 / 2.0).translate(0, lift).children(|ui| {
            ui.stack().size(note.0, note.1).children(|ui| {
                if let Some(l) = &self.leaving {
                    let light = Style::row().opacity(((shrink - 0.92) / 0.08).max(0.0) * (1.0 - fade));
                    ui.row().style(light).fill().pl(text_left).pr(14).gap(8).items_center().children(|ui| {
                        let (text, level) = l.result.as_ref().map_or((t::saving(), Level::Waiting), |r| (r.0.as_str(), r.1));
                        // The picture tells that all is well.
                        if self.scrap.is_none() || !matches!(level, Level::Good | Level::Waiting) {
                            look::mark(ui, level);
                        }
                        note_text(ui, text);
                    });
                }
            });
        });
        self.closer(ui);
        // Without motion there is nothing to see of one that falls.
        if self.scrap.is_some() && !(still && falls.is_some()) {
            let light = Style::stack().fill().absolute().left(0).top(0).opacity(1.0 - fade);
            // The one that falls had its place in the note as it was before.
            let wide = if falls.is_some() { note_size("", SCRAP_ROOM).0 } else { note.0 };
            let to = ((self.size().0 - wide) / 2.0 + SCRAP_AT, self.middle() + if falls.is_some() { 0.0 } else { lift });
            ui.stack().style(light).children(|ui| self.cutting(ui, (cut, wind, flies), to));
        }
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
        if self.scrap.is_some() {
            // It is on its way into the note.
            ui.stack().size(STRIP.0, STRIP.1 + 2.0 * BAND).children(|_| {});
            return None;
        }
        let cut = if have > 0.0 { (1.0 - kept / have).clamp(0.0, 1.0) as f32 * STRIP.0 } else { 0.0 };
        self.cut = cut;
        // Outside of what is kept, while there is room.
        let handle = (cut - HANDLE).max(0.0);
        self.handle = handle + HANDLE / 2.0;
        let film = ui.spring("film", if self.strip.is_some() { 1.0 } else { 0.0 });
        let area = ui.stack().size(STRIP.0, STRIP.1 + 2.0 * BAND).children(|ui| {
            ui.column().fill().py(BAND).children(|ui| {
                // Empty until the pictures come.
                ui.stack().size(STRIP.0, STRIP.1).bg(RAISED).children(|ui| {
                    if let Some(strip) = &self.strip {
                        ui.column().style(Style::column().opacity(film)).fill().children(|ui| {
                            ui.image(strip).size(STRIP.0, STRIP.1);
                        });
                    }
                });
            });
            ui.canvas(Sizing::FILL, Sizing::FILL).track_pointer().aria_label(t::clip_start()).paint(|p| {
                let (w, h) = p.size();
                // It has no size yet on the first frame.
                if w < STRIP.0 {
                    return;
                }
                let lit = p.response().hovered() || p.response().pressed();
                look::film(p, Rect::new(0.0, 0.0, w, h), BAND, (handle + HANDLE, w), [Some(true), None], lit, BLACK);
            })
        });
        self.lies = Some((area.rect().x, area.rect().y));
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

    /// The film after Enter: what is not kept falls off, the rest runs into its last picture, and that
    /// `flies` for so many seconds to `to`, its place in the note.
    fn cutting(&mut self, ui: &mut Ui<'_>, (cut, wind, flies): (f32, f32, f32), to: (f32, f32)) {
        let (Some((x0, y0)), Some(strip), Some(scrap)) = (self.lies, &self.strip, &self.scrap) else { return };
        let tall = STRIP.1 + 2.0 * BAND;
        let last = STRIP.0 / film::cells(STRIP.0, STRIP.1) as f32;
        let y = y0 - 4.0 * cut;
        // A piece of the strip from `from` on, moved by `by`.
        let piece = |ui: &mut Ui<'_>, name: &str, (x, y): (f32, f32), w: f32, from: f32, lit: bool, light: f32| {
            if w < 1.0 || light <= 0.0 {
                return;
            }
            let place = Style::stack().absolute().left(x).top(y).opacity(light);
            ui.key(name, |ui| {
                ui.stack().style(place).size(w, tall).overflow_hidden().children(|ui| {
                    ui.stack().absolute().left(-from).top(BAND).size(STRIP.0, STRIP.1).children(|ui| _ = ui.image(strip).size(STRIP.0, STRIP.1));
                    ui.canvas(Sizing::FILL, Sizing::FILL).pointer_events_none().paint(|p| look::edges(p, BAND, lit, BLACK));
                });
            });
        };
        piece(ui, "rest", (x0 - 10.0 * cut, y0 + 10.0 * cut + 10.0 * wind), self.cut, 0.0, false, 1.0 - 0.5 * cut - 0.5 * wind);
        let end = STRIP.0 - last;
        let left = wound(self.cut, end, wind);
        piece(ui, "kept", (x0 + left, y), end - left, self.cut, true, 1.0);
        let from = (x0 + STRIP.0 - last / 2.0, y + tall / 2.0);
        self.way = Some((from, to));
        let ((x, y), angle) = match self.falls() {
            // Its own window has it.
            Some(falls) if flies > falls + FALLS || flies >= falls && self.falling.is_some_and(|n| n > 2) => return,
            Some(falls) => fall(flies, falls, from, to),
            None => (flight(flies, from, to), turned(flies)),
        };
        // Widgets go to whole pixels, which jerks when they are slow. So the picture is drawn anew
        // with the part of a pixel in it.
        let scale = ui.scale_factor();
        let side = Scrap::side(last_picture(), BAND, scale * GROWN);
        let corner = |at: f32| (at * scale - side as f32 / 2.0).floor();
        let inside = (x * scale - corner(x), y * scale - corner(y));
        let fine = scale * grown(flies);
        let drawn = [angle, inside.0, inside.1, fine];
        if self.turned.as_ref().is_none_or(|t| t.0 != drawn) {
            self.turned = scrap.turned(last_picture(), BAND, angle, side, inside, fine).map(|b| (drawn, b));
        }
        let Some((_, picture)) = &self.turned else { return };
        let wide = side as f32 / scale;
        let (x, y) = (corner(x) / scale, corner(y) / scale);
        // Of a short clip only what is open of it, from a whole pixel on.
        let hidden = if left > end { ((x0 + left) * scale).floor() / scale - x } else { 0.0 };
        ui.stack().absolute().left(x + hidden).top(y).size(wide - hidden, wide).overflow_hidden().children(|ui| {
            ui.stack().absolute().left(-hidden).top(0).size(wide, wide).children(|ui| {
                ui.image(picture).size(wide, wide).alt(t::clip_frame());
            });
        });
        if cut < 1.0 && self.cut > 1.0 {
            // The blade.
            ui.canvas(Sizing::FILL, Sizing::FILL).pointer_events_none().paint(|p| {
                p.line((x0 + self.cut, y0 - 8.0), (x0 + self.cut, y0 - 8.0 + (tall + 16.0) * (cut * 1.6).min(1.0)), 2.0, WHITE.alpha(1.0 - cut * cut));
            });
        }
    }

    /// What the clip will begin with, large, under the handle while that is held.
    fn closer(&mut self, ui: &mut Ui<'_>) {
        let open = ui.spring("closer", if self.dragging && self.leaving.is_none() { 1.0 } else { 0.0 });
        if open <= 0.0 {
            return;
        }
        let secs = self.secs(&self.parsed());
        if let Some(i) = film::nearest(&self.frames, secs)
            && self.large.as_ref().is_none_or(|l| l.0 != i)
        {
            self.large = film::large(&self.frames, i, self.stock).map(|b| (i, b));
        }
        let Some((_, large)) = &self.large else { return };
        // It grows out of the handle.
        let part = 0.35 + 0.65 * open;
        let (w, h) = (LARGE.0 * part, LARGE.1 * part);
        let left = BESIDE + (MARGIN + 20.0 + self.handle - w / 2.0).clamp(MARGIN, SIZE.0 - MARGIN - w);
        let place = Style::stack().absolute().left(left).top(OVER + SIZE.1 - MARGIN + 8.0).opacity(open);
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

/// Of a note with this text: one line if it fits, or else two, and wider if they need it. There is
/// `room` for a picture besides.
fn note_size(text: &str, room: f32) -> (f32, f32) {
    // The mark and the room at the sides, and a letter of the font at its widest on average.
    const REST: f32 = 56.0;
    const LETTER: f32 = 8.2;
    let long = text.chars().count() as f32 * LETTER;
    if long + REST <= NOTE.0 {
        return (NOTE.0 + room, NOTE.1);
    }
    // The first line ends before a word that does not fit, so half is not enough.
    let longest = text.split_whitespace().map(|w| w.chars().count()).max().unwrap_or(0) as f32 * LETTER;
    (((long / 2.0 + longest / 2.0 + REST).max(NOTE.0) + room).min(CARD.0), NOTE_TWO)
}

fn note_text(ui: &mut Ui<'_>, text: &str) {
    ui.text(text).text_size(14).line_height(18).font_semibold().tabular_nums(true).w_fill().line_clamp(2);
}

/// A note in a window of its own, for what no save window is there to say.
pub fn toast(ui: &mut Ui<'_>, text: &str, level: Level) {
    let size = note_size(text, 0.0);
    ui.column().fill().pt(MARGIN).items_center().children(|ui| {
        ui.row().size(size.0, size.1).px(14).gap(8).items_center().bg(BLACK).border(1, look::LINE).rounded(16).shadow_lg().children(|ui| {
            look::mark(ui, level);
            note_text(ui, text);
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

/// Puts a window that is opening in the middle of a screen, `down` of the way from its top, not
/// counting what it has `over` the part of this size.
pub fn place(ui: &mut Ui<'_>, screen: [i32; 4], size: (f32, f32), down: f32, over: f32) {
    if let Some(b) = monitor(ui, screen).map(|m| m.bounds) {
        ui.set_window_position(b.x + (b.w - size.0) / 2.0, b.y + (b.h - size.1) * down - over);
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
        let mut popup = Popup::new(1, "Lethal Company".into(), 300.0, [0, 0, 1920, 1080], true, Stock::Grey);
        popup.marked = Some((300.0, vec![seg("Desktop", 300.0, 100.0), seg("Lethal Company", 100.0, 0.0)]));
        popup.tags = vec!["ace".into(), "смешное".into(), "смех".into()];
        cpui_test::Harness::with(cpui_test::Setup::new().size(SIZE.0 + 2.0 * BESIDE, OVER + SIZE.1 + UNDER), Host(popup, None))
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
        assert_eq!(note_size("Сохранено · 3:01 · 84.2 МБ", 0.0), NOTE);
        assert_eq!(note_size("Клип не сохранён: рекордер не запущен", 0.0), (NOTE.0, NOTE_TWO));
        let long = note_size("Клип сохранён, но не попал в список: Отказано в доступе. (os error 5)", 0.0);
        assert!(long.0 > NOTE.0 && long.0 < CARD.0 && long.1 == NOTE_TWO);
        assert_eq!(note_size(&"слово ".repeat(100), 0.0).0, CARD.0);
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
        let (left, y) = (BESIDE + MARGIN + 20.0, OVER + SIZE.1 - MARGIN - 28.0);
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
        let (left, y) = (BESIDE + MARGIN + 20.0, OVER + SIZE.1 - MARGIN - 28.0);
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
        h.app.0.finish("Сохранено".into(), Level::Good);
        std::thread::sleep(Duration::from_millis(400));
        h.key(Key::Enter);
        assert!(h.find(cpui_test::Role::Label, "Сохранено").is_some());
        assert_eq!(h.app.1, None);
        std::thread::sleep(Duration::from_millis(1800));
        h.key(Key::Enter);
        assert_eq!(h.app.1, Some(Outcome::Gone));
    }

    #[test]
    fn a_spring_comes_to_its_goal_without_passing_it() {
        let way: Vec<f32> = (0..200).map(|i| spring(i as f32 / 100.0, 0.5)).collect();
        assert!(way.is_sorted() && way[0] == 0.0 && way[199] == 1.0);
        assert!((way[50] - 0.99).abs() < 0.001 && way[49] < way[50]);
        assert_eq!(spring(-1.0, 0.5), 0.0);
    }

    #[test]
    fn the_last_picture_flies_in_an_arc_inside_of_the_window() {
        let tall = STRIP.1 + 2.0 * BAND;
        let last = STRIP.0 / film::cells(STRIP.0, STRIP.1) as f32;
        let from = (BESIDE + MARGIN + 20.0 + STRIP.0 - last / 2.0, OVER + MARGIN + CARD.1 - 14.0 - tall / 2.0);
        let to = (BESIDE + (SIZE.0 - NOTE.0 - SCRAP_ROOM) / 2.0 + SCRAP_AT, OVER + SIZE.1 / 2.0);
        let way: Vec<(f32, f32)> = (0..200).map(|i| flight(i as f32 / 100.0, from, to)).collect();
        assert_eq!((way[0], way[199]), (from, to));
        // On in the way of the film first, and above its place before it comes down.
        assert!(way[2].0 > from.0 + 10.0 && way.iter().any(|p| p.0 > from.0 + 100.0) && way.iter().any(|p| p.1 < to.1 - 80.0));
        // It lands a little too far and too low, and comes back.
        assert!(way.iter().any(|p| p.0 < to.0 - 4.0) && way.iter().any(|p| p.1 > to.1 + 4.0 && p.0 < to.0 + 20.0));
        for (i, (x, y)) in way.into_iter().enumerate() {
            // Half of it from corner to corner, as it grows.
            let half = last.hypot(tall) * grown(i as f32 / 100.0) / 2.0;
            assert!(x + half < SIZE.0 + 2.0 * BESIDE && y > half && y + half < OVER + SIZE.1, "{i}: {x} {y} {half}");
        }
    }

    #[test]
    fn a_picture_that_misses_falls_faster_and_faster() {
        let (from, to) = ((653.0, 180.0), (221.0, 143.0));
        for falls in [MISS, 0.7, 3.0] {
            let at = |t: f32| fall(t, falls, from, to);
            // Without a jump, and as fast as before unless it lay still.
            let (before, after) = (at(falls - 0.001), at(falls + 0.001));
            assert!((before.0.0 - after.0.0).abs() < 4.0 && (before.0.1 - after.0.1).abs() < 4.0 && (before.1 - after.1).abs() < 0.05);
            let down: Vec<f32> = (0..8).map(|i| at(falls + 0.3 + i as f32 * 0.1).0.1).collect();
            assert!(down.windows(3).all(|w| w[2] - w[1] > w[1] - w[0] && w[1] > w[0]));
            // Below any screen in the time it has.
            assert!(at(falls + FALLS).0.1 > to.1 + 2200.0 && at(falls + 0.5).0.0 < to.0 - 100.0);
        }
    }

    #[test]
    fn a_clip_not_saved_loses_its_picture() {
        let mut h = host();
        h.app.0.set_frames((0..26).map(|i| film::tests::scene(f64::from(i) * 12.0)).collect());
        h.key(Key::End);
        h.key(Key::End);
        h.app.0.leave();
        assert_eq!(h.app.0.falls(), None);
        h.app.0.finish("Клип не сохранён".into(), Level::Bad);
        assert_eq!(h.app.0.falls(), Some(MISS));
        h.key(Key::End);
        let ago = |s: f32| Instant::now() - Duration::from_secs_f32(s);
        h.app.0.leaving.as_mut().unwrap().since = ago(HIT + MISS + FALLS + 0.1);
        h.app.0.leaving.as_mut().unwrap().result.as_mut().unwrap().2 = ago(HIT + MISS + FALLS);
        h.key(Key::End);
        assert!(h.find(cpui_test::Role::Image, "Кадр клипа").is_none());
        assert!(h.find(cpui_test::Role::Label, "Клип не сохранён").is_some() && h.app.1.is_none());
    }

    #[test]
    fn the_film_is_cut_and_its_last_picture_flies_into_the_note() {
        let mut h = host();
        h.app.0.set_frames((0..26).map(|i| film::tests::scene(f64::from(i) * 12.0)).collect());
        h.app.0.picked = Some(150.0);
        h.key(Key::End);
        h.key(Key::End);
        assert_eq!((h.app.0.cut, h.find(cpui_test::Role::Image, "Кадр клипа").is_some()), (320.0, false));
        h.app.0.leave();
        h.app.0.finish("Сохранено".into(), Level::Good);
        h.key(Key::End);
        assert!(h.find(cpui_test::Role::Image, "Кадр клипа").is_some());
        // It stays as long as it takes to read, also after the longer way.
        std::thread::sleep(Duration::from_secs_f32(HIT + FLIGHT));
        h.key(Key::End);
        assert!(h.find(cpui_test::Role::Label, "Сохранено").is_some() && h.app.1.is_none());
        let picture = h.find(cpui_test::Role::Image, "Кадр клипа").unwrap().rect();
        let note = note_size("Сохранено", SCRAP_ROOM);
        let left = BESIDE + (SIZE.0 - note.0) / 2.0;
        assert!((picture.x + picture.w / 2.0 - left - SCRAP_AT).abs() < 1.0);
    }

    #[test]
    fn a_picture_flies_into_the_note_of_a_boring_window_too() {
        look::be_boring(true);
        let mut h = host();
        h.app.0.set_frames((0..26).map(|i| film::tests::scene(f64::from(i) * 12.0)).collect());
        h.key(Key::End);
        h.key(Key::End);
        assert!(h.app.0.strip.is_some() && h.app.0.lies.is_some());
        h.app.0.leave();
        h.app.0.finish("Сохранено".into(), Level::Good);
        h.key(Key::End);
        assert!(h.app.0.scrap.is_some() && h.find(cpui_test::Role::Image, "Кадр клипа").is_some());
    }

    #[test]
    fn a_clip_shorter_than_a_picture_opens_to_the_whole_of_it() {
        let end = 586.0;
        for cut in [0.0, 300.0, 620.0] {
            let way: Vec<f32> = (0..=10).map(|i| wound(cut, end, (i as f32 / 10.0).powi(3))).collect();
            assert_eq!((way[0], way[10]), (cut, end));
            // From the cut to the picture, on whichever side of its beginning that is.
            assert!(if cut < end { way.is_sorted() } else { way.iter().rev().is_sorted() }, "{way:?}");
        }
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
