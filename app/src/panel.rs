//! The main window: the Doctor, the clips and the settings.
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use cpui::{FileDialog, IconName, Key, Response, Shortcut, Ui};

use crate::Clipper;
use crate::config::Config;
use crate::doctor::{self, Check, Facts, Fix, Level};
use crate::glow::{self, Selection};
use crate::look::{self, BLACK, DIM, LINE, RAISED, SOFT, SURFACE, WHITE};
use crate::stock::Stock;
use crate::text as t;
use crate::update::{self, State};
use crate::{lang, nlu, system};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Doctor,
    Clips,
    Stats,
    Settings,
}

pub struct Panel {
    pub page: Page,
    draft: Config,
    folder: String,
    pub error: Option<String>,
    /// Asked of the system now and then, not on every frame.
    looked: Option<Instant>,
    autostart: bool,
    free: Option<u64>,
    folder_selection: Selection,
    /// The next keys pressed become this hotkey.
    recording: Option<Hotkey>,
    /// The maximize button is hovered and pressed.
    maximize: (bool, bool),
    /// What was shown last: the page, whether the clips were in a grid, and whether they were those of
    /// the recycle bin. And from where the present one came in.
    was: Option<(Page, bool, bool)>,
    side: (f32, f32),
}

impl Panel {
    pub fn new(config: &Config) -> Panel {
        Panel {
            folder_selection: Selection::default(),
            recording: None,
            maximize: (false, false),
            was: None,
            side: (0.0, 0.0),
            page: Page::Doctor,
            draft: config.clone(),
            folder: config.folder.display().to_string(),
            error: None,
            looked: None,
            autostart: false,
            free: None,
        }
    }
}

