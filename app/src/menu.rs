//! The menu of the icon in the tray: a window of Clipper's own, in place of the menu of Windows.
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use cpui::accesskit::Role;
use cpui::{Font, FontWeight, IconName, Key, Options, Rect, Style, Ui, Waker, Window};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::look::{self, BLACK, DIM, PICKED, SOFT, WHITE};
use crate::popup::{self, MARGIN};
use crate::{detect, system, text as t};

/// The card, by its longest row at least this wide.
const NARROWEST: f32 = 216.0;
const PAD: f32 = 6.0;
const ROW: f32 = 36.0;
/// The line between the rows and the room it takes.
const LINE: f32 = 9.0;
/// How far the card stays from the edges of the screen and the taskbar.
const GAP: f32 = 8.0;
const ENTER: f32 = 0.2;

/// Where the menu was asked for, in physical pixels, until that is read.
static ASKED: Mutex<Option<(i32, i32)>> = Mutex::new(None);
static WAKER: OnceLock<Waker> = OnceLock::new();
/// What the window of the icon does with its messages by itself.
static USUAL: AtomicIsize = AtomicIsize::new(0);

/// Takes over the right click on the icon, which CPUI answers only with the menu of Windows and
/// does not report. That goes through the window the icon sends its messages to. Returns whether it
/// was found; if not, the icon needs a menu of Windows.
pub fn take_over(waker: Waker) -> bool {
    let Some(window) = tray_window() else { return false };
    let _ = WAKER.set(waker);
    unsafe {
        // Known before the first message can come to `on_message`, on the thread of the window.
        USUAL.store(GetWindowLongPtrW(window, GWLP_WNDPROC), Ordering::SeqCst);
        SetWindowLongPtrW(window, GWLP_WNDPROC, on_message as *const () as isize) != 0
    }
}

/// The hidden window that CPUI makes for the icon.
fn tray_window() -> Option<HWND> {
    let class = detect::wide("CpuiTrayWindow");
    let mut window: HWND = std::ptr::null_mut();
    loop {
        // Other programs made with CPUI have such windows too.
        window = unsafe { FindWindowExW(std::ptr::null_mut(), window, class.as_ptr(), std::ptr::null()) };
        if window.is_null() {
            return None;
        }
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, &mut pid) };
        if pid == std::process::id() {
            return Some(window);
        }
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // The icon's own message: what was done is in the low word, and where in the other parameter,
    // as two signed numbers. The menu key on the icon comes as the right click does.
    if message == WM_APP && (l & 0xffff) as u32 == WM_CONTEXTMENU {
        let at = (i32::from(w as u16 as i16), i32::from((w >> 16) as u16 as i16));
        // Windows lets the one who was clicked come to the front, and only with that can the menu
        // have the keyboard and be told when it loses it.
        unsafe { SetForegroundWindow(window) };
        *ASKED.lock().unwrap() = Some(at);
        if let Some(waker) = WAKER.get() {
            waker.wake();
        }
        return 0;
    }
    unsafe {
        let usual: WNDPROC = std::mem::transmute(USUAL.load(Ordering::SeqCst));
        CallWindowProcW(usual, window, message, w, l)
    }
}

/// Where the menu was asked for since the last call.
pub fn asked() -> Option<(i32, i32)> {
    ASKED.lock().unwrap().take()
}

pub fn window(id: u64) -> Window {
    Window::named(("menu", id))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Clip,
    Open,
    Update,
    Quit,
    /// Closed without choosing.
    Nothing,
}

pub struct Menu {
    pub id: u64,
    /// Where it was asked for, in physical pixels.
    at: (i32, i32),
    /// The hotkey as it is shown, if it works.
    keys: String,
    /// The version that waits to be installed.
    update: Option<u32>,
    shown: Option<Instant>,
    /// The row that Enter chooses, and the one under the pointer.
    picked: Option<usize>,
    over: Option<usize>,
    /// Times left to ask for the keyboard, which the system may refuse at first.
    grabs: u8,
    /// The window in front instead, if the keyboard was never given.
    front: Option<isize>,
}

