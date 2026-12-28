//! The look shared by every window: black, white and what lies between. Nothing is told by hue,
//! so meaning is in brightness and shape.
use cpui::{Bitmap, Color, FillRule, FontSet, FontSpec, IconName, Painter, Path, Rect, Response, Sizing, Style, Theme, Ui};

use crate::doctor::Level;
use crate::recorder::Segment;
use crate::text as t;

pub const BLACK: Color = Color::hex(0x0b0b0b);
pub const SURFACE: Color = Color::hex(0x141414);
pub const RAISED: Color = Color::hex(0x1e1e1e);
pub const PICKED: Color = Color::hex(0x303030);
pub const LINE: Color = Color::hex(0x2a2a2a);
pub const STRONG: Color = Color::hex(0x4a4a4a);
pub const DIM: Color = Color::hex(0x8a8a8a);
pub const SOFT: Color = Color::hex(0xb8b8b8);
pub const WHITE: Color = Color::hex(0xf5f5f5);

/// Inter, carried in the program so that it looks the same where it is not installed.
pub fn fonts() -> FontSet {
    let mut fonts = FontSet::default();
    fonts.ui = vec![FontSpec::Bytes(include_bytes!("../assets/Inter.ttf"))];
    fonts
}

pub fn theme() -> Theme {
    let mut t = Theme::dark().with_accent(WHITE).with_radius(9.0);
    t.background = BLACK;
    t.foreground = WHITE;
    t.surface = SURFACE;
    t.muted = RAISED;
    t.muted_foreground = DIM;
    t.border = LINE;
    t.border_strong = STRONG;
    t.accent_foreground = BLACK;
    t.secondary = RAISED;
    t.secondary_foreground = WHITE;
    (t.danger, t.danger_foreground) = (WHITE, BLACK);
    (t.success, t.success_foreground) = (SOFT, BLACK);
    (t.warning, t.warning_foreground) = (WHITE, BLACK);
    t.ring = WHITE.alpha(0.22);
    t.selection = WHITE.alpha(0.24);
    t.tooltip = WHITE;
    t.tooltip_foreground = BLACK;
    t
}

pub fn icon() -> Bitmap {
    Bitmap::from_rgba(64, 64, crate::icon::draw(64)).expect("64 by 64 pixels")
}

/// Between the lines of small text that may take several. Left alone they are as far apart as from
/// what stands above, and the text falls to pieces.
pub const SMALL_LINE: f32 = 16.0;

/// From 0 to 1 on a spring without bounce, as all that moves does, from the first time that `key` is
/// drawn. With `there` it is at its goal from the start.
pub fn arrive(ui: &mut Ui<'_>, key: impl std::hash::Hash + Copy, there: bool) -> f32 {
    let first = ui.local_mut(("arrives", key), || true, |first| std::mem::replace(first, false));
    if first && !there {
        ui.snap_spring(("arrives", key), 0.0);
    }
    ui.spring(("arrives", key), 1.0)
}

/// Lets what is in a stack so far be seen only in part, from 0 to 1, by what lies `under` it. Opacity
/// would do that to each box by itself, and those under others would shine through: a card has one in
/// the colour of its border, and would be lighter on its way than when it is there.
pub fn veil(ui: &mut Ui<'_>, light: f32, under: Color) {
    if light < 1.0 {
        let place = Style::stack().absolute().left(0).top(0).fill();
        ui.stack().style(place).children(|ui| {
            ui.canvas(Sizing::FILL, Sizing::FILL).pointer_events_none().paint(|p| {
                let (w, h) = p.size();
                p.rect(Rect::new(0.0, 0.0, w, h), under.alpha(1.0 - light));
            });
        });
    }
}