impl Clipper {
    fn checks(&mut self) -> Vec<Check> {
        let config = self.config();
        if self.panel.looked.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
            self.panel.looked = Some(Instant::now());
            self.panel.autostart = system::autostart();
            self.panel.free = system::free_bytes(&config.folder);
        }
        let sound = self.sound.map(|s| s.filter(|(_, at)| at.elapsed() < Duration::from_secs(10)).map(|s| s.0));
        doctor::checks(&Facts {
            config: &config,
            screens: &self.screens,
            status: self.status.as_ref(),
            silent: self.status_at.elapsed(),
            fatal: self.fatal.as_deref(),
            restarts: self.recorder.as_ref().map_or(0, |r| r.starts().saturating_sub(1)),
            game: self.game.as_ref(),
            front: self.front.as_ref(),
            elevated: self.elevated,
            hotkey_error: self.hotkey_error.as_deref(),
            quick_error: self.quick_error.as_deref(),
            free_bytes: self.panel.free,
            autostart: self.panel.autostart,
            sound,
        })
    }

    fn mend(&mut self, fix: &Fix) {
        let result = match fix {
            Fix::ThisIsAGame => self.mark_as(true),
            Fix::NotAGame => self.mark_as(false),
            Fix::NextMethod => self.next_method(),
            Fix::RestartRecorder => {
                self.restart_recorder();
                Ok(())
            }
            Fix::SmallerBuffer => {
                let mut c = self.config();
                c.buffer_secs = (c.buffer_secs * 2 / 3 / 30 * 30).max(30);
                self.apply(c)
            }
            Fix::Autostart => {
                self.panel.looked = None;
                system::set_autostart(true)
            }
            Fix::Settings => {
                self.open_settings();
                Ok(())
            }
            Fix::RunAsAdmin => {
                self.quit(true);
                Ok(())
            }
        };
        self.panel.error = result.err();
    }

    fn open_settings(&mut self) {
        self.panel.draft = self.config();
        self.panel.folder = self.panel.draft.folder.display().to_string();
        self.panel.recording = None;
        self.panel.page = Page::Settings;
    }

    pub fn panel_ui(&mut self, ui: &mut Ui<'_>) {
        ui.request_repaint_after(Duration::from_secs(1));
        ui.set_locale(t::locale());
        look::be_boring(self.config().boring);
        ui.column().fill().children(|ui| {
            ui.row().w_fill().h(50).pl(20).pr(10).gap(14).items_center().drag_window().children(|ui| {
                ui.text("Clipper").text_size(15).font_semibold();
                let mut page = self.panel.page;
                // The chosen tab is the lighter one, so its colours are not the theme's.
                let mut theme = ui.theme();
                (theme.muted, theme.surface) = (SURFACE, look::PICKED);
                let changed = ui.with_theme(theme, |ui| {
                    ui.segmented(&mut page).small().aria_label(t::page()).children(|s| {
                        s.item(Page::Doctor, "Doctor");
                        s.item(Page::Clips, t::clips());
                        s.item(Page::Stats, t::stats());
                        s.item(Page::Settings, t::settings());
                    })
                });
                if changed {
                    if page == Page::Settings {
                        self.open_settings();
                    }
                    self.panel.page = page;
                    self.rest();
                }
                ui.spacer();
                look::window_buttons(ui, &mut self.panel.maximize);
            });
            let came = self.arrival(ui);
            let away = (self.panel.side.0 * (1.0 - came), self.panel.side.1 * (1.0 - came));
            ui.stack().fill().children(|ui| {
                ui.column().fill().px(20).pt(4).pb(16).gap(12).translate(away.0, away.1).children(|ui| {
                    look::unfold(ui, "error", self.panel.error.clone(), (12.0, BLACK), |ui, error| {
                        ui.row().w_fill().px(12).py(8).gap(10).items_center().bg(SURFACE).border(1, WHITE).rounded(12).children(|ui| {
                            look::mark(ui, Level::Bad);
                            ui.text(error).w_fill();
                            if ui.button(t::close()).icon(IconName::Close).icon_only().small().ghost().tooltip(t::close()).clicked() {
                                self.panel.error = None;
                            }
                        });
                    });
                    match self.panel.page {
                        Page::Doctor => self.doctor_ui(ui),
                        Page::Clips => self.clips_ui(ui),
                        Page::Stats => self.stats_ui(ui),
                        Page::Settings => self.settings_ui(ui),
                    }
                });
                look::veil(ui, came, BLACK);
            });
        });
    }

    /// How far what is shown has come in, from 0 to 1. It is there at once in a window just opened.
    fn arrival(&mut self, ui: &mut Ui<'_>) -> f32 {
        let page = self.panel.page;
        let clips = page == Page::Clips;
        let now = (page, clips && self.config().grid, clips && self.library.in_bin);
        if let Some(was) = self.panel.was.replace(now).filter(|was| *was != now) {
            const FAR: f32 = 28.0;
            // From the side of its tab; the bin is behind the clips, and a list becomes a grid in its place.
            let on = if was.0 != page { page as u8 > was.0 as u8 } else { now.2 };
            self.panel.side = if was.0 == page && was.2 == now.2 { (0.0, 10.0) } else { (if on { FAR } else { -FAR }, 0.0) };
            ui.snap_spring("page", 0.0);
        }
        ui.spring("page", 1.0)
    }

    fn doctor_ui(&mut self, ui: &mut Ui<'_>) {
        let checks = self.checks();
        let (bad, warnings) = (count(&checks, Level::Bad), count(&checks, Level::Warning));
        let starting = checks.iter().any(|c| c.level == Level::Waiting && c.name == t::recorder());
        let title = match (bad, warnings) {
            (0, _) if starting => t::starting(),
            (0, 0) => t::all_works(),
            (0, _) => t::works_but(),
            _ => t::must_mend(),
        };
        let recording = self.game.as_ref().map_or("Desktop", |g| &g.name).to_owned();
        let mut chosen = None;
        ui.scroll().fill().children(|ui| {
            ui.column().w_fill().gap(16).pr(4).children(|ui| {
                ui.column().w_fill().px(14).py(10).gap(10).bg(SURFACE).border(1, LINE).rounded(14).children(|ui| {
                    ui.row().w_fill().gap(12).items_center().children(|ui| {
                        ui.column().w_fill().children(|ui| {
                            ui.text(title).text_size(30).line_height(36).font_bold().letter_spacing(-0.7);
                            ui.text(t::recording_now(&recording)).muted().truncate();
                        });
                        if ui.button(t::check_all()).primary().loading(self.testing()).clicked() {
                            self.run_test();
                        }
                    });
                    let (secs, parts) = self.status.as_ref().map_or((0.0, &[][..]), |s| (s.secs, &s.timeline));
                    ui.column().w_fill().gap(6).children(|ui| {
                        look::timeline(ui, 8.0, secs, parts, secs);
                        ui.row().w_fill().children(|ui| {
                            ui.text(t::time_ago(nlu::clock_text(secs))).text_sm().muted().tabular_nums(true);
                            ui.spacer();
                            ui.text(t::now()).text_sm().muted();
                        });
                    });
                    look::unfold(ui, "test", self.test.clone(), (10.0, SURFACE), |ui, result| {
                        let (level, text) = match result {
                            Ok(text) => (Level::Good, text),
                            Err(text) => (Level::Bad, text),
                        };
                        ui.row().w_fill().gap(10).items_center().children(|ui| {
                            look::mark(ui, level);
                            ui.text(text).w_fill();
                        });
                    });
                });
                let wrong = |c: &&Check| matches!(c.level, Level::Bad | Level::Warning);
                let first: Vec<&Check> = checks.iter().filter(wrong).collect();
                let rest: Vec<&Check> = checks.iter().filter(|c| !wrong(c)).collect();
                for (name, group) in [(t::attention(), first), (t::in_order(), rest)] {
                    if group.is_empty() {
                        continue;
                    }
                    ui.column().w_fill().children(|ui| {
                        section(ui, name);
                        for c in group {
                            ui.key(c.name, |ui| self.check_ui(ui, c, &mut chosen));
                        }
                    });
                }
                if ui.button(t::copy_report()).ghost().icon(IconName::Copy).clicked() {
                    ui.copy_text(self.report(&checks));
                    ui.toast(t::report_copied());
                }
            });
        });
        if let Some(fix) = chosen {
            self.mend(&fix);
        }
    }

    fn check_ui(&self, ui: &mut Ui<'_>, c: &Check, chosen: &mut Option<Fix>) {
        let loud = matches!(c.level, Level::Bad | Level::Warning);
        ui.row().w_fill().min_h(34).gap(8).items_center().children(|ui| {
            look::mark(ui, c.level);
            ui.text(c.name).w(132).font_medium().text_color(if loud { WHITE } else { SOFT });
            ui.text(&c.text).text_color(if loud { SOFT } else { DIM }).w_fill().truncate().tooltip(&c.text);
            if let Some(track) = c.track {
                look::meter(ui, self.sound[track].filter(|(_, at)| at.elapsed() < Duration::from_secs(10)).map(|s| s.0));
            }
            if let Some(fix) = &c.fix {
                let button = ui.button(fix.label()).small();
                let button = if loud { button } else { button.ghost() };
                if button.clicked() {
                    *chosen = Some(fix.clone());
                }
            }
        });
        ui.separator();
    }

    fn report(&self, checks: &[Check]) -> String {
        let mut report = format!("Clipper v{}\n", update::VERSION);
        for c in checks {
            report += &format!("[{:?}] {}: {}\n", c.level, c.name, c.text);
        }
        for e in &self.failed_encoders {
            report += &format!("{}\n", t::encoder_failed(e));
        }
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        if home.is_empty() { report } else { report.replace(&home, "~") }
    }

    fn settings_ui(&mut self, ui: &mut Ui<'_>) {
        let list = |all: &[(String, String)], first: &str| {
            let mut out = vec![(String::new(), first.to_owned())];
            out.extend(all.iter().filter(|(_, id)| id != "default").map(|(name, id)| (id.clone(), name.clone())));
            out
        };
        let monitors = list(&self.monitors, t::main_screen());
        let microphones = list(&self.microphones, t::windows_default());
        let languages: Vec<(String, &str)> = [(String::new(), t::language_system())].into_iter().chain(lang::ALL.map(|l| (l.1.to_owned(), l.2))).collect();
        let stocks = Stock::ALL.map(|(stock, _)| (stock, stock.name()));
        let latest = self.latest_face();
        let mut autostart = self.panel.autostart;
        if let Some(path) = ui.file_dialog_result("folder").and_then(|p| p.first()) {
            self.panel.folder = path.display().to_string();
        }
        let (status, action) = update_status(&self.update);
        let loading = if let State::Loading(_, percent) = self.update { Some(percent) } else { None };
        let (mut install, mut check) = (false, false);
        let p = &mut self.panel;
        ui.scroll().fill().children(|ui| {
            ui.column().w_fill().gap(18).pr(4).children(|ui| {
                group(ui, t::clip(), |ui| {
                    setting(ui, true, t::hotkey(), t::hotkey_about(), |ui| {
                        ui.spacer();
                        // Past the room around the keys, which is seen only under the pointer.
                        ui.row().translate(4, 0).children(|ui| hotkey(ui, Hotkey::Clip, &mut p.draft.hotkey, &mut p.recording));
                    });
                    setting(ui, false, t::quick_hotkey(), t::quick_hotkey_about(), |ui| {
                        ui.spacer();
                        ui.row().translate(4, 0).children(|ui| hotkey(ui, Hotkey::Quick, &mut p.draft.quick_hotkey, &mut p.recording));
                    });
                    setting(ui, false, t::film(), t::film_about(), |ui| {
                        ui.spacer();
                        ui.row().translate(8, 0).children(|ui| {
                            ui.switch(&mut p.draft.film, "").aria_label(t::film());
                        });
                    });
                    setting(ui, false, t::boring(), t::boring_about(), |ui| {
                        ui.spacer();
                        ui.row().translate(8, 0).children(|ui| {
                            ui.switch(&mut p.draft.boring, "").aria_label(t::boring());
                        });
                    });
                    // Without film there is only the colour to choose.
                    let boring = p.draft.boring;
                    let name = if boring { t::color_pictures() } else { t::stock() };
                    setting(ui, false, name, if boring { t::stock_grey_about() } else { p.draft.stock().about() }, |ui| {
                        if boring {
                            ui.spacer();
                            let mut color = p.draft.color;
                            ui.row().translate(8, 0).children(|ui| {
                                ui.switch(&mut color, "").aria_label(name);
                            });
                            if color != p.draft.color {
                                p.draft.set_stock(if color { Stock::Color } else { Stock::Grey });
                            }
                            return;
                        }
                        // The latest clip on it, for the choice to be seen here.
                        if let Some(face) = &latest {
                            ui.image(face).size(57, 32).alt(t::clip_frame());
                        }
                        let mut stock = p.draft.stock();
                        ui.select(&mut stock, &stocks).w_fill();
                        if stock != p.draft.stock() {
                            p.draft.set_stock(stock);
                        }
                    });
                    setting(ui, false, t::discord_size(), t::discord_size_about(), |ui| {
                        let sizes = [20, 50, 100, 500].map(|n| (n, t::mb(n)));
                        choice(ui, t::discord_size(), &mut p.draft.discord_mb, &sizes.each_ref().map(|(n, name)| (*n, name.as_str())));
                    });
                    setting(ui, false, t::folder(), t::folder_about(), |ui| {
                        field(ui, &mut p.folder, &mut p.folder_selection, t::clip_folder(), None, false);
                        if ui.button(t::choose()).icon(IconName::FolderOpen).icon_only().tooltip(t::choose()).clicked() {
                            ui.show_file_dialog("folder", FileDialog::open_folder());
                        }
                    });
                    setting(ui, false, t::other_disks(), t::other_disks_about(), |ui| {
                        ui.spacer();
                        ui.row().translate(8, 0).children(|ui| {
                            ui.switch(&mut p.draft.other_disks, "").aria_label(t::other_disks());
                        });
                    });
                });
                group(ui, t::buffer(), |ui| {
                    setting(ui, true, t::buffer_length(), t::buffer_length_about(), |ui| {
                        amount(ui, &mut p.draft.buffer_secs, 30..=1800, 30, t::buffer_length(), |v| nlu::clock_text(v.into()));
                    });
                    let (usual, most) = p.draft.memory(&self.screens);
                    setting(ui, false, t::will_take(), &t::will_take_most(megabytes(most)), |ui| {
                        ui.spacer();
                        ui.text(format_args!("≈ {}", megabytes(usual))).font_semibold().tabular_nums(true);
                    });
                });
                group(ui, t::picture(), |ui| {
                    setting(ui, true, t::quality(), t::quality_about(), |ui| {
                        choice(ui, t::quality(), &mut p.draft.quality, &[(0, t::low()), (1, t::medium()), (2, t::high())]);
                    });
                    setting(ui, false, t::size(), "", |ui| {
                        choice(ui, t::size(), &mut p.draft.height, &[(720, "720p"), (1080, "1080p"), (1440, "1440p")]);
                    });
                    setting(ui, false, t::fps(), "", |ui| {
                        choice(ui, t::fps(), &mut p.draft.fps, &[(30, "30"), (60, "60")]);
                    });
                    setting(ui, false, t::codec(), t::codec_about(), |ui| {
                        choice(ui, t::codec(), &mut p.draft.codec, &[("av1".to_owned(), t::codec_small()), ("hevc".to_owned(), "HEVC"), ("h264".to_owned(), "H.264")]);
                    });
                });
                group(ui, t::sources(), |ui| {
                    setting(ui, true, t::screen(), t::screen_about(), |ui| {
                        ui.select(&mut p.draft.monitor, &monitors).w_fill();
                    });
                    setting(ui, false, t::screen_away(), t::screen_away_about(), |ui| {
                        ui.spacer();
                        ui.row().translate(8, 0).children(|ui| {
                            ui.switch(&mut p.draft.screen_away, "").aria_label(t::screen_away());
                        });
                    });
                    setting(ui, false, t::microphone(), t::microphone_about(), |ui| {
                        ui.select(&mut p.draft.microphone, &microphones).w_fill();
                    });
                });
                group(ui, t::system(), |ui| {
                    setting(ui, true, t::language(), t::language_about(), |ui| {
                        ui.select(&mut p.draft.lang, &languages).w_fill();
                    });
                    setting(ui, false, t::with_windows(), t::at_once(), |ui| {
                        ui.spacer();
                        // Past the room it keeps for a label.
                        let switch = |ui: &mut Ui<'_>| ui.switch(&mut autostart, "").aria_label(t::with_windows()).changed();
                        if ui.row().translate(8, 0).children(switch) {
                            p.error = system::set_autostart(autostart).err();
                            p.autostart = system::autostart();
                        }
                    });
                    setting(ui, false, t::updates(), &status, |ui| {
                        match loading {
                            Some(percent) => look::progress(ui, percent, t::updates()),
                            None => _ = ui.spacer(),
                        }
                        // A build without a key has nothing to check with.
                        if !update::able() && !cfg!(test) {
                            return;
                        }
                        let name = match action {
                            Action::Install => t::install_update(),
                            Action::Page => t::update_page(),
                            Action::Check | Action::Wait => t::check_updates(),
                        };
                        if ui.button(name).disabled(action == Action::Wait).clicked() {
                            match action {
                                Action::Install => install = true,
                                Action::Page => update::open_page(),
                                Action::Check | Action::Wait => check = true,
                            }
                        }
                        ui.row().translate(8, 0).children(|ui| {
                            ui.switch(&mut p.draft.updates, "").aria_label(t::updates());
                        });
                    });
                });
            });
        });
        if install {
            self.install();
        }
        if check {
            self.check_update();
        }
        self.panel.draft.folder = PathBuf::from(self.panel.folder.trim());
        let old = self.config();
        let changed = (self.panel.draft != old).then(|| self.panel.draft.needs_restart(&old));
        look::unfold(ui, "changed", changed, (12.0, BLACK), |ui, clears| self.changed_ui(ui, *clears));
    }

    /// What to do with changed settings. It is still seen for a moment after that is done.
    fn changed_ui(&mut self, ui: &mut Ui<'_>, clears: bool) {
        // As wide as the cards, which leave room for the scroll bar.
        ui.row().w_fill().mr(4).p(8).pl(14).gap(8).items_center().bg(SURFACE).border(1, LINE).rounded(14).children(|ui| {
            ui.text(if clears { t::will_restart() } else { t::changed() }).text_color(SOFT).w_fill().truncate();
            if ui.button(t::revert()).ghost().clicked() {
                self.open_settings();
            }
            if ui.button(t::apply()).primary().disabled(self.panel.folder.trim().is_empty()).clicked() && self.panel.draft != self.config() {
                let result = self.apply(self.panel.draft.clone());
                self.panel.error = result.err().or_else(|| self.hotkey_error.clone()).or_else(|| self.quick_error.clone());
                self.panel.looked = None;
            }
        });
    }
}