impl Menu {
    pub fn new(id: u64, at: (i32, i32), keys: String, update: Option<u32>) -> Menu {
        Menu { id, at, keys, update, shown: None, picked: None, over: None, grabs: 20, front: None }
    }

    /// With a row picked, to be drawn.
    #[cfg(test)]
    pub fn example(self) -> Menu {
        Menu { picked: Some(0), ..self }
    }

    fn rows(&self) -> Vec<(Pick, IconName, String)> {
        let mut rows = vec![(Pick::Clip, IconName::Film, t::save_clip().to_owned()), (Pick::Open, IconName::Settings, t::open_clipper().to_owned())];
        rows.extend(self.update.map(|v| (Pick::Update, IconName::Download, t::update_to(v))));
        rows.push((Pick::Quit, IconName::Power, t::quit().to_owned()));
        rows
    }

    fn card(&self) -> (f32, f32) {
        let rows = self.rows();
        let letters = rows.iter().map(|(what, _, name)| name.chars().count() + if *what == Pick::Clip { self.keys.chars().count() } else { 0 }).max().unwrap_or(0);
        ((letters as f32 * 8.0 + 76.0).max(NARROWEST), ROW * rows.len() as f32 + LINE + 2.0 * PAD)
    }

    pub fn options(&self) -> Options {
        let (w, h) = self.card();
        popup::options("Clipper", (w + 2.0 * MARGIN, h + 2.0 * MARGIN), true)
    }

    pub fn show(&mut self, ui: &mut Ui<'_>) -> Option<Pick> {
        let card = self.card();
        let first = self.shown.is_none();
        if first {
            self.place(ui, card);
        }
        let since = self.shown.get_or_insert_with(Instant::now).elapsed().as_secs_f32();
        let enter = if ui.theme().motion == 0.0 { 1.0 } else { popup::spring(since, ENTER) };
        if enter < 1.0 {
            ui.request_repaint();
        }

        let mut pick = ui.take_key(Key::Escape).then_some(Pick::Nothing);
        let rows = self.rows();
        let n = rows.len();
        if ui.take_key(Key::Down) || ui.take_key(Key::Tab) {
            self.picked = Some(self.picked.map_or(0, |i| (i + 1) % n));
        }
        if ui.take_key(Key::Up) {
            self.picked = Some(self.picked.map_or(n - 1, |i| (i + n - 1) % n));
        }
        if ui.take_key(Key::Enter) || ui.take_key(Key::Space) {
            pick = pick.or(self.picked.map(|i| rows[i].0));
        }

        let mut over = None;
        let light = Style::column().opacity(enter.max(0.05));
        ui.stack().fill().p(MARGIN).translate(0, 6.0 * (1.0 - enter)).children(|ui| {
            ui.column().style(light).size(card.0, card.1).p(PAD).bg(BLACK).border(1, look::LINE).rounded(14).shadow_lg().children(|ui| {
                for (i, (what, icon, name)) in rows.into_iter().enumerate() {
                    if what == Pick::Quit {
                        ui.column().w_fill().h(LINE).px(8).justify_center().children(|ui| {
                            ui.row().w_fill().h(1).bg(look::LINE).children(|_| {});
                        });
                    }
                    let keys = if what == Pick::Clip { self.keys.as_str() } else { "" };
                    let r = row(ui, card.0 - 2.0 * PAD, icon, &name, keys, self.picked == Some(i));
                    if r.hovered() {
                        over = Some(i);
                    }
                    // Either button chooses, as in the menus of Windows.
                    if r.clicked() || r.secondary_clicked() {
                        pick = Some(what);
                    }
                }
            });
        });
        // The pointer takes the light when it moves to another row, and the keys keep it till then.
        if over != self.over {
            (self.over, self.picked) = (over, over);
            ui.request_repaint();
        }
        if first {
            return None;
        }
        if pick.is_none() && self.left(ui) {
            pick = Some(Pick::Nothing);
        }
        pick
    }

