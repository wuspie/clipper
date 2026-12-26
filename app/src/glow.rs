//! What is drawn behind the text of an input: its caret, which glides, its selection, with round
//! corners, and the light
//! behind the words of the save window that were understood. It opens from the left of a
//! word like a drawn stroke, a gleam runs over it once, and it follows the word as it is typed on.
use std::ops::Range;
use std::time::{Duration, Instant};

use cpui::{Key, Shortcut, ColorStop, Font, GradientShape, Painter, Rect, Response, Sizing, Ui};

use crate::look::WHITE;

/// Seconds the gleam takes to cross.
const GLEAM: f32 = 0.75;

/// A part of the text that was understood.
pub struct Found {
    /// The same for the same part from one frame to the next: 0 for the length, then the tags.
    pub key: usize,
    pub range: Range<usize>,
    /// What it means. The gleam runs again when this changes.
    pub value: u64,
    pub alpha: f32,
}

struct Glow {
    key: usize,
    value: u64,
    alpha: f32,
    left: f32,
    width: f32,
    speed: f32,
    /// From 0, unseen, to 1.
    light: f32,
    /// Seconds since the gleam set out.
    age: f32,
}

#[derive(Default)]
pub struct Glows {
    all: Vec<Glow>,
    last: Option<Instant>,
    /// How far the input has scrolled its text to the left.
    pub scroll: f32,
    /// Something still moves, so another frame is due.
    pub moving: bool,
}

impl Glows {
    pub fn paint(&mut self, p: &mut Painter<'_>, font: Font, text: &str, found: &[Found]) {
        let now = Instant::now();
        // The time between frames, but not a rest before this one.
        let dt = self.last.replace(now).map_or(0.0, |t| (now - t).as_secs_f32().min(0.034));
        let still = p.theme().motion == 0.0;
        for f in found {
            let start = p.measure(font, &text[..f.range.start]);
            let (left, width) = (start - self.scroll, p.measure(font, &text[..f.range.end]) - start);
            let i = self.all.iter().position(|g| g.key == f.key).unwrap_or_else(|| {
                self.all.push(Glow { key: f.key, value: f.value, alpha: f.alpha, left, width: 0.0, speed: 0.0, light: 0.0, age: 0.0 });
                self.all.len() - 1
            });
            let g = &mut self.all[i];
            // The word itself jumps when text before it changes, so its left edge does too.
            g.left = left;
            if g.value != f.value {
                (g.value, g.age) = (f.value, 0.0);
            }
            if still {
                (g.width, g.speed, g.light, g.age) = (width, 0.0, 1.0, GLEAM);
                continue;
            }
            // A spring that passes its goal a little, in steps short enough to stay stable.
            for _ in 0..4 {
                g.speed += ((width - g.width) * 300.0 - g.speed * 25.0) * dt / 4.0;
                g.width += g.speed * dt / 4.0;
            }
            if (g.width - width).abs() < 0.2 && g.speed.abs() < 2.0 {
                (g.width, g.speed) = (width, 0.0);
            }
            g.light = (g.light + dt / 0.12).min(1.0);
            g.age = (g.age + dt).min(GLEAM);
        }
        self.all.retain_mut(|g| {
            if found.iter().any(|f| f.key == g.key) {
                return true;
            }
            g.light -= if still { 1.0 } else { dt / 0.16 };
            g.light > 0.0
        });
        let (w, h) = p.size();
        for g in &self.all {
            // Only as far as the input shows its text.
            let (from, to) = ((g.left - 3.0).max(0.0), (g.left + g.width.max(0.0) + 3.0).min(w));
            if to - from < 1.0 {
                continue;
            }
            let area = Rect::new(from, 0.0, to - from, h);
            p.rounded(area, 7.0, WHITE.alpha(g.alpha * g.light));
            if g.age < GLEAM {
                let t = g.age / GLEAM;
                // Starts and ends just outside the word, and slows on the way.
                let at = -0.3 + 1.6 * (1.0 - (1.0 - t).powi(2));
                let bright = |x: f32| (1.0 - (x - at).abs() / 0.3).max(0.0) * 0.5 * g.light;
                let stops = [0.0, at - 0.3, at, at + 0.3, 1.0].map(|x: f32| x.clamp(0.0, 1.0));
                p.fill_gradient(area, 7.0, GradientShape::Linear(90.0), &stops.map(|x| ColorStop::new(WHITE.alpha(bright(x)), x)));
            }
        }
        self.moving = self.all.iter().any(|g| {
            let there = found.iter().any(|f| f.key == g.key);
            !there || g.age < GLEAM || g.speed != 0.0 || g.light < 1.0
        });
    }
}