/// What the button beside the updates does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Check,
    Wait,
    Install,
    Page,
}

fn update_status(state: &State) -> (String, Action) {
    match state {
        State::Unknown => (t::version(update::VERSION), Action::Check),
        State::Checking => (t::version_checking().to_owned(), Action::Wait),
        State::Latest => (t::version_latest(update::VERSION), Action::Check),
        State::Loading(v, percent) => (t::version_loading(v, percent), Action::Wait),
        State::Ready(v) => (t::version_ready(v), Action::Install),
        State::Failed(v) => (t::version_failed(v), Action::Check),
        State::Locked(v) => (t::version_locked(v), Action::Page),
        State::Error(e) => (t::version_error(e), Action::Check),
    }
}

fn count(checks: &[Check], level: Level) -> usize {
    checks.iter().filter(|c| c.level == level).count()
}

fn section(ui: &mut Ui<'_>, name: &str) {
    ui.row().w_fill().h(32).children(|ui| {
        ui.text(name).text_size(15).font_semibold();
    });
    ui.separator();
}

/// Settings that belong together, on a card under their name.
fn group(ui: &mut Ui<'_>, name: &str, rows: impl FnOnce(&mut Ui<'_>)) {
    ui.key(name, |ui| {
        ui.column().w_fill().gap(8).children(|ui| {
            ui.text(name).text_size(15).font_semibold();
            ui.column().w_fill().px(14).bg(SURFACE).border(1, LINE).rounded(14).children(rows);
        });
    });
}