/// Something that comes and goes between others in a column with a `gap`: it makes room for itself
/// as it unfolds, and is drawn with what it showed last while it folds. It lies on the colour `under`.
pub fn unfold<T: Clone + 'static>(ui: &mut Ui<'_>, key: &str, now: Option<T>, (gap, under): (f32, Color), f: impl FnOnce(&mut Ui<'_>, &T)) {
    let open = now.is_some();
    let turn = ui.spring(("unfold", key), if open { 1.0 } else { 0.0 }).clamp(0.0, 1.0);
    let last = ui.local_mut(("last", key), || None::<T>, |last| {
        if open {
            *last = now;
        } else if turn <= 0.0 {
            *last = None;
        }
        last.clone()
    });
    let Some(last) = last else { return };
    let tall = ui.local(("tall", key), || 0.0f32);
    let part = Style::column().w_fill();
    let part = if turn < 1.0 { part.h(tall * turn).overflow_hidden() } else { part };
    let (_, whole) = ui.column().style(part).mt(-gap * (1.0 - turn)).children(|ui| {
        ui.stack().w_fill().children(|ui| {
            let whole = ui.key(key, |ui| ui.column().w_fill().children_with_response(|ui| f(ui, &last)));
            veil(ui, turn, under);
            whole
        })
    });
    let now = whole.rect().h;
    if now != tall {
        ui.local_mut(("tall", key), || 0.0f32, |tall| *tall = now);
        ui.request_repaint();
    }
}

/// What the buffer holds, from its start on the left to now on the right: games brighter than the
/// screen, and the last `kept` seconds lit.
pub fn timeline(ui: &mut Ui<'_>, height: f32, secs: f64, parts: &[Segment], kept: f64) {
    ui.canvas(Sizing::FILL, height).aria_label(t::in_buffer()).paint(|p| {
        let (w, h) = p.size();
        if secs <= 0.0 || parts.is_empty() {
            p.rounded(Rect::new(0.0, 0.0, w, h), h / 2.0, RAISED);
            return;
        }
        let at = |ago: f64| ((1.0 - ago / secs).clamp(0.0, 1.0) as f32) * w;
        let cut = kept.min(secs);
        for s in parts {
            let game = s.name != "Desktop";
            let (off, on) = if game { (0x3d3d3d, 0xf5f5f5) } else { (0x222222, 0x8f8f8f) };
            let mut piece = |from: f64, to: f64, color: u32| {
                let (l, r) = (at(from), at(to));
                // A gap after each piece but the last.
                let r = if to > 0.0 { r - 2.0 } else { r };
                if r - l >= 1.0 {
                    p.rounded(Rect::new(l, 0.0, r - l, h), (h / 2.0).min(3.0), Color::hex(color));
                }
            };
            if s.from > cut {
                piece(s.from, s.to.max(cut), off);
            }
            if s.to < cut {
                piece(s.from.min(cut), s.to, on);
            }
        }
    });
}