/// The selection and the caret of an input. CPUI itself draws the one with square corners, and the
/// other jumping. Here their edges glide to where they are going, and the selection fades.
#[derive(Default)]
pub struct Selection {
    /// What is selected, and in how long a text: after an edit it is out of date for a frame.
    range: Range<usize>,
    len: usize,
    scroll: f32,
    left: f32,
    right: f32,
    light: f32,
    /// Where the caret is in the text, if the input has the keyboard.
    pub caret: Option<usize>,
    caret_x: f32,
    /// When the caret last moved: it blinks only at rest.
    rested: Option<Instant>,
    last: Option<Instant>,
    moving: bool,
}

impl Selection {
    /// Takes over what `input`, just built, has selected.
    fn follow(&mut self, ui: &mut Ui<'_>, input: &Response, len: usize) {
        let selection = ui.text_selection(input).filter(|_| input.focused());
        let caret = selection.as_ref().map(|s| s.caret);
        let range = selection.map_or(0..0, |s| s.caret.min(s.anchor)..s.caret.max(s.anchor));
        let scroll = ui.scroll_offset(input);
        if self.moving || (&range, len, scroll, caret) != (&self.range, self.len, self.scroll, self.caret) {
            ui.request_repaint();
        } else if caret.is_some() {
            // For the blinking.
            ui.request_repaint_after(Duration::from_millis(40));
        }
        if caret != self.caret {
            self.rested = Some(Instant::now());
        }
        (self.range, self.len, self.scroll, self.caret) = (range, len, scroll, caret);
    }

    /// Whether something is selected.
    pub fn any(&self) -> bool {
        !self.range.is_empty()
    }

    fn paint_caret(&mut self, p: &mut Painter<'_>, font: Font, text: &str, dt: f32) {
        let Some(caret) = self.caret else {
            // It appears in place the next time.
            self.caret_x = -1.0;
            return;
        };
        let to = text.get(..caret.min(text.len())).map_or(0.0, |t| p.measure(font, t));
        if self.caret_x < 0.0 || p.theme().motion == 0.0 {
            self.caret_x = to;
        }
        self.caret_x += (to - self.caret_x) * (1.0 - (-dt * 42.0).exp());
        if (to - self.caret_x).abs() < 0.3 {
            self.caret_x = to;
        }
        self.moving |= self.caret_x != to;
        let rest = self.rested.map_or(0.0, |t| t.elapsed().as_secs_f32()) - 0.6;
        let light = if rest < 0.0 || p.theme().motion == 0.0 { 1.0 } else { 0.55 + 0.45 * (rest * 5.2).cos() };
        let (w, h) = p.size();
        let x = (self.caret_x - self.scroll).min(w - 2.0).max(0.0);
        p.rounded(Rect::new(x, h * 0.08, 2.0, h * 0.84), 1.0, WHITE.alpha(light));
    }