/// A setting: what it is on the left, its control on the right.
fn setting(ui: &mut Ui<'_>, first: bool, name: &str, about: &str, control: impl FnOnce(&mut Ui<'_>)) {
    ui.key(name, |ui| {
        if !first {
            ui.separator();
        }
        ui.row().w_fill().min_h(46).py(5).gap(16).items_center().children(|ui| {
            ui.column().w_fill().gap(3).children(|ui| {
                ui.text(name).font_medium();
                if !about.is_empty() {
                    ui.text(about).text_sm().line_height(look::SMALL_LINE).muted();
                }
            });
            ui.row().w(320).gap(8).items_center().children(control);
        });
    });
}

fn megabytes(mb: u32) -> String {
    if mb < 1024 { t::mb(mb) } else { t::gb(f64::from(mb) / 1024.0) }
}

/// A framed text input whose selection has round corners.
pub fn field(ui: &mut Ui<'_>, text: &mut String, selection: &mut Selection, name: &str, icon: Option<IconName>, focus: bool) -> Response {
    let frame = ui.row().w_fill().h(32).px(12).gap(8).items_center().bg(SURFACE).border(1, look::PICKED).rounded(9);
    frame.focus_within(|s| s.border(1, DIM)).children(|ui| {
        if let Some(icon) = icon {
            ui.canvas(16, 16).paint(|p| p.icon(icon, cpui::Rect::new(0.0, 0.0, 16.0, 16.0), DIM));
        }
        let input = glow::over(ui, selection, text, |_, _, _| {}, |ui, text| {
            let input = ui.text_input(text).unframed().w_fill().placeholder(name).aria_label(name);
            if focus { input.autofocus().response() } else { input.response() }
        });
        if icon.is_some() && !text.is_empty() && ui.button(t::clear()).icon(IconName::Close).icon_only().small().ghost().tooltip(t::clear()).clicked() {
            text.clear();
        }
        input
    })
}