// All windows are drawn by one thread, and each test has one of its own.
thread_local!(static BORING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// Whether nothing is to look like film, as the setting `boring` says: strips of pictures have no
/// holes and no lines between the pictures, and amounts are plain bars. All moves as it does else.
pub fn boring() -> bool {
    BORING.get()
}

pub fn be_boring(boring: bool) {
    BORING.set(boring);
}

/// How high the edges of a film are drawn that has room for `band`: if it is to be boring, they are
/// thin lines close to the pictures.
pub fn edge(band: f32) -> f32 {
    if boring() { band.min(2.0) } else { band }
}

/// How wide a grip is, and the empty place between it and what is cut off.
pub const HANDLE: f32 = 14.0;
pub const GAP: f32 = 4.0;
/// Of the corners of a film.
pub const CORNERS: f32 = 5.0;
/// From one hole of a film to the next, about.
pub const HOLES: f32 = 8.0;

/// Makes a strip of pictures a film, `at` being all of it, with edges `band` high above and below
/// the pictures. What is `kept`, from one cut to the other, is lit, and the rest is dim. A grip is
/// the end of the lit piece itself, outside of the cut: for the start and the end, whether there is
/// one and whether the keys move it. `under` is the colour that the film lies on.
pub fn film(p: &mut Painter<'_>, at: Rect, band: f32, (left, right): (f32, f32), grips: [Option<bool>; 2], lit: bool, under: Color) {
    let plain = boring();
    let (free, band) = (band - edge(band), edge(band));
    let at = Rect::new(at.x, at.y + free, at.w, at.h - 2.0 * free);
    let (end, bottom, r) = (at.x + at.w, at.y + at.h, CORNERS);
    let mut bands = |x: f32, to: f32, [l, r]: [f32; 2], color| {
        p.rounded(Rect::new(x, at.y, to - x, band), [l, r, 0.0, 0.0], color);
        p.rounded(Rect::new(x, bottom - band, to - x, band), [0.0, 0.0, r, l], color);
    };
    bands(at.x, end, [r, r], PICKED);
    bands(left, right, [0.0, if grips[1].is_none() { r } else { 0.0 }], WHITE);
    for (x, to) in [(at.x, left), (right, end)] {
        if to > x {
            p.rect(Rect::new(x, at.y + band, to - x, at.h - 2.0 * band), BLACK.alpha(0.68));
        }
    }
    // As many as fit whole. One path, as boxes this small are fitted to whole pixels and come out
    // uneven.
    let count = if plain { 0.0 } else { (at.w / HOLES).round().max(1.0) };
    let mut holes = Path::new();
    for i in 0..count as usize {
        let x = at.x + (i as f32 + 0.5) * at.w / count;
        for y in [at.y + band / 2.0, bottom - band / 2.0] {
            holes.rounded_rect(Rect::new(x - 2.0, y - band * 0.27, 4.0, band * 0.54), 1.0);
        }
    }
    p.fill_path(&holes, FillRule::NonZero, under);
    if grips[1].is_none() {
        p.rect(Rect::new(right - 1.5, at.y + band, 1.5, at.h - 2.0 * band), WHITE);
    }
    for (first, active) in [(true, grips[0]), (false, grips[1])] {
        let Some(active) = active else { continue };
        let (x, corners) = if first { (left - HANDLE, [r, 0.0, 0.0, r]) } else { (right, [0.0, r, r, 0.0]) };
        // The corners of the grip are round on nothing, not on the film that goes on.
        let (from, to) = if first { (x - GAP, x + r) } else { (x + HANDLE - r, x + HANDLE + GAP) };
        let (from, to) = (from.max(at.x), to.min(end));
        if to > from {
            p.rect(Rect::new(from, at.y, to - from, at.h), under);
        }
        p.rounded(Rect::new(x, at.y, HANDLE, at.h), corners, WHITE);
        let mark = match (active, lit) {
            (true, true) => BLACK,
            (true, false) => STRONG,
            (false, _) => SOFT,
        };
        let mut line = Path::new();
        line.rounded_rect(Rect::new(x + HANDLE / 2.0 - 1.0, at.y + at.h / 2.0 - 7.0, 2.0, 14.0), 1.0);
        p.fill_path(&line, FillRule::NonZero, mark);
    }
}

/// The edges of a piece of film cut out of a longer one, around the pictures in its middle.
pub fn edges(p: &mut Painter<'_>, band: f32, lit: bool, under: Color) {
    let (w, h) = p.size();
    let mut holes = Path::new();
    for y in [band - edge(band), h - band] {
        p.rect(Rect::new(0.0, y, w, edge(band)), if lit { WHITE } else { PICKED });
        if boring() {
            continue;
        }
        // From the right, where the film stays as it gets shorter.
        let mut x = w - HOLES / 2.0;
        while x > 2.0 {
            holes.rounded_rect(Rect::new(x - 2.0, y + band * 0.23, 4.0, band * 0.54), 1.0);
            x -= HOLES;
        }
    }
    p.fill_path(&holes, FillRule::NonZero, under);
    if !lit {
        p.rect(Rect::new(0.0, band, w, h - 2.0 * band), BLACK.alpha(0.68));
    }
}

/// What a clip without a picture shows: a frame of the countdown before a film, `w` by `h`, with the
/// place for a number in its middle. That is empty but for as much of the cross as it is `open`.
pub fn leader(ui: &mut Ui<'_>, (w, h): (f32, f32), open: f32) {
    if boring() {
        return;
    }
    ui.stack().absolute().left(0).top(0).size(w, h).children(|ui| {
        ui.canvas(w, h).pointer_events_none().paint(|p| {
            let (x, y, r) = (w / 2.0, h / 2.0, h * if h > 80.0 { 0.42 } else { 0.46 });
            let width = (h / 90.0).clamp(1.0, 1.5);
            for (from, to) in [((0.0, y), (x - r, y)), ((x + r, y), (w, y)), ((x, 0.0), (x, y - r)), ((x, y + r), (x, h))] {
                p.line(from, to, width, STRONG);
            }
            if open > 0.0 {
                p.line((x - r, y), (x + r, y), width, STRONG.alpha(open));
                p.line((x, y - r), (x, y + r), width, STRONG.alpha(open));
            }
            p.circle((x, y), r, width, STRONG);
            // Two circles run into one in the list.
            if h > 80.0 {
                p.circle((x, y), r * 0.86, width, STRONG);
            }
        });
    });
}

/// A piece of blank film as long as `part` of its place, for one of several amounts.
pub fn footage(ui: &mut Ui<'_>, part: f32) {
    ui.canvas(Sizing::FILL, 14).pointer_events_none().paint(|p| {
        const FRAME: f32 = 16.0;
        let (w, h) = p.size();
        if boring() {
            let bar = |w: f32| Rect::new(0.0, h / 2.0 - 3.0, w, 6.0);
            p.rounded(bar(w), 3.0, RAISED);
            p.rounded(bar((w * part).max(6.0)), 3.0, WHITE);
            return;
        }
        let w = (w * part).max(FRAME);
        // What is cut out of it is open: the row under it may be lit.
        let mut film = Path::new();
        film.rounded_rect(Rect::new(0.0, 0.0, w, h), 2.5);
        let mut x = 1.0;
        while x < w - 1.0 {
            let end = (x + FRAME - 1.5).min(w - 1.0);
            film.rounded_rect(Rect::new(x, 4.0, end - x, h - 8.0), 0.5);
            for i in 0..4 {
                let hole = x + 0.6 + i as f32 * FRAME / 4.0;
                if hole + 2.0 < w - 1.0 {
                    film.rounded_rect(Rect::new(hole, 1.1, 2.0, 1.8), 0.5);
                    film.rounded_rect(Rect::new(hole, h - 2.9, 2.0, 1.8), 0.5);
                }
            }
            x += FRAME;
        }
        p.fill_path(&film, FillRule::EvenOdd, WHITE);
    });
}

/// How something is doing: a quiet check, a ring, a ring with a mark, or a solid disc.
pub fn mark(ui: &mut Ui<'_>, level: Level) {
    ui.canvas(18, 18).paint(|p| {
        let icon = Rect::new(3.0, 3.0, 12.0, 12.0);
        match level {
            Level::Good => p.icon(IconName::Check, icon, DIM),
            Level::Waiting => p.circle((9.0, 9.0), 5.0, 1.5, STRONG),
            Level::Warning => {
                p.circle((9.0, 9.0), 8.0, 1.5, WHITE);
                p.rounded(Rect::new(8.2, 5.0, 1.6, 5.0), 0.8, WHITE);
                p.rounded(Rect::new(8.2, 11.4, 1.6, 1.6), 0.8, WHITE);
            }
            Level::Bad => {
                p.rounded(Rect::new(0.0, 0.0, 18.0, 18.0), 9.0, WHITE);
                p.icon(IconName::Close, icon, BLACK);
            }
        }
    });
}

/// Loudness from -60 dB to 0.
pub fn meter(ui: &mut Ui<'_>, db: Option<f32>) {
    let level = db.map_or(0.0, |db| ((db + 60.0) / 60.0).clamp(0.0, 1.0));
    // It moves all the time, so only for someone who looks: a game may be running.
    let level = if ui.window_focused() { ui.spring("level", level) } else { ui.snap_spring("level", level) };
    ui.canvas(72, 4).paint(|p| {
        let (w, h) = p.size();
        p.rounded(Rect::new(0.0, 0.0, w, h), 2.0, LINE);
        if level > 0.0 {
            p.rounded(Rect::new(0.0, 0.0, (w * level).max(h), h), 2.0, SOFT);
        }
    });
}

/// How much of some work is done, as a bar that fills what is left of its row.
pub fn progress(ui: &mut Ui<'_>, percent: u32, name: &str) {
    let mut theme = ui.theme();
    // The rest of the bar has to be seen on a card.
    theme.muted = PICKED;
    let done = ui.spring(("progress", name), percent as f32 / 100.0).clamp(0.0, 1.0);
    ui.with_theme(theme, |ui| {
        ui.progress(f64::from(done)).w_fill().aria_label(name);
    });
}

/// The name of a section of a list, small and quiet, with a line to how many there are in it. One
/// that is `under` another stands apart from it.
pub fn heading(ui: &mut Ui<'_>, name: &str, count: usize, under: bool) {
    ui.row().w_fill().h(if under { 44 } else { 28 }).pt(if under { 16 } else { 0 }).px(8).gap(10).items_center().children(|ui| {
        ui.text(name.to_uppercase()).text_size(11).font_medium().letter_spacing(0.8).text_color(DIM);
        ui.row().w_fill().h(1).bg(LINE).children(|_| {});
        ui.text(count).text_size(12).tabular_nums(true).text_color(DIM);
    });
}

/// A short word in a rounded box: solid for the one that matters, outlined for the rest.
pub fn chip(ui: &mut Ui<'_>, text: &str, solid: bool) -> Response {
    let c = ui.row().h(20).px(8).items_center().rounded_full();
    let c = if solid { c.bg(WHITE) } else { c.border(1, STRONG) };
    c.children_with_response(|ui| {
        ui.text(text).text_size(12).font_medium().tabular_nums(true).text_color(if solid { BLACK } else { SOFT });
    })
    .1
}

#[derive(Clone, Copy, PartialEq)]
enum WindowButton {
    Minimize,
    Maximize { maximized: bool },
    Close,
}

const BUTTON: f32 = 30.0;

fn paint_window_button(p: &mut Painter<'_>, kind: WindowButton, light: f32, pressed: bool) {
    let (back, front) = if kind == WindowButton::Close { (WHITE, BLACK) } else { (PICKED, WHITE) };
    let (back, front) = (SURFACE.mix(back, light), DIM.mix(front, light));
    // Pressed, it gives way a little.
    let inset = if pressed { 1.5 } else { 0.0 };
    p.rounded(Rect::new(inset, inset, BUTTON - 2.0 * inset, BUTTON - 2.0 * inset), BUTTON / 2.0, back);
    let w = 1.5;
    match kind {
        WindowButton::Minimize => p.line((10.5, 15.0), (19.5, 15.0), w, front),
        WindowButton::Close => {
            p.line((11.2, 11.2), (18.8, 18.8), w, front);
            p.line((18.8, 11.2), (11.2, 18.8), w, front);
        }
        // Two corners, pointing out to grow and in to shrink.
        WindowButton::Maximize { maximized } => {
            let (corner, arm) = if maximized { (13.2, -3.7) } else { (10.7, 4.0) };
            for (c, a) in [(corner, arm), (BUTTON - corner, -arm)] {
                p.line((c, c), (c + a, c), w, front);
                p.line((c, c), (c, c + a), w, front);
            }
        }
    }
}

/// The window's own buttons, for a window without the system's bar. `over` keeps whether
/// the maximize button is hovered and pressed.
pub fn window_buttons(ui: &mut Ui<'_>, over: &mut (bool, bool)) {
    let maximized = ui.window_maximized();
    ui.row().gap(4).items_center().children(|ui| {
        let plain = |ui: &mut Ui<'_>, kind, name: &str| {
            let was = ui.local(("over", name), || false);
            let light = ui.spring(("light", name), if was { 1.0 } else { 0.0 });
            let button = ui.canvas(BUTTON, BUTTON).focusable().rounded(BUTTON / 2.0).aria_label(name).aria_role(cpui::accesskit::Role::Button);
            let response = button.paint(|p| {
                let pressed = p.response().pressed();
                paint_window_button(p, kind, light, pressed);
            });
            if response.hovered() != was {
                ui.local_mut(("over", name), || false, |over| *over = !was);
                ui.request_repaint();
            }
            ui.tooltip_with(&response, name);
            response.clicked()
        };
        if plain(ui, WindowButton::Minimize, t::minimize()) {
            ui.minimize_window();
        }
        // Windows shows its layouts over the maximize button, which only a real button can be: an
        // unseen one lies over the picture.
        let mut unseen = ui.theme().with_radius(BUTTON / 2.0);
        unseen.control_height_sm = BUTTON;
        (unseen.foreground, unseen.muted) = (WHITE.alpha(0.0), WHITE.alpha(0.0));
        let was = *over;
        let light = ui.spring("maximize", if was.0 { 1.0 } else { 0.0 });
        let button = ui.stack().size(BUTTON, BUTTON).children(|ui| {
            ui.canvas(BUTTON, BUTTON).paint(|p| paint_window_button(p, WindowButton::Maximize { maximized }, light, was.1));
            ui.with_theme(unseen, |ui| {
                let name = if maximized { t::restore() } else { t::maximize() };
                ui.button(name).icon(IconName::Plus).icon_only().small().ghost().tooltip(name).maximize_button().response()
            })
        });
        *over = (button.hovered(), button.pressed());
        if *over != was {
            ui.request_repaint();
        }
        if button.clicked() {
            ui.set_window_maximized(!maximized);
        }
        if plain(ui, WindowButton::Close, t::close()) {
            ui.request_close();
        }
    });
}