    pub fn paint(&mut self, p: &mut Painter<'_>, font: Font, text: &str) {
        let now = Instant::now();
        let dt = self.last.replace(now).map_or(0.0, |t| (now - t).as_secs_f32().min(0.034));
        let still = p.theme().motion == 0.0;
        let there = !self.range.is_empty() && self.len == text.len();
        let to = if there { 1.0 } else { 0.0 };
        if there {
            let at = |i: usize| text.get(..i).map_or(0.0, |t| p.measure(font, t));
            let (left, right) = (at(self.range.start), at(self.range.end));
            // It opens where it is; from then on it follows.
            let part = if self.light == 0.0 || still { 1.0 } else { 1.0 - (-dt * 38.0).exp() };
            self.left += (left - self.left) * part;
            self.right += (right - self.right) * part;
            if (left - self.left).abs() + (right - self.right).abs() < 0.4 {
                (self.left, self.right) = (left, right);
            }
            self.moving = (self.left, self.right) != (left, right);
        } else {
            self.moving = false;
        }
        let step = if still { 1.0 } else { dt / 0.09 };
        self.light = if there { (self.light + step).min(1.0) } else { (self.light - step).max(0.0) };
        // The first frame of an opening one has no time behind it yet.
        self.light = if there { self.light.max(0.05) } else { self.light };
        self.moving |= self.light != to;
        let (w, h) = p.size();
        let (from, end) = ((self.left - self.scroll - 2.0).max(0.0), (self.right - self.scroll + 2.0).min(w));
        if self.light > 0.0 && end - from >= 1.0 {
            p.rounded(Rect::new(from, 0.0, end - from, h), (h / 5.0).min(7.0), WHITE.alpha(0.26 * self.light));
        }
        self.paint_caret(p, font, text, dt);
    }
}

/// Where the word that ends at `to` begins: a tag with its `#`, and a time such as `3:00` whole.
fn word_start(text: &str, to: usize) -> usize {
    let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | ':');
    let rest = text[..to].trim_end();
    let word = rest.trim_end_matches(part);
    let start = if word.len() < rest.len() { word.strip_suffix('#').unwrap_or(word) } else { rest.trim_end_matches(|c: char| !part(c) && !c.is_whitespace()) };
    start.len()
}

/// Builds an input over its selection. `under` paints what lies below both; `input` builds the
/// input, without a frame, in the font size of the theme.
pub fn over<'a>(
    ui: &mut Ui<'a>,
    selection: &mut Selection,
    text: &mut String,
    under: impl FnOnce(&mut Painter<'_>, Font, &str),
    input: impl FnOnce(&mut Ui<'a>, &mut String) -> Response,
) -> Response {
    let mut theme = ui.theme();
    let font = Font::ui(theme.font_size);
    // Its own are not to be seen.
    (theme.selection, theme.accent) = (WHITE.alpha(0.0), WHITE.alpha(0.0));
    // Taken from the input, which knows nothing of it but would delete a letter.
    let word = selection.caret.is_some() && ui.input().shortcuts.contains(&Shortcut::command(Key::Backspace)) && ui.take_key(Key::Backspace);
    let response = ui.with_theme(theme, |ui| {
        ui.stack().w_fill().children(|ui| {
            ui.canvas(Sizing::FILL, Sizing::FILL).paint(|p| {
                under(p, font, text);
                selection.paint(p, font, text);
            });
            input(ui, text)
        })
    });
    if let Some(s) = ui.text_selection(&response).filter(|_| word) {
        let (from, to) = (s.caret.min(s.anchor), s.caret.max(s.anchor));
        let from = if from == to { word_start(text, to) } else { from };
        ui.replace_text(&response, from..to, "");
    }
    selection.follow(ui, &response, text.len());
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_go_whole() {
        for (text, left) in [("Клатч 1в4", "Клатч "), ("Клатч  ", ""), ("a #ace", "a "), ("последние 3:00 ", "последние "), ("ого!!!", "ого"), ("a #", "a "), ("", "")] {
            assert_eq!(&text[..word_start(text, text.len())], left, "{text}");
        }
    }
}