/// A slider with its value written out beside it.
fn amount(ui: &mut Ui<'_>, value: &mut u32, range: RangeInclusive<u32>, step: u32, name: &str, text: impl Fn(u32) -> String) {
    ui.slider(value, range).step(step).w_fill().aria_label(name);
    ui.row().w(64).children(|ui| {
        ui.spacer();
        ui.text(text(*value)).font_semibold().tabular_nums(true);
    });
}

/// A few choices side by side.
fn choice<V: PartialEq + Clone>(ui: &mut Ui<'_>, name: &str, value: &mut V, all: &[(V, &str)]) {
    let mut theme = ui.theme();
    (theme.muted, theme.surface) = (look::BLACK, look::PICKED);
    ui.with_theme(theme, |ui| {
        ui.segmented(value).w_fill().aria_label(name).children(|s| {
            for (v, text) in all {
                s.item(v.clone(), text);
            }
        });
    });
}

/// The keys of a hotkey as they are shown: `alt-f8` is Alt and F8.
pub fn key_names(hotkey: &str) -> impl Iterator<Item = String> {
    hotkey.split(['-', '+']).map(|key| {
        let mut letters = key.chars();
        letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default()
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hotkey {
    Clip,
    /// Saves at once, and can be turned off.
    Quick,
}

/// The hotkey as keycaps. Pressed, it takes the next combination typed.
fn hotkey(ui: &mut Ui<'_>, which: Hotkey, value: &mut String, recording: &mut Option<Hotkey>) {
    let now = *recording == Some(which);
    if now {
        if ui.take_key(Key::Escape) {
            *recording = None;
        } else if which == Hotkey::Quick && ui.take_key(Key::Backspace) {
            value.clear();
            *recording = None;
        } else if let Some(typed) = combinations().find(|c| Shortcut::parse(c).is_some_and(|s| ui.shortcut_pressed(s))) {
            *value = typed;
            *recording = None;
        }
    }
    let now = *recording == Some(which);
    let label = match which {
        _ if !now => t::change_hotkey(),
        Hotkey::Clip => t::press_keys(),
        Hotkey::Quick => t::press_keys_or_off(),
    };
    let (_, pressed) = ui.row().h(36).px(4).gap(4).items_center().rounded(10).hover(|s| s.bg(RAISED)).children_with_response(|ui| {
        if now {
            ui.row().h(28).px(12).items_center().bg(WHITE).rounded(8).children(|ui| {
                ui.text(label).text_sm().font_medium().text_color(look::BLACK);
            });
            return;
        }
        if value.is_empty() {
            ui.text(t::hotkey_off()).text_color(SOFT);
            return;
        }
        for name in key_names(value) {
            ui.row().h(28).min_w(32).px(10).items_center().justify_center().bg(look::PICKED).border(1, look::STRONG).rounded(8).children(|ui| {
                ui.text(name).font_semibold();
            });
        }
    });
    ui.tooltip_with(&pressed, label);
    if pressed.clicked() {
        *recording = (!now).then_some(which);
    }
}

/// Every combination that makes sense for a hotkey: plain function keys, and letters and digits
/// only with a key that keeps them from being typed.
fn combinations() -> impl Iterator<Item = String> {
    let keys = (1..=12).map(|n| format!("f{n}")).chain(('a'..='z').chain('0'..='9').map(String::from));
    keys.flat_map(|key| {
        let function = key.len() > 1;
        ["", "shift-", "alt-", "ctrl-", "ctrl-shift-", "alt-shift-", "ctrl-alt-", "ctrl-alt-shift-"]
            .into_iter()
            .skip(if function { 0 } else { 2 })
            .map(move |mods| format!("{mods}{key}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Clip;
    use crate::film;
    use crate::menu::Menu;

    #[test]
    fn every_combination_is_a_shortcut() {
        assert!(combinations().all(|c| Shortcut::parse(&c).is_some()));
        assert!(combinations().any(|c| c == "alt-f8") && !combinations().any(|c| c == "a" || c == "shift-a"));
    }

    #[test]
    fn the_quick_hotkey_is_changed_and_turned_off() {
        struct Host(Clipper);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.panel_ui(ui);
            }
        }
        use cpui_test::Role;
        let mut app = Clipper::new(None, true);
        app.open_settings();
        let mut h = cpui_test::Harness::with(cpui_test::Setup::new().size(760.0, 1500.0), Host(app));
        // Both begin with the same words, and only this one is recorded.
        let press = |h: &mut cpui_test::Harness<Host>, key: cpui::KeyCode| {
            let at = h.all(Role::Label).into_iter().filter(|e| e.name() == Some("F8")).nth(1).unwrap().rect();
            h.click_at((at.x + 4.0, at.y + 4.0));
            assert_eq!(h.app.0.panel.recording, Some(Hotkey::Quick));
            match key {
                cpui::KeyCode::Named(k) => h.key(k),
                _ => h.shortcut(Shortcut::parse("alt-shift-f8").unwrap()),
            };
        };
        press(&mut h, cpui::KeyCode::Char('x'));
        assert_eq!((h.app.0.panel.draft.quick_hotkey.as_str(), h.app.0.panel.draft.hotkey.as_str()), ("alt-shift-f8", "alt-f8"));
        press(&mut h, cpui::KeyCode::Named(Key::Backspace));
        assert!(h.app.0.panel.draft.quick_hotkey.is_empty() && h.app.0.panel.recording.is_none());
    }

    #[test]
    fn a_boring_clipper_has_no_film() {
        struct Host(Clipper);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.panel_ui(ui);
            }
        }
        use cpui_test::Role;
        let mut app = Clipper::new(None, true);
        app.config.lock().unwrap().set_stock(Stock::Sepia);
        app.clips = vec![Clip { path: "a.mp4".into(), secs: 60.0, ..Clip::default() }];
        app.open_settings();
        app.panel.page = Page::Settings;
        let mut h = cpui_test::Harness::with(cpui_test::Setup::new().size(760.0, 1600.0), Host(app));
        h.frame();
        assert!(h.find(Role::Switch, "Кадры в цвете").is_none());
        h.click(Role::Switch, "Скучный режим");
        // The film that was chosen is still known.
        assert_eq!((h.app.0.panel.draft.boring, h.app.0.panel.draft.stock(), h.app.0.panel.draft.stock.as_str()), (true, Stock::Grey, "sepia"));
        h.click(Role::Switch, "Кадры в цвете");
        assert_eq!(h.app.0.panel.draft.stock(), Stock::Color);

        for boring in [false, true] {
            h.app.0.config.lock().unwrap().boring = boring;
            h.app.0.panel.page = Page::Stats;
            h.frame();
            h.frame();
            assert_eq!(h.find(Role::Label, "плёнки").is_none(), boring);
            assert!(h.find(Role::Label, "на диске").is_some());
        }
    }

    #[test]
    fn a_version_being_downloaded_has_a_bar() {
        struct Host(Clipper);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.panel_ui(ui);
            }
        }
        use cpui_test::Role;
        let mut app = Clipper::new(None, true);
        app.open_settings();
        app.update = State::Loading(9, 43);
        let mut h = cpui_test::Harness::with(cpui_test::Setup::new().size(760.0, 1500.0), Host(app));
        h.frame();
        assert!(h.find(Role::ProgressIndicator, "Обновления").is_some());
        h.app.0.update = State::Ready(9);
        h.frame();
        assert!(h.find(Role::ProgressIndicator, "Обновления").is_none());
    }

    #[test]
    fn a_page_is_never_lighter_on_its_way_than_when_it_is_there() {
        struct Host(Clipper);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.panel_ui(ui);
            }
        }
        let mut app = Clipper::new(None, true);
        app.panel.page = Page::Stats;
        let mut target = cpui::Offscreen::with_fonts(760.0, 720.0, 1.0, &look::fonts()).unwrap();
        let mut ctx = cpui::Context::new(look::theme());
        let mut host = Host(app);
        ctx.frame(&mut target, &mut host);
        host.0.panel.page = Page::Settings;
        // Of a card, where nothing is written.
        let mut way = Vec::new();
        for _ in 0..40 {
            ctx.frame(&mut target, &mut host);
            let s = target.snapshot();
            way.push(s.pixels[104 * s.width as usize + 440].to_le_bytes()[1]);
            std::thread::sleep(Duration::from_millis(12));
        }
        assert!(way.is_sorted() && way[0] < way[39] && way[39] == 0x14, "{way:?}");
    }

    #[test]
    fn an_error_is_shown_until_it_is_closed() {
        struct Host(Clipper);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.panel_ui(ui);
            }
        }
        use cpui_test::Role;
        let mut app = Clipper::new(None, true);
        app.panel.page = Page::Clips;
        app.panel.error = Some("Не вышло".into());
        let mut h = cpui_test::Harness::with(cpui_test::Setup::new().size(760.0, 720.0), Host(app));
        h.settle();
        // The window has a button of this name too, above it.
        let y = h.get(Role::Label, "Не вышло").rect().y;
        let close = h.all(Role::Button).into_iter().find(|b| b.name() == Some("Закрыть") && b.rect().y > y - 20.0).unwrap().rect();
        h.click_at((close.x + close.w / 2.0, close.y + close.h / 2.0));
        h.settle();
        assert!(h.app.0.panel.error.is_none() && h.find(Role::Label, "Не вышло").is_none());
    }

    /// Draws every screen with the system's fonts into the folder `OUT`, as raw BGRA:
    /// `OUT=folder cargo test pictures -- --ignored`. `TAG=de` draws them in another language,
    /// `STOCK=sepia` with pictures on that film, `BORING=1` without anything of a film.
    #[test]
    #[ignore]
    fn pictures() {
        use crate::popup::{self, Popup};
        use crate::recorder::{Segment, Status};
        const MARGIN_LEFT: f32 = 40.0;
        let out = PathBuf::from(std::env::var("OUT").unwrap());
        let tag = std::env::var("TAG").unwrap_or_default();
        let stock = crate::stock::tests::asked();
        look::be_boring(std::env::var("BORING").is_ok());
        lang::choose(&tag);
        enum Screen {
            Popup(Popup),
            Toast(String, Level),
            Menu(Menu),
            Panel(Box<Clipper>),
        }
        impl cpui::App for Screen {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                match self {
                    Screen::Popup(p) => drop(p.show(ui)),
                    Screen::Toast(text, level) => popup::toast(ui, text, *level),
                    Screen::Menu(m) => _ = m.show(ui),
                    Screen::Panel(app) => app.panel_ui(ui),
                }
            }
        }
        /// With the dialog of trimming open.
        struct Opened(Screen);
        impl cpui::App for Opened {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                if !ui.is_dialog_open("trim") {
                    ui.open_dialog("trim");
                }
                self.0.ui(ui);
            }
        }
        let draw = |name: &str, size: (f32, f32), screen: &mut Screen| {
            let mut target = cpui::Offscreen::with_fonts(size.0, size.1, 1.5, &look::fonts()).unwrap();
            if !matches!(screen, Screen::Panel(_)) {
                target = target.transparent(true);
            }
            // The pages as they are once all is in its place.
            let motion = if matches!(screen, Screen::Panel(_)) { 0.0 } else { look::theme().motion };
            let mut ctx = cpui::Context::new(cpui::Theme { motion, ..look::theme() });
            for _ in 0..4 {
                ctx.frame(&mut target, screen);
                if matches!(screen, Screen::Popup(_) | Screen::Menu(_)) {
                    std::thread::sleep(Duration::from_millis(60));
                }
            }
            let s = target.snapshot();
            let bytes: Vec<u8> = s.pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
            std::fs::write(out.join(format!("{name}-{}x{}.bgra", s.width, s.height)), bytes).unwrap();
        };
        let seg = |name: &str, from, to| Segment { name: name.into(), from, to };
        let timeline = vec![seg("Desktop", 300.0, 130.0), seg("Lethal Company", 130.0, 0.0)];
        let mut p = Popup::new(1, "Lethal Company".into(), 300.0, [0, 0, 1920, 1080], true, stock);
        p.marked = Some((300.0, timeline.clone()));
        p.tags = vec!["смешное".into()];
        let frames: Vec<film::Frame> = (0..26).map(|i| film::tests::scene(f64::from(i) * 12.0)).collect();
        p.set_frames(frames.clone());
        // The light on what was understood, from the moment it is typed.
        let mut target = cpui::Offscreen::with_fonts(p.size().0, p.size().1, 1.5, &look::fonts()).unwrap().transparent(true);
        let mut ctx = cpui::Context::new(look::theme());
        let mut screen = Screen::Popup(p);
        let mut take = |name: &str, frames: usize, act: &dyn Fn(&mut Popup, &mut cpui::Context)| {
            if let Screen::Popup(p) = &mut screen {
                act(p, &mut ctx);
            }
            for i in 0..frames {
                ctx.frame(&mut target, &mut screen);
                let s = target.snapshot();
                let bytes: Vec<u8> = s.pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
                std::fs::write(out.join(format!("film-{name}{i:02}-{}x{}.bgra", s.width, s.height)), bytes).unwrap();
                std::thread::sleep(Duration::from_millis(16));
            }
        };
        let typed = |text: &'static str| move |_: &mut Popup, ctx: &mut cpui::Context| ctx.input.text.push_str(text);
        take("a", 14, &|_, _| {});
        take("b", 30, &typed("Клатч 1в4 последние 3 минуты"));
        take("c", 30, &typed(" #см"));
        take("d", 30, &|_, ctx| ctx.input.push_key(Key::Tab));
        take("e", 30, &|_, ctx| ctx.input.push_key(Key::Down));
        // Dragged from where the start is to the middle.
        take("h", 24, &|_, ctx| {
            ctx.input.pointer = Some((popup::BESIDE + 325.0, popup::OVER + 130.0));
            (ctx.input.pressed, ctx.input.down) = (true, true);
        });
        take("i", 30, &|_, ctx| {
            ctx.input.pressed = false;
            ctx.input.pointer = Some((popup::BESIDE + 450.0, popup::OVER + 130.0));
        });
        take("j", 14, &|_, ctx| (ctx.input.released, ctx.input.down) = (true, false));
        take("k", 8, &|_, ctx| ctx.input.pointer = Some((popup::BESIDE + MARGIN_LEFT + 170.0 / 300.0 * 640.0, popup::OVER + 130.0)));
        take("f", 24, &|p, _| p.leave());
        take("g", 20, &|p, _| p.finish("Сохранено · 2:46 · 84.2 МБ".into(), Level::Good));
        take("l", 40, &|p, _| p.finish(t::not_saved(t::mark_gone()), Level::Bad));
        let mut p = Popup::new(1, "Lethal Company".into(), 300.0, [0, 0, 1920, 1080], false, stock);
        p.marked = Some((300.0, timeline.clone()));
        p.set_frames(frames.clone());
        draw("plain", p.size(), &mut Screen::Popup(p));
        for (name, keys) in [("tray", "Alt+F8"), ("tray-wide", "Ctrl+Alt+Shift+F12"), ("tray-bare", "")] {
            let menu = Menu::new(1, (0, 0), keys.into(), (name == "tray-wide").then_some(2));
            draw(name, menu.options().size, &mut Screen::Menu(menu.example()));
        }
        draw("toast", popup::TOAST, &mut Screen::Toast(t::saved("3:01", 84.2), Level::Good));
        draw("toast-shrunk", popup::TOAST, &mut Screen::Toast(t::shrunk(18.7, 720), Level::Good));
        draw("toast-bad", popup::TOAST, &mut Screen::Toast(t::not_saved(t::not_running()), Level::Bad));
        draw("toast-elsewhere", popup::TOAST, &mut Screen::Toast(t::saved_full(r"D:\Clipper", "2:46"), Level::Warning));
        draw("toast-closing", popup::TOAST, &mut Screen::Toast(t::closing().into(), Level::Waiting));
        draw("toast-gone", popup::TOAST, &mut Screen::Toast(t::not_saved(t::mark_gone()), Level::Bad));
        draw("toast-list", popup::TOAST, &mut Screen::Toast(t::not_listed(std::io::Error::from_raw_os_error(5)), Level::Bad));

        let mut app = Clipper::new(None, true);
        lang::choose(&tag);
        (app.hotkey_error, app.quick_error) = (None, None);
        app.update = State::Ready(2);
        app.config.lock().unwrap().set_stock(stock);
        app.config.lock().unwrap().boring = look::boring();
        app.status = Some(Status {
            timeline, secs: 300.0, bytes: 90 << 20, encoder: "obs_nvenc_hevc_tex".into(), mode: "game".into(), bright: Some(200), active: true, ram: 290 << 20, ..Status::default()
        });
        app.sound = [Some((-12.0, Instant::now())), Some((-18.0, Instant::now())), None, Some((-30.0, Instant::now()))];
        let clip = |title: &str, tags: &[&str], sources: &[&str], secs| Clip {
            path: PathBuf::new(), title: title.into(), tags: tags.iter().map(|t| t.to_string()).collect(), sources: sources.iter().map(|t| t.to_string()).collect(),
            secs, bytes: 84 << 20, time: "2026-12-25 22-30-15".into(), ..Clip::default()
        };
        app.clips = vec![clip("", &[], &["Roblox"], 30.0), clip("Упал в яму", &["fail"], &["Lethal Company"], 45.0), clip("Клатч 1в4", &["ace", "смешное"], &["Desktop", "Lethal Company"], 181.0)];
        let mut screen = Screen::Panel(Box::new(app));
        if let Screen::Panel(app) = &mut screen {
            // Two with a picture, one without.
            for (i, c) in app.clips.iter_mut().enumerate() {
                c.path = PathBuf::from(format!("2026-12-25 22-30-15 The last one of the team against four {i}.mp4"));
                let face = film::large(&frames, i * 5, stock).filter(|_| i > 0);
                app.library.faces.insert(c.path.clone(), face);
            }
        }
        for page in [Page::Doctor, Page::Clips, Page::Stats, Page::Settings] {
            if let Screen::Panel(app) = &mut screen {
                app.panel.page = page;
                app.panel.draft = app.config();
                app.panel.draft.quality = 2;
            }
            if page == Page::Clips {
                if let Screen::Panel(app) = &mut screen {
                    app.library.pick_example();
                }
                draw("picked", (760.0, 720.0), &mut screen);
                if let Screen::Panel(app) = &mut screen {
                    app.rest();
                    app.shrink = Some(crate::shrink::Shrink::example(1, "Клатч 1в4", 43));
                }
                draw("shrink", (760.0, 720.0), &mut screen);
                if let Screen::Panel(app) = &mut screen {
                    app.shrink = None;
                }
                if let Screen::Panel(app) = &mut screen {
                    app.library.in_bin = true;
                    let binned = app.clips.iter().map(|c| crate::bin::tests::example(&c.path)).collect();
                    app.library.binned = std::sync::Arc::new(std::sync::Mutex::new(Some(binned)));
                }
                draw("bin", (760.0, 720.0), &mut screen);
                if let Screen::Panel(app) = &mut screen {
                    app.rest();
                }
                // With clips that wait to be sorted.
                let mut sorted = Vec::new();
                if let Screen::Panel(app) = &mut screen {
                    sorted = app.clips.clone();
                    for i in 0..5 {
                        let c = Clip { path: PathBuf::from(format!("inbox {i}.mp4")), title: String::new(), tags: vec![crate::clips::INBOX.into()], ..sorted[1].clone() };
                        app.library.faces.insert(c.path.clone(), film::large(&frames, i * 4, stock));
                        app.clips.push(c);
                    }
                }
                draw("inbox", (760.0, 720.0), &mut screen);
                if let Screen::Panel(app) = &mut screen {
                    app.config.lock().unwrap().grid = true;
                }
                draw("grid", (760.0, 900.0), &mut screen);
                draw("grid-narrow", (600.0, 720.0), &mut screen);
                if let Screen::Panel(app) = &mut screen {
                    app.library.unfold_example();
                }
                draw("grid-open", (760.0, 900.0), &mut screen);
                if let Screen::Panel(app) = &mut screen {
                    app.config.lock().unwrap().grid = false;
                    app.library.fold();
                }
                if let Screen::Panel(app) = &mut screen {
                    app.clips = sorted;
                }
                // Its menu, the tags in that, and the dialog.
                let mut target = cpui::Offscreen::with_fonts(760.0, 720.0, 1.5, &look::fonts()).unwrap();
                let mut ctx = cpui::Context::new(look::theme());
                let mut step = |name: &str, at: Option<(f32, f32)>, press: bool| {
                    ctx.input.pointer = at.or(ctx.input.pointer);
                    for down in [press, false] {
                        (ctx.input.pressed, ctx.input.released, ctx.input.down) = (down, press && !down, down);
                        ctx.frame(&mut target, &mut screen);
                    }
                    for _ in 0..12 {
                        (ctx.input.pressed, ctx.input.released) = (false, false);
                        ctx.frame(&mut target, &mut screen);
                        std::thread::sleep(Duration::from_millis(30));
                    }
                    let s = target.snapshot();
                    let bytes: Vec<u8> = s.pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
                    std::fs::write(out.join(format!("menu-{name}-{}x{}.bgra", s.width, s.height)), bytes).unwrap();
                };
                step("0", None, false);
                step("open", Some((400.0, 244.0)), true);
                step("shut", None, true);
                step("1", Some((714.0, 128.0)), true);
                step("2", Some((620.0, 370.0)), false);
                step("3", Some((620.0, 314.0)), true);
                // Trimming, with pictures and without.
                for (name, frames, end) in [("trim", &frames[..13], false), ("trim-end", &frames[..13], true), ("trim-bare", &[], false)] {
                    if let Screen::Panel(app) = &mut screen {
                        app.library.trim = Some(crate::trim::tests::example(frames.to_vec(), end, stock));
                    }
                    let mut target = cpui::Offscreen::with_fonts(760.0, 720.0, 1.5, &look::fonts()).unwrap();
                    let mut ctx = cpui::Context::new(look::theme());
                    let mut opened = Opened(std::mem::replace(&mut screen, Screen::Toast(String::new(), Level::Good)));
                    for _ in 0..12 {
                        ctx.frame(&mut target, &mut opened);
                        std::thread::sleep(Duration::from_millis(30));
                    }
                    screen = opened.0;
                    let s = target.snapshot();
                    let bytes: Vec<u8> = s.pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
                    std::fs::write(out.join(format!("{name}-{}x{}.bgra", s.width, s.height)), bytes).unwrap();
                }
                if let Screen::Panel(app) = &mut screen {
                    app.library.trim = None;
                }
            }
            draw(&format!("{page:?}"), (760.0, if page == Page::Settings { 1500.0 } else { 720.0 }), &mut screen);
            draw(&format!("{page:?}-narrow"), (600.0, 720.0), &mut screen);
        }
    }
}