    /// Whether the user went elsewhere. Asks for the keyboard until it is given.
    fn left(&mut self, ui: &mut Ui<'_>) -> bool {
        if popup::in_front(ui) {
            (self.grabs, self.front) = (0, None);
        } else if self.grabs > 0 {
            self.grabs -= 1;
            ui.focus_window();
            if self.grabs == 0 {
                self.front = Some(system::front_window());
            }
        } else if self.front != Some(system::front_window()) {
            return true;
        }
        ui.request_repaint_after(Duration::from_millis(if self.grabs > 0 { 40 } else { 200 }));
        false
    }

    fn place(&self, ui: &mut Ui<'_>, card: (f32, f32)) {
        let screen = system::monitor_at(self.at);
        let Some(m) = popup::monitor(ui, screen) else { return };
        let at = (m.bounds.x + (self.at.0 - screen[0]) as f32 / m.scale, m.bounds.y + (self.at.1 - screen[1]) as f32 / m.scale);
        let (x, y) = corner(at, card, m.work_area);
        ui.set_window_position(x - MARGIN, y - MARGIN);
    }
}

/// The top left corner of a card opened at a point: above it and to the right, or on the other side
/// where there is no room, and always inside of `area`.
fn corner(at: (f32, f32), card: (f32, f32), area: Rect) -> (f32, f32) {
    let (left, top) = (area.x + GAP, area.y + GAP);
    let (right, bottom) = (area.x + area.w - GAP - card.0, area.y + area.h - GAP - card.1);
    let x = if at.0 > right { at.0 - card.0 } else { at.0 };
    let y = if at.1 - card.1 < top { at.1 } else { at.1 - card.1 };
    (x.min(right).max(left), y.min(bottom).max(top))
}

