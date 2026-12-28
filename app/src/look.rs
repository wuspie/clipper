//! The look shared by every window: black, white and what lies between. Nothing is told by hue,
//! so meaning is in brightness and shape.
use cpui::{Bitmap, Color, FillRule, FontSet, FontSpec, IconName, Painter, Path, Rect, Response, Sizing, Theme, Ui};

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

/// How wide a grip is.
pub const HANDLE: f32 = 18.0;

/// What a part of a strip of pictures is dragged by: a capsule with six dots around `at`, apart
/// from the pictures by a dark rim. Of two, only the one that the keys move is `active`.
pub fn grip(p: &mut Painter<'_>, at: (f32, f32), height: f32, lit: bool, active: bool) {
    let (x, y) = at;
    let mut capsule = |grow: f32, color| {
        let (w, h) = (HANDLE + grow * 2.0, height + grow * 2.0);
        let mut path = Path::new();
        path.rounded_rect(Rect::new(x - w / 2.0, y - h / 2.0, w, h), w / 2.0);
        p.fill_path(&path, FillRule::NonZero, color);
    };
    capsule(2.0, BLACK);
    capsule(0.0, if active { WHITE } else { STRONG });
    let r = if lit { 1.5 } else { 1.25 };
    let dots = match (active, lit) {
        (true, true) => BLACK,
        (true, false) => STRONG,
        (false, _) => SOFT,
    };
    for side in [-2.5, 2.5] {
        for down in [-5.0, 0.0, 5.0] {
            // A path, as boxes this small are fitted to whole pixels and come out uneven.
            let mut dot = Path::new();
            dot.arc((x + side, y + down), r, 0.0, std::f32::consts::TAU).close();
            p.fill_path(&dot, FillRule::NonZero, dots);
        }
    }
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
    ui.canvas(72, 4).paint(|p| {
        let (w, h) = p.size();
        p.rounded(Rect::new(0.0, 0.0, w, h), 2.0, LINE);
        let level = db.map_or(0.0, |db| ((db + 60.0) / 60.0).clamp(0.0, 1.0));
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
    ui.with_theme(theme, |ui| {
        ui.progress(f64::from(percent) / 100.0).w_fill().aria_label(name);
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

fn paint_window_button(p: &mut Painter<'_>, kind: WindowButton, (hovered, pressed): (bool, bool)) {
    let (back, front) = match (hovered, kind) {
        (false, _) => (SURFACE, DIM),
        (true, WindowButton::Close) => (WHITE, BLACK),
        (true, _) => (PICKED, WHITE),
    };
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
            let button = ui.canvas(BUTTON, BUTTON).focusable().rounded(BUTTON / 2.0).aria_label(name).aria_role(cpui::accesskit::Role::Button);
            let response = button.paint(|p| {
                let r = p.response();
                paint_window_button(p, kind, (r.hovered(), r.pressed()));
            });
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
        let button = ui.stack().size(BUTTON, BUTTON).children(|ui| {
            ui.canvas(BUTTON, BUTTON).paint(|p| paint_window_button(p, WindowButton::Maximize { maximized }, was));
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