fn row(ui: &mut Ui<'_>, width: f32, icon: IconName, name: &str, keys: &str, picked: bool) -> cpui::Response {
    let light = ui.spring(("light", name), if picked { 1.0 } else { 0.0 }).clamp(0.0, 1.0);
    ui.canvas(width, ROW).rounded(9).aria_label(name).aria_role(Role::MenuItem).paint(|p| {
        if light > 0.0 {
            let inset = if p.response().pressed() { 1.0 } else { 0.0 };
            p.rounded(Rect::new(inset, inset, width - 2.0 * inset, ROW - 2.0 * inset), 9.0, PICKED.alpha(light));
        }
        // The line of Inter is 1.21 times as tall as its size.
        let top = |size: f32| (ROW - size * 1.21) / 2.0;
        p.icon(icon, Rect::new(11.0, (ROW - 16.0) / 2.0, 16.0, 16.0), SOFT.mix(WHITE, light));
        p.text(Font::ui(14.0).weight(FontWeight(500)), (38.0, top(14.0)), name, WHITE);
        let small = Font::ui(12.0);
        p.text(small, (width - 12.0 - p.measure(small, keys), top(12.0)), keys, DIM.mix(SOFT, light));
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Host(Menu, Option<Pick>);
    impl cpui::App for Host {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if let Some(p) = self.0.show(ui) {
                self.1 = Some(p);
            }
        }
    }

    fn host() -> cpui_test::Harness<Host> {
        host_with(None)
    }

    fn host_with(update: Option<u32>) -> cpui_test::Harness<Host> {
        let menu = Menu::new(1, (0, 0), "Alt+F8".into(), update);
        let (w, h) = menu.card();
        let mut h = cpui_test::Harness::with(cpui_test::Setup::new().size(w + 2.0 * MARGIN, h + 2.0 * MARGIN), Host(menu, None));
        h.frame();
        h
    }

    #[test]
    fn a_click_chooses() {
        let mut h = host();
        for (name, pick) in [("Сохранить клип", Pick::Clip), ("Открыть Clipper", Pick::Open), ("Выйти", Pick::Quit)] {
            h.click(cpui_test::Role::MenuItem, name);
            assert_eq!(h.app.1.take(), Some(pick), "{name}");
        }
        h.secondary_click(cpui_test::Role::MenuItem, "Выйти");
        assert_eq!(h.app.1, Some(Pick::Quit));
    }

    #[test]
    fn an_update_has_a_row() {
        let mut h = host_with(Some(2));
        h.click(cpui_test::Role::MenuItem, "Обновить до версии 2");
        assert_eq!(h.app.1.take(), Some(Pick::Update));
        h.click(cpui_test::Role::MenuItem, "Выйти");
        assert_eq!(h.app.1, Some(Pick::Quit));
    }

    #[test]
    fn keys_choose() {
        let mut h = host();
        h.key(Key::Enter);
        assert_eq!(h.app.1, None);
        h.key(Key::Down);
        h.key(Key::Enter);
        assert_eq!(h.app.1.take(), Some(Pick::Clip));
        // Around the ends.
        h.key(Key::Up);
        h.key(Key::Enter);
        assert_eq!(h.app.1.take(), Some(Pick::Quit));
        h.key(Key::Escape);
        assert_eq!(h.app.1, Some(Pick::Nothing));
    }

    #[test]
    fn keys_go_on_from_the_pointer() {
        let mut h = host();
        h.hover(cpui_test::Role::MenuItem, "Сохранить клип");
        h.frame();
        assert_eq!(h.app.0.picked, Some(0));
        h.key(Key::Down);
        h.frame();
        assert_eq!(h.app.0.picked, Some(1));
        h.leave();
        assert_eq!(h.app.0.picked, None);
    }

    /// Puts an icon in the tray for a moment, to see that CPUI still has what `take_over` relies on.
    #[test]
    #[ignore]
    fn tray_right_click() {
        let tray = cpui_desktop::Tray::new("io.github.clipper.test", &look::icon()).unwrap();
        let (woken, wakes) = std::sync::mpsc::channel();
        assert!(take_over(Waker::new(move || _ = woken.send(()))));
        let window = tray_window().unwrap();
        let send = |what: u32| unsafe {
            // To the left of the main screen, where the numbers are negative.
            let at = (-100i16 as u16 as usize) | (1060 << 16);
            SendMessageW(window, WM_APP, at, (what | 1 << 16) as isize);
        };
        send(WM_CONTEXTMENU);
        assert_eq!(asked(), Some((-100, 1060)));
        assert_eq!(asked(), None);
        assert!(wakes.recv_timeout(Duration::from_secs(5)).is_ok());
        // The rest still goes to CPUI: NIN_SELECT, the left click.
        send(WM_USER);
        assert_eq!(tray.events().collect::<Vec<_>>(), [cpui_desktop::TrayEvent::Clicked]);
    }

    #[test]
    fn stays_on_the_screen() {
        let card = (200.0, 100.0);
        let area = Rect::new(0.0, 0.0, 1920.0, 1040.0);
        // On the taskbar at the bottom, first with room to the right.
        assert_eq!(corner((1600.0, 1060.0), card, area), (1600.0, 932.0));
        assert_eq!(corner((1900.0, 1060.0), card, area), (1700.0, 932.0));
        // A taskbar at the top, and a screen to the left of the main one.
        assert_eq!(corner((1000.0, 20.0), card, Rect::new(0.0, 40.0, 1920.0, 1040.0)), (1000.0, 48.0));
        assert_eq!(corner((-5.0, 1060.0), card, Rect::new(-1920.0, 0.0, 1920.0, 1040.0)), (-208.0, 932.0));
    }
}
