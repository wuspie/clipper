//! The clips: their list, what can be done with them and with their tags, and what they add up to.
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpui::{Align, Bitmap, IconName, Key, Rect, Response, Style, Ui};

use crate::{Clipper, Message};
use crate::config::{self, Clip, Config};
use crate::frames::Making;
use crate::glow::Selection;
use crate::look::{self, DIM, LINE, RAISED, SOFT, SURFACE, WHITE};
use crate::panel::{Page, field};
use crate::reel::{self, Reel};
use crate::stock::Stock;
use crate::text as t;
use crate::trim::Trim;
use crate::bin::{self, Binned};
use crate::{film, nlu, system};

/// The tag of clips saved at once, which wait for a name or another tag. The same in every
/// language, or a change of the language would part them.
pub const INBOX: &str = "inbox";

/// How many of them are shown over the list until all are asked for, so that it stays in sight. In
/// the grid it is one line.
const WAITING: usize = 3;

/// What is being typed in a dialog.
#[derive(Default)]
struct Typing {
    text: String,
    selection: Selection,
}

#[derive(Default)]
pub struct Library {
    query: Typing,
    /// Whether all clips of the inbox are shown.
    all_waiting: bool,
    /// Pictures of the clips shown lately.
    pub faces: HashMap<PathBuf, Option<Bitmap>>,
    /// Clips whose files are gone. They stay in the list on the disk: a file taken back out of the
    /// recycle bin brings its clip back.
    missing: Arc<Mutex<HashSet<PathBuf>>>,
    /// Clips that were found in the folder of the settings, with where they were before.
    moved: Arc<Mutex<Vec<(PathBuf, PathBuf)>>>,
    /// What went wrong away from the window.
    trouble: Arc<Mutex<Option<String>>>,
    /// A look at the files, or the removal of one, is going on.
    busy: Arc<AtomicBool>,
    looked: Option<Instant>,
    /// Whether the clips in the recycle bin are shown instead, and those found there.
    pub in_bin: bool,
    pub binned: Arc<Mutex<Option<Vec<Binned>>>>,
    /// The clip being renamed, and the tag.
    clip: Option<(PathBuf, Typing)>,
    tag: Option<(String, Typing)>,
    /// The tag to take off all clips, once that is confirmed.
    drop: Option<String>,
    /// Clips to do something with at once, and the one a range starts from.
    picked: HashSet<PathBuf>,
    anchor: Option<PathBuf>,
    /// Tags being typed for them.
    adding: Option<Typing>,
    /// Ctrl and Shift, which a test cannot hold.
    #[cfg(test)]
    held: (bool, bool),
    /// The clip that is unfolded, and those that are still folding.
    open: Vec<Open>,
    /// Faces on their way out of the files.
    making: Vec<Making>,
    /// Faces of older versions that were seen and lack what should be shown, and are to be made anew;
    /// and those that this was begun for, as it may fail.
    old: Vec<PathBuf>,
    tried: HashSet<PathBuf>,
    reel: Reel,
    /// The clip being trimmed.
    pub trim: Option<Trim>,
}

/// The picture of a clip that is unfolded.
const LARGE: (f32, f32) = (336.0, 189.0);

/// A clip that shows all that is known of it.
struct Open {
    path: PathBuf,
    /// Whether it is to stay so; otherwise it folds and is forgotten.
    stays: bool,
    /// How far it is unfolded, from 0 to 1, and how high its details are.
    turn: f32,
    tall: f32,
    large: Option<Bitmap>,
}

/// Something chosen in the list or a menu.
#[derive(Debug, PartialEq)]
enum Act {
    /// Shows all that is known of a clip, or no more.
    Unfold(PathBuf),
    /// Shows all clips of the inbox, or only the last ones.
    Waiting(bool),
    Open(PathBuf),
    Show(PathBuf),
    Copy(PathBuf),
    /// Puts a small copy on the clipboard.
    Shrink(PathBuf),
    Edit(PathBuf, bool),
    Trim(PathBuf),
    /// Adds a clip to those selected, or takes it out.
    Pick(PathBuf),
    /// Takes a tag off if all of them have it, and gives it to all otherwise.
    Toggle(Vec<PathBuf>, String),
    /// Asks for tags to give to those selected.
    AddTags,
    Delete(Vec<PathBuf>),
    Find(String),
    RenameTag(String),
    DropTag(String),
}

/// Whether the file is no longer there, as opposed to out of reach with the disk it is on.
fn gone(path: &Path) -> bool {
    let missing = std::fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    missing && path.ancestors().last().is_some_and(Path::exists)
}

/// Where the clips went that are not in their places: those that lie in `folder` as they did in the
/// one before, under the same game and name and as large.
fn moved(clips: &[(PathBuf, u64)], folder: &Path) -> Vec<(PathBuf, PathBuf)> {
    let mut taken: HashSet<PathBuf> = clips.iter().map(|c| c.0.clone()).collect();
    let mut found = Vec::new();
    for (path, bytes) in clips.iter().filter(|c| !c.0.exists()) {
        let (Some(name), Some(game)) = (path.file_name(), path.parent().and_then(Path::file_name)) else { continue };
        let new = folder.join(game).join(name);
        if std::fs::metadata(&new).is_ok_and(|m| m.is_file() && m.len() == *bytes) && taken.insert(new.clone()) {
            found.push((path.clone(), new));
        }
    }
    found
}

fn matches(clip: &Clip, query: &str) -> bool {
    if query.trim().is_empty() {
        return true;
    }
    let all = format!("{} {} #{}", clip.title, clip.sources.join(" "), clip.tags.join(" #")).to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| all.contains(w))
}

/// A row of the list.
#[derive(Clone, Copy)]
enum Row<'a> {
    /// The name of a section, and how many clips are in it.
    Head(&'a str, usize),
    /// `waits` in the inbox.
    Clip { clip: &'a Clip, waits: bool },
    /// Shows this many more clips of the inbox, or only the last ones again if 0.
    More(usize),
}

/// The list of `clips`: those of the inbox first, only the last `few` unless `all`, and then the
/// others. What is searched for is not divided, nor is a list without an inbox.
fn rows<'a>(clips: Vec<&'a Clip>, searched: bool, all: bool, few: usize) -> Vec<Row<'a>> {
    let (waiting, others): (Vec<&Clip>, Vec<&Clip>) = clips.into_iter().partition(|c| !searched && c.tags.iter().any(|t| t == INBOX));
    let row = |waits| move |clip| Row::Clip { clip, waits };
    if waiting.is_empty() {
        return others.into_iter().map(row(false)).collect();
    }
    let shown = if all { waiting.len() } else { waiting.len().min(few) };
    let mut rows = vec![Row::Head(INBOX, waiting.len())];
    rows.extend(waiting[..shown].iter().copied().map(row(true)));
    if waiting.len() > few {
        rows.push(Row::More(waiting.len() - shown));
    }
    if !others.is_empty() {
        rows.push(Row::Head(t::clips(), others.len()));
        rows.extend(others.into_iter().map(row(false)));
    }
    rows
}

/// Which of `rows` are beside each other, `columns` clips at most.
fn lines(rows: &[Row<'_>], columns: usize) -> Vec<Range<usize>> {
    let mut lines: Vec<Range<usize>> = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let clip = |i: usize| matches!(rows[i], Row::Clip { .. });
        match lines.last_mut() {
            Some(line) if matches!(row, Row::Clip { .. }) && clip(line.start) && line.len() < columns => line.end = i + 1,
            _ => lines.push(i..i + 1),
        }
    }
    lines
}

/// The game a clip is of: the last in it, or else whatever there was.
fn game(clip: &Clip) -> &str {
    clip.sources.iter().rfind(|s| *s != "Desktop").or(clip.sources.last()).map_or("Desktop", String::as_str)
}

/// `Клатч #ace` as the title and the tags.
fn split(text: &str) -> (String, Vec<String>) {
    let (mut title, mut tags) = (text.to_owned(), Vec::<String>::new());
    loop {
        // A tag written twice is only found once at a time.
        let found = nlu::parse(&title).tags;
        if found.is_empty() {
            break;
        }
        for (_, range) in found.iter().rev() {
            title.replace_range(range.clone(), " ");
        }
        for (tag, _) in found {
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
    }
    (title.split_whitespace().collect::<Vec<_>>().join(" "), tags)
}

/// Where a file named `name` can be put beside `clip`: numbered while the place is taken, unless
/// `mine` says it is by the clip itself.
pub fn free_path(clip: &Path, name: &str, mine: impl Fn(&Path) -> bool) -> PathBuf {
    let mut path = clip.with_file_name(format!("{name}.mp4"));
    let mut n = 2;
    while !mine(&path) && path.exists() {
        path = clip.with_file_name(format!("{name} ({n}).mp4"));
        n += 1;
    }
    path
}

/// Gives the file of a clip the name that goes with `title`, and returns where it is now.
fn rename(clip: &Clip, title: &str) -> std::io::Result<PathBuf> {
    let old = clip.path.file_stem().unwrap_or_default().to_string_lossy();
    // It begins with the time, as `2026-12-25 22-30-15`.
    let time: String = old.chars().take(19).collect();
    let time = if time.len() == 19 && time.chars().all(|c| c.is_ascii_digit() || " -".contains(c)) { time } else { clip.time.clone() };
    let name = config::file_name(&format!("{time} {}", if title.is_empty() { game(clip) } else { title }));
    let path = free_path(&clip.path, &name, |p| p.to_string_lossy().to_lowercase() == clip.path.to_string_lossy().to_lowercase());
    std::fs::rename(&clip.path, &path)?;
    film::move_face(&clip.path, &path);
    Ok(path)
}

/// Gives a clip a tag, with which it is sorted.
fn add_tag(c: &mut Clip, tag: &str) {
    if !c.tags.iter().any(|t| t == tag) {
        c.tags.retain(|t| t != INBOX);
        c.tags.push(tag.to_owned());
    }
}

fn toggle_tag(clips: &mut [Clip], paths: &[PathBuf], tag: &str) {
    let mut chosen: Vec<&mut Clip> = clips.iter_mut().filter(|c| paths.contains(&c.path)).collect();
    let everywhere = chosen.iter().all(|c| c.tags.iter().any(|t| t == tag));
    for c in &mut chosen {
        if everywhere { c.tags.retain(|t| t != tag) } else { add_tag(c, tag) }
    }
}

/// Puts `to` in the place of the tag `from`, or nothing.
fn replace_tag(clips: &mut [Clip], from: &str, to: Option<&str>) {
    for c in clips.iter_mut().filter(|c| c.tags.iter().any(|t| t == from)) {
        let mut tags: Vec<String> = Vec::new();
        for t in &c.tags {
            let t = if t == from { to } else { Some(t.as_str()) };
            if let Some(t) = t.filter(|t| !tags.iter().any(|o| o == t)) {
                tags.push(t.to_owned());
            }
        }
        c.tags = tags;
    }
}

#[derive(Debug, Default, PartialEq)]
struct Sum {
    name: String,
    clips: usize,
    secs: f64,
    bytes: u64,
}

impl Sum {
    fn add(&mut self, c: &Clip) {
        self.clips += 1;
        self.secs += c.secs;
        self.bytes += c.bytes;
    }
}

/// What the clips of each name add up to, the most clips first.
fn sums<'a>(clips: &[&'a Clip], names: impl Fn(&'a Clip) -> Vec<&'a str>) -> Vec<Sum> {
    let mut out: Vec<Sum> = Vec::new();
    for c in clips {
        for name in names(c) {
            let at = out.iter().position(|s| s.name == name).unwrap_or_else(|| {
                out.push(Sum { name: name.to_owned(), ..Sum::default() });
                out.len() - 1
            });
            out[at].add(c);
        }
    }
    out.sort_by(|a, b| b.clips.cmp(&a.clips).then(b.secs.total_cmp(&a.secs)));
    out
}

fn clips_text(n: usize) -> String {
    format!("{n} {}", t::clip_word(n))
}

fn long_text(secs: f64) -> String {
    let minutes = (secs / 60.0) as u64;
    if minutes < 60 { nlu::clock_text(secs) } else { t::hours(minutes / 60, minutes % 60) }
}

/// How much film that would be in the cinema: 35 mm, whose frames are 19.05 mm apart, 24 a second.
fn film_text(secs: f64) -> String {
    let m = secs * 24.0 * 0.01905;
    if m < 999.5 { t::footage(m.max(1.0)) } else { t::footage_long(m / 1000.0) }
}

fn size_text(bytes: u64) -> String {
    let mb = bytes as f64 / 1048576.0;
    if mb < 1000.0 { t::mb(mb) } else { t::gb(mb / 1024.0) }
}

/// `2026-12-25 22-30-15` as `25.12.2026, 22:30` or how else the language writes it.
fn when(time: &str) -> String {
    let parts: Vec<&str> = time.split(['-', ' ']).collect();
    match parts[..] {
        [y, m, d, h, min, _] => t::date(d, m, y, format!("{h}:{min}")),
        _ => time.to_owned(),
    }
}

/// The tags in a menu of `clips`, checked where all of them have one.
fn tag_choices(ui: &mut Ui<'_>, clips: &[&Clip], known: &[String], new: Act) -> Option<Act> {
    let mut act = None;
    // Their own first, so that they can always be taken off.
    let mut tags: Vec<&String> = Vec::new();
    for tag in clips.iter().flat_map(|c| &c.tags).chain(known) {
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    for tag in tags.iter().take(12) {
        if ui.menu_item(format_args!("#{tag}")).checked(clips.iter().all(|c| c.tags.contains(tag))).clicked() {
            act = Some(Act::Toggle(clips.iter().map(|c| c.path.clone()).collect(), tag.to_string()));
        }
    }
    if !tags.is_empty() {
        ui.menu_separator();
    }
    if ui.menu_item(t::new_tag()).icon(IconName::Plus).clicked() {
        act = Some(new);
    }
    act
}

/// The menu of clips that are selected together.
fn picked_items(ui: &mut Ui<'_>, clips: &[&Clip], known: &[String]) -> Option<Act> {
    let act = ui.submenu(t::tags()).icon(IconName::Tag).children(|ui| tag_choices(ui, clips, known, Act::AddTags)).flatten();
    ui.menu_separator();
    let delete = ui.menu_item(t::to_bin()).icon(IconName::Trash).danger().clicked();
    act.or_else(|| delete.then(|| Act::Delete(clips.iter().map(|c| c.path.clone()).collect())))
}

/// `busy` while a copy is being made, as they go one at a time.
fn clip_items(ui: &mut Ui<'_>, c: &Clip, known: &[String], busy: bool) -> Option<Act> {
    let (mut act, mut shrink) = (None, false);
    let mut item = |ui: &mut Ui<'_>, text: &str, icon: IconName, what: fn(PathBuf) -> Act| {
        if ui.menu_item(text).icon(icon).clicked() {
            act = Some(what(c.path.clone()));
        }
    };
    item(ui, t::open(), IconName::Play, Act::Open);
    item(ui, t::show_in_folder(), IconName::Folder, Act::Show);
    item(ui, t::copy_file(), IconName::Copy, Act::Copy);
    if ui.menu_item(t::for_discord()).icon(IconName::Archive).disabled(busy).clicked() {
        shrink = true;
    }
    item(ui, t::pick(), IconName::Check, Act::Pick);
    ui.menu_separator();
    item(ui, t::rename(), IconName::Edit, |p| Act::Edit(p, false));
    item(ui, t::trim(), IconName::Scissors, Act::Trim);
    let toggled = ui.submenu(t::tags()).icon(IconName::Tag).children(|ui| tag_choices(ui, &[c], known, Act::Edit(c.path.clone(), true))).flatten();
    ui.menu_separator();
    if ui.menu_item(t::to_bin()).icon(IconName::Trash).danger().clicked() {
        act = Some(Act::Delete(vec![c.path.clone()]));
    }
    if shrink {
        act = Some(Act::Shrink(c.path.clone()));
    }
    toggled.or(act)
}

fn tag_items(ui: &mut Ui<'_>, tag: &str) -> Option<Act> {
    let mut act = None;
    if ui.menu_item(t::show_clips()).icon(IconName::Search).clicked() {
        act = Some(Act::Find(format!("#{tag}")));
    }
    if ui.menu_item(t::rename()).icon(IconName::Edit).clicked() {
        act = Some(Act::RenameTag(tag.to_owned()));
    }
    ui.menu_separator();
    if ui.menu_item(t::drop_everywhere()).icon(IconName::Trash).danger().clicked() {
        act = Some(Act::DropTag(tag.to_owned()));
    }
    act
}

fn dots(ui: &mut Ui<'_>, name: &str) -> Response {
    ui.button(name).icon(IconName::More).icon_only().ghost().tooltip(name).response()
}

/// A row of a table of sums. Returns whether it was clicked, and what was chosen in its menu.
fn sum_row(ui: &mut Ui<'_>, s: &Sum, most: usize, tag: bool) -> Option<Act> {
    let mut act = None;
    let name = if tag { format!("#{}", s.name) } else { s.name.clone() };
    let (_, row) = ui.key(&name, |ui| {
        ui.row().w_fill().h(42).px(8).gap(12).items_center().rounded(10).hover(|r| r.bg(SURFACE)).children_with_response(|ui| {
            ui.row().w(170).children(|ui| {
                ui.text(&name).font_medium().truncate();
            });
            // The film runs out to its length as the page opens.
            let part = look::arrive(ui, "film", false) * ui.spring("part", s.clips as f32 / most.max(1) as f32);
            look::footage(ui, part);
            for (width, text, color) in [(74, clips_text(s.clips), WHITE), (92, long_text(s.secs), SOFT), (64, size_text(s.bytes), DIM)] {
                ui.row().w(width).children(|ui| {
                    ui.spacer();
                    ui.text(text).text_size(13).tabular_nums(true).text_color(color);
                });
            }
            if tag {
                let button = dots(ui, t::tag_actions());
                act = ui.dropdown_menu(&button).align(Align::End).children(|ui| tag_items(ui, &s.name)).flatten();
            } else {
                // As wide as that button, to keep the columns of both tables in line.
                ui.row().w(32).children(|_| {});
            }
        })
    });
    if row.clicked() && act.is_none() {
        act = Some(Act::Find(name));
    }
    act
}

impl Library {
    /// Selects a clip or lets it go, or with `range` selects all from the last one clicked to it, as
    /// they are in `shown`.
    fn pick(&mut self, shown: &[PathBuf], path: &Path, range: bool) {
        let place = |p: &Path| shown.iter().position(|s| s == p);
        let from = self.anchor.as_deref().filter(|_| range).and_then(place);
        if let (Some(a), Some(b)) = (from, place(path)) {
            self.picked.extend(shown[a.min(b)..=a.max(b)].iter().cloned());
            return;
        }
        if !self.picked.remove(path) {
            self.picked.insert(path.to_owned());
        }
        self.anchor = Some(path.to_owned());
    }

    /// With the first ones shown selected, to be drawn.
    #[cfg(test)]
    pub fn pick_example(&mut self) {
        self.picked = self.faces.keys().filter(|p| !p.to_string_lossy().contains(" 0.")).cloned().collect();
    }

    #[cfg(test)]
    pub fn unfold_example(&mut self) {
        let path = PathBuf::from("inbox 3.mp4");
        self.open.push(Open { large: self.faces[&path].clone(), path, stays: true, turn: 0.0, tall: 0.0 });
    }

    /// Forgets the clip that is unfolded, with its pictures.
    pub fn fold(&mut self) {
        self.open.clear();
    }

    /// Draws the pictures anew, as the settings now have them.
    pub fn redraw(&mut self) {
        self.faces.clear();
        self.open.clear();
        self.old.clear();
        self.tried.clear();
    }

    /// The face being made out of the file at `path`, to be closed before that is renamed or removed.
    pub fn release(&mut self, path: &Path) -> Option<Making> {
        self.making.iter().position(|m| m.clip == path).map(|i| self.making.swap_remove(i))
    }

    fn unpick(&mut self) {
        self.picked.clear();
        self.anchor = None;
    }
}

impl Clipper {
    /// Looks for files that were deleted, on another thread as a disk may be asleep.
    fn look_for_files(&mut self, ui: &mut Ui<'_>) {
        let l = &mut self.library;
        if l.busy.load(Ordering::Acquire) {
            ui.request_repaint_after(Duration::from_millis(100));
        } else if l.looked.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            l.looked = Some(Instant::now());
            l.busy.store(true, Ordering::Release);
            ui.request_repaint_after(Duration::from_millis(100));
            let (missing, moves, busy) = (l.missing.clone(), l.moved.clone(), l.busy.clone());
            let clips: Vec<(PathBuf, u64)> = self.clips.iter().map(|c| (c.path.clone(), c.bytes)).collect();
            let folder = self.config.lock().unwrap().folder.clone();
            let binned = l.in_bin.then(|| l.binned.clone());
            std::thread::spawn(move || {
                *moves.lock().unwrap() = moved(&clips, &folder);
                let found: HashSet<PathBuf> = clips.into_iter().map(|c| c.0).filter(|p| gone(p)).collect();
                if let Some(binned) = binned {
                    let paths: Vec<PathBuf> = found.iter().cloned().collect();
                    *binned.lock().unwrap() = Some(bin::look(&paths));
                }
                *missing.lock().unwrap() = found;
                busy.store(false, Ordering::Release);
            });
        }
        if let Some(e) = l.trouble.lock().unwrap().take() {
            self.panel.error = Some(e);
        }
        let moves = std::mem::take(&mut *l.moved.lock().unwrap());
        self.follow(&moves);
    }

    /// Takes clips to be where they were found.
    fn follow(&mut self, moves: &[(PathBuf, PathBuf)]) {
        // One may have been renamed or found since.
        let moves: Vec<_> = moves.iter().filter(|(old, new)| self.clips.iter().any(|c| c.path == *old) && !self.clips.iter().any(|c| c.path == *new)).collect();
        if moves.is_empty() {
            return;
        }
        for (old, new) in &moves {
            film::move_face(old, new);
            self.library.faces.remove(new);
        }
        self.change(|clips| {
            for c in clips {
                if let Some((_, new)) = moves.iter().find(|(old, _)| *old == c.path) {
                    c.path = new.clone();
                }
            }
        });
    }

    /// Changes the clips, on the disk too.
    fn change(&mut self, change: impl FnOnce(&mut Vec<Clip>)) {
        change(&mut self.clips);
        if let Err(e) = config::save_clips(&self.clips) {
            self.panel.error = Some(t::list_not_saved(e));
        }
    }

    /// Puts `clip` in the place of the one with the same path, whose file is at `old`, in the recycle
    /// bin or not.
    pub fn take_place(&mut self, clip: Clip, old: PathBuf, recycled: bool) {
        let l = &mut self.library;
        l.faces.remove(&clip.path);
        l.looked = None;
        if recycled {
            // Its clip stays in the list, as that of any file there.
            l.missing.lock().unwrap().insert(old.clone());
        } else {
            self.panel.error = Some(t::not_recycled(old.display()));
        }
        self.change(|clips| match clips.iter().position(|c| c.path == clip.path) {
            Some(i) => {
                clips[i].path = old;
                clips.insert(i + 1, clip);
            }
            None => clips.push(clip),
        });
    }

    /// The face of the latest clip that has one.
    pub fn latest_face(&mut self) -> Option<Bitmap> {
        let (stock, grid) = (self.config().stock(), self.config().grid);
        let faces = &mut self.library.faces;
        self.clips.iter().rev().find_map(|c| faces.entry(c.path.clone()).or_insert_with(|| load(&c.path, stock, grid)).clone())
    }

    /// Makes the face of the clip at `path`, on another thread.
    fn make_face(&mut self, path: &Path, secs: f64) {
        if self.library.making.iter().any(|m| m.clip == path) {
            return;
        }
        let (post, waker, clip) = (self.post.clone(), self.waker.clone(), path.to_owned());
        self.library.making.push(Making::start(path, secs, move || {
            let _ = post.send(Message::Faced(clip));
            if let Some(waker) = waker {
                waker.wake();
            }
        }));
    }

    /// Makes the next of the faces of older versions anew: one at a time, as a game may be running.
    fn renew_next(&mut self) {
        while self.library.making.is_empty() && !self.library.old.is_empty() {
            let path = self.library.old.remove(0);
            if let Some(secs) = self.clips.iter().find(|c| c.path == path).map(|c| c.secs) {
                self.make_face(&path, secs);
            }
        }
    }

    /// For a clip that is new at `path`, whatever was there before.
    pub fn new_face(&mut self, path: &Path, secs: f64) {
        film::drop_face(path);
        self.library.faces.remove(path);
        self.make_face(path, secs);
    }

    pub fn on_faced(&mut self, path: &Path) {
        let stock = self.config().stock();
        let l = &mut self.library;
        l.release(path);
        l.faces.remove(path);
        if let Some(open) = l.open.iter_mut().find(|o| o.path == path) {
            open.large = film::load_large(path, stock);
        }
    }

    /// Closes the file of a clip, and tells whether its face was being made.
    fn let_go(&mut self, path: &Path) -> bool {
        self.library.release(path).map(Making::close).is_some()
    }

    /// Folds the clips and selects none: their page is not looked at.
    pub fn rest(&mut self) {
        self.library.open.clear();
        self.library.unpick();
        self.library.in_bin = false;
        self.library.all_waiting = false;
    }

    /// Whether Ctrl and Shift are held.
    fn held(&self) -> (bool, bool) {
        #[cfg(test)]
        let held = || self.library.held;
        #[cfg(not(test))]
        let held = system::held;
        held()
    }

    fn act(&mut self, ui: &mut Ui<'_>, act: Act) {
        match act {
            Act::Unfold(path) => {
                let open = &mut self.library.open;
                let known = open.iter().any(|o| o.path == path);
                for o in open.iter_mut() {
                    o.stays = !o.stays && o.path == path;
                }
                if !known {
                    let stock = self.config().stock();
                    let large = film::load_large(&path, stock);
                    if (large.is_none() || film::is_old(&path, stock, true))
                        && let Some(secs) = self.clips.iter().find(|c| c.path == path).map(|c| c.secs)
                    {
                        self.make_face(&path, secs);
                    }
                    self.library.open.push(Open { path, stays: true, turn: 0.0, tall: 0.0, large });
                }
                ui.request_repaint();
            }
            Act::Waiting(all) => {
                self.library.all_waiting = all;
                ui.request_repaint();
            }
            Act::Open(path) => {
                if !system::open(&path, "open", "") {
                    self.panel.error = Some(t::not_opened(path.display()));
                }
            }
            Act::Show(path) => system::show_in_folder(&path),
            Act::Copy(path) => {
                if !system::copy_file(&path) {
                    self.panel.error = Some(t::clipboard_taken().into());
                }
            }
            Act::Shrink(path) => {
                if let Some(c) = self.clips.iter().find(|c| c.path == path).cloned() {
                    self.start_shrink(ui.waker(), &Clip { title: if c.title.is_empty() { game(&c).to_owned() } else { c.title.clone() }, ..c });
                }
            }
            Act::Edit(path, tag) => {
                let Some(c) = self.clips.iter().find(|c| c.path == path) else { return };
                let mut text = c.title.clone();
                // It goes once there is anything else, so it is not to be typed over.
                c.tags.iter().filter(|t| *t != INBOX).for_each(|t| text += &format!(" #{t}"));
                if tag {
                    text += " #";
                }
                self.library.clip = Some((path, Typing { text: text.trim_start().to_owned(), ..Typing::default() }));
                ui.open_dialog("clip");
            }
            Act::Trim(path) => self.open_trim(ui, path),
            Act::Pick(path) => self.library.pick(&[], &path, false),
            Act::Toggle(paths, tag) => self.change(|clips| toggle_tag(clips, &paths, &tag)),
            Act::AddTags => {
                self.library.adding = Some(Typing::default());
                ui.open_dialog("tags");
            }
            Act::Delete(paths) => {
                let making: Vec<Making> = paths.iter().filter_map(|p| self.library.release(p)).collect();
                paths.iter().for_each(|p| _ = self.library.picked.remove(p));
                let l = &mut self.library;
                l.looked = None;
                let (missing, trouble) = (l.missing.clone(), l.trouble.clone());
                let waker = ui.waker();
                std::thread::spawn(move || {
                    making.into_iter().for_each(Making::close);
                    for path in paths {
                        if system::recycle(&path) || gone(&path) {
                            missing.lock().unwrap().insert(path);
                        } else {
                            *trouble.lock().unwrap() = Some(format!("{}. {}", t::not_recycled(path.display()), t::maybe_open()));
                        }
                        waker.wake();
                    }
                });
            }
            Act::Find(query) => {
                self.library.query.text = query;
                self.panel.page = Page::Clips;
            }
            Act::RenameTag(tag) => {
                self.library.tag = Some((tag.clone(), Typing { text: tag, ..Typing::default() }));
                ui.open_dialog("tag");
            }
            Act::DropTag(tag) => {
                self.library.drop = Some(tag);
                ui.open_dialog("drop");
            }
        }
    }

    fn dialogs(&mut self, ui: &mut Ui<'_>) {
        self.trim_dialog(ui);
        if let Some((path, mut typing)) = self.library.clip.take() {
            let mut done = false;
            ui.dialog("clip").title(t::title_and_tags()).children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    done |= field(ui, &mut typing.text, &mut typing.selection, t::title_hint(), None, true).submitted();
                    let (_, tags) = split(&typing.text);
                    ui.row().w_fill().h(22).gap(6).items_center().children(|ui| {
                        if tags.is_empty() {
                            ui.text(t::tags_hint()).text_sm().muted();
                        }
                        for tag in tags.iter().take(6) {
                            look::chip(ui, &format!("#{tag}"), false);
                        }
                    });
                    done |= buttons(ui, "clip", true);
                });
            });
            if done {
                ui.close_dialog("clip");
                self.rename_clip(&path, &typing.text);
            } else if ui.is_dialog_open("clip") {
                self.library.clip = Some((path, typing));
            }
        }
        if let Some(mut typing) = self.library.adding.take() {
            let mut done = false;
            // Each word is a tag, with # or without.
            let words: Vec<String> = typing.text.split_whitespace().map(|w| format!("#{}", w.trim_start_matches('#'))).collect();
            let (_, tags) = split(&words.join(" "));
            ui.dialog("tags").title(t::add_tags()).children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    let entered = field(ui, &mut typing.text, &mut typing.selection, t::tags(), None, true).submitted();
                    ui.text(t::tags_apart()).text_sm().line_height(look::SMALL_LINE).muted();
                    done = (entered | buttons(ui, "tags", !tags.is_empty())) && !tags.is_empty();
                });
            });
            if done {
                ui.close_dialog("tags");
                let picked = self.library.picked.clone();
                self.change(|clips| {
                    for c in clips.iter_mut().filter(|c| picked.contains(&c.path)) {
                        tags.iter().for_each(|t| add_tag(c, t));
                    }
                });
            } else if ui.is_dialog_open("tags") {
                self.library.adding = Some(typing);
            }
        }
        if let Some((from, mut typing)) = self.library.tag.take() {
            let mut done = false;
            // As it would be understood when typed with a clip.
            let mut to = None;
            ui.dialog("tag").title(t::tag_title(&from)).children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    let entered = field(ui, &mut typing.text, &mut typing.selection, t::new_name(), None, true).submitted();
                    to = Some(split(&format!("#{}", typing.text.trim().trim_start_matches('#')))).filter(|s| s.0.is_empty() && s.1.len() == 1).map(|s| s.1[0].clone());
                    let known = to.as_ref().is_some_and(|t| *t != from && self.clips.iter().any(|c| c.tags.contains(t)));
                    let about = if to.is_none() {
                        t::one_word()
                    } else if known {
                        t::tag_known()
                    } else {
                        t::tag_changes()
                    };
                    ui.text(about).text_sm().line_height(look::SMALL_LINE).muted();
                    done = (entered | buttons(ui, "tag", to.is_some())) && to.is_some();
                });
            });
            if let Some(to) = to.filter(|_| done) {
                ui.close_dialog("tag");
                self.change(|clips| replace_tag(clips, &from, Some(&to)));
            } else if ui.is_dialog_open("tag") {
                self.library.tag = Some((from, typing));
            }
        }
        if let Some(tag) = self.library.drop.clone() {
            let count = self.clips.iter().filter(|c| c.tags.contains(&tag)).count();
            let ask = ui.alert_dialog("drop", t::drop_tag(&tag)).description(t::drop_tag_about(clips_text(count)));
            if ask.cancel(t::cancel()).confirm(t::remove()).danger().confirmed() {
                self.change(|clips| replace_tag(clips, &tag, None));
                self.library.drop = None;
            } else if !ui.is_dialog_open("drop") {
                self.library.drop = None;
            }
        }
    }

    fn rename_clip(&mut self, path: &Path, text: &str) {
        let (title, mut tags) = split(text);
        let Some(i) = self.clips.iter().position(|c| c.path == path) else { return };
        if title.is_empty() && tags.is_empty() && self.clips[i].tags.iter().any(|t| t == INBOX) {
            // Nothing was said of it yet.
            tags.push(INBOX.into());
        }
        let mut path = self.clips[i].path.clone();
        if title != self.clips[i].title {
            let making = self.let_go(&path);
            let renamed = rename(&self.clips[i], &title);
            if let Ok(new) = &renamed {
                path = new.clone();
            }
            if making {
                self.make_face(&path, self.clips[i].secs);
            }
            if let Err(e) = renamed {
                self.panel.error = Some(t::not_renamed(e));
                return;
            }
            self.library.faces.remove(&self.clips[i].path);
            if let Some(open) = self.library.open.iter_mut().find(|o| o.path == self.clips[i].path) {
                open.path = path.clone();
            }
        }
        self.change(|clips| (clips[i].path, clips[i].title, clips[i].tags) = (path, title, tags));
    }

    fn open_bin(&mut self) {
        self.rest();
        let l = &mut self.library;
        (l.in_bin, l.looked) = (true, None);
        *l.binned.lock().unwrap() = None;
    }

    /// Puts a clip back where it was, on another thread as a disk may be asleep.
    fn restore(&mut self, ui: &mut Ui<'_>, b: Binned) {
        let l = &mut self.library;
        l.looked = None;
        let (missing, binned, trouble, waker) = (l.missing.clone(), l.binned.clone(), l.trouble.clone(), ui.waker());
        std::thread::spawn(move || {
            match bin::restore(&b) {
                Ok(()) => {
                    missing.lock().unwrap().remove(&b.from);
                    if let Some(all) = binned.lock().unwrap().as_mut() {
                        all.retain(|o| *o != b);
                    }
                }
                Err(e) => *trouble.lock().unwrap() = Some(t::not_restored(e)),
            }
            waker.wake();
        });
    }

    /// The clips in the recycle bin.
    fn bin_ui(&mut self, ui: &mut Ui<'_>) {
        let found = self.library.binned.lock().unwrap().clone();
        let shown: Vec<(&Binned, &Clip)> = found.iter().flatten().filter_map(|b| Some((b, self.clips.iter().find(|c| c.path == b.from)?))).collect();
        let (mut back, mut chosen) = (false, None);
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            back = ui.button(t::bin_back()).icon(IconName::ArrowLeft).icon_only().ghost().tooltip(t::bin_back()).clicked();
            ui.text(t::bin()).text_size(15).font_semibold();
            let bytes = shown.iter().map(|s| s.1.bytes).sum();
            let sum = if shown.is_empty() { String::new() } else { format!("{} · {}", clips_text(shown.len()), size_text(bytes)) };
            ui.text(sum).muted().w_fill().truncate();
            if ui.button(t::bin_windows()).icon(IconName::Trash).clicked() {
                system::open_bin();
            }
        });
        if shown.is_empty() {
            // Not before it was looked at.
            if found.is_some() {
                ui.empty(t::bin_empty()).description(t::bin_about()).icon(IconName::Trash);
            }
        } else {
            let (stock, grid) = (self.config().stock(), self.config().grid);
            let faces = &mut self.library.faces;
            ui.list(shown.len()).estimated_row_height(ROW).fill().row_key(|i| shown[i].0.from.clone()).show(|ui, i| {
                let (b, c) = shown[i];
                let face = faces.entry(c.path.clone()).or_insert_with(|| load(&c.path, stock, grid));
                ui.row().w_fill().h(ROW).px(8).gap(12).items_center().children(|ui| {
                    ui.column().w_fill().ml(SMALL.0 + 12.0).gap(2).children(|ui| {
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            ui.text(if c.title.is_empty() { game(c) } else { &c.title }).text_size(16).font_semibold().truncate();
                            for tag in c.tags.iter().take(3) {
                                ui.key(tag, |ui| _ = look::chip(ui, &format!("#{tag}"), false));
                            }
                        });
                        let about = format!("{} · {}", t::mb_fine(c.bytes as f64 / 1048576.0), t::deleted_at(when(&system::file_time(b.at))));
                        ui.text(about).text_sm().muted().truncate();
                    });
                    picture(ui, c, face.as_ref(), 0.0, false);
                    if ui.button(t::restore()).clicked() {
                        chosen = Some(b.clone());
                    }
                });
            });
        }
        if let Some(b) = chosen {
            self.restore(ui, b);
        }
        if back || ui.take_key(Key::Escape) {
            self.library.in_bin = false;
            ui.request_repaint();
        }
    }

    pub fn clips_ui(&mut self, ui: &mut Ui<'_>) {
        self.look_for_files(ui);
        if self.library.in_bin {
            return self.bin_ui(ui);
        }
        self.renew_next();
        let (mut bin, mut turn_over) = (false, false);
        let (stock, grid) = (self.config().stock(), self.config().grid);
        let width = ui.available_width();
        ui.row().w_fill().gap(8).children(|ui| {
            let query = &mut self.library.query;
            field(ui, &mut query.text, &mut query.selection, t::search_hint(), Some(IconName::Search), false);
            if ui.button(t::folder()).icon(IconName::FolderOpen).clicked() {
                let folder = self.config().folder;
                let _ = std::fs::create_dir_all(&folder);
                system::open(&folder, "open", "");
            }
            let (name, icon) = if grid { (t::as_list(), IconName::List) } else { (t::as_grid(), IconName::Modules) };
            turn_over = ui.button(name).icon(icon).icon_only().tooltip(name).clicked();
            bin = ui.button(t::bin()).icon(IconName::Trash).icon_only().tooltip(t::bin()).clicked();
        });
        if turn_over {
            self.panel.error = self.apply(Config { grid: !grid, ..self.config() }).err();
            ui.request_repaint();
        }
        if bin {
            self.open_bin();
            ui.request_repaint();
        }
        let known = self.known_tags();
        let missing = self.library.missing.lock().unwrap().clone();
        let query = &self.library.query.text;
        let found = self.clips.iter().rev().filter(|c| !missing.contains(&c.path) && matches(c, query)).collect();
        let (columns, card) = if grid { cards(width) } else { (1, 0.0) };
        let rows = rows(found, !query.trim().is_empty(), self.library.all_waiting, if grid { columns } else { WAITING });
        let lines = lines(&rows, columns);
        // In the order they are seen in, which a range is selected by.
        let shown: Vec<&Clip> = rows.iter().filter_map(|r| if let Row::Clip { clip, .. } = r { Some(*clip) } else { None }).collect();
        // What cannot be seen is not to be changed along with the rest.
        self.library.picked.retain(|p| shown.iter().any(|c| c.path == *p));
        let picked: Vec<&Clip> = shown.iter().copied().filter(|c| self.library.picked.contains(&c.path)).collect();
        let shrinking = self.shrink.is_some();
        let mut act = None;
        if shown.is_empty() {
            let hint = t::press_hotkey(&self.config.lock().unwrap().hotkey);
            ui.empty(if query.is_empty() { t::no_clips() } else { t::nothing_found() }).description(hint).icon(IconName::Film);
        } else {
            // Only those on the screen, more or less.
            let Library { faces, old, tried, open, .. } = &mut self.library;
            let tall = if grid { card * 9.0 / 16.0 + UNDER + GAP } else { ROW };
            // More than there are at once, or they would be read anew in each frame.
            let most = if grid { columns * ((ui.window_size().1 / tall) as usize + 6) } else { 80 };
            if faces.len() > most {
                faces.clear();
            }
            let moves = moves(ui, &rows, &lines, grid, (card, tall), width);
            // Those out of sight have nothing to finish.
            open.iter_mut().for_each(|o| o.turn = 0.0);
            let key = |i: usize| match rows[lines[i].start] {
                Row::Head(name, _) => (0, PathBuf::from(name)),
                Row::More(_) => (1, PathBuf::new()),
                Row::Clip { clip, .. } => (2, clip.path.clone()),
            };
            ui.list(lines.len()).estimated_row_height(tall).fill().row_key(key).show(|ui, i| {
                let (light, away) = moves[lines[i].start];
                let (c, waits) = match rows[lines[i].start] {
                    Row::Head(name, count) => {
                        ui.column().w_fill().translate(away.0, away.1).children(|ui| look::heading(ui, name, count, i > 0));
                        return;
                    }
                    Row::More(more) => {
                        let (name, icon) = if more > 0 { (t::more(more), IconName::ChevronDown) } else { (t::fewer().to_owned(), IconName::ChevronUp) };
                        if ui.row().translate(away.0, away.1).children(|ui| ui.button(&name).icon(icon).ghost().clicked()) {
                            act = Some(Act::Waiting(more > 0));
                        }
                        return;
                    }
                    Row::Clip { clip, waits } => (clip, waits),
                };
                let mut face = |path: &PathBuf| {
                    let load = || {
                        if film::is_old(path, stock, grid) && tried.insert(path.clone()) {
                            old.push(path.clone());
                        }
                        load(path, stock, grid)
                    };
                    faces.entry(path.clone()).or_insert_with(load).clone()
                };
                let together = |c: &Clip| if picked.iter().any(|p| p.path == c.path) { &picked[..] } else { &[] };
                let unfold = |ui: &mut Ui<'_>, open: Option<&Open>| {
                    let target = if open.is_some_and(|o| o.stays) { 1.0 } else { 0.0 };
                    ui.spring("unfold", target).clamp(0.0, 1.0)
                };
                if grid {
                    let place = lines[i].start;
                    let line: Vec<(&Clip, bool)> = rows[lines[i].clone()].iter().filter_map(|r| if let Row::Clip { clip, waits } = r { Some((*clip, *waits)) } else { None }).collect();
                    ui.column().w_fill().pb(GAP).children(|ui| {
                        ui.row().w_fill().gap(GAP).items_start().children(|ui| {
                            for (nth, (c, waits)) in line.iter().enumerate() {
                                let (light, away) = moves[place + nth];
                                let stays = open.iter().any(|o| o.stays && o.path == c.path);
                                let chosen = ui.key(&c.path, |ui| {
                                    let style = Style::column().opacity(light);
                                    ui.column().style(style).w(card).translate(away.0, away.1).children(|ui| clip_card(ui, c, face(&c.path).as_ref(), (card, stays), &known, together(c), (*waits, shrinking)))
                                });
                                act = chosen.or(act.take());
                            }
                        });
                        // Under all of the line, for the one that is unfolded and those still folding.
                        for (c, _) in &line {
                            ui.key(&c.path, |ui| {
                                let turn = unfold(ui, open.iter().find(|o| o.path == c.path));
                                if let Some(open) = open.iter_mut().find(|o| o.path == c.path) {
                                    open.turn = turn;
                                    let small = face(&c.path);
                                    ui.column().w_fill().mt(4.0 * turn).bg(SURFACE.alpha(turn)).rounded(12).children(|ui| details(ui, c, open, Some(small.as_ref())));
                                }
                            });
                        }
                    });
                    return;
                }
                let face = face(&c.path);
                let open = open.iter_mut().find(|o| o.path == c.path);
                let turn = unfold(ui, open.as_deref());
                let style = Style::column().opacity(light);
                let (_, chosen) = ui.column().style(style).w_fill().translate(away.0, away.1).children(|ui| ui.column().w_fill().bg(SURFACE.alpha(turn)).rounded(14).children(|ui| {
                    let large = open.as_ref().and_then(|o| o.large.as_ref());
                    let chosen = clip_row(ui, c, large.or(face.as_ref()), turn, &known, together(c), (waits, shrinking));
                    if let Some(open) = open {
                        open.turn = turn;
                        details(ui, c, open, None);
                    }
                    ((), chosen)
                }));
                act = chosen.or(act.take());
            });
            self.library.open.retain(|o| o.stays || o.turn > 0.0);
            if self.library.making.is_empty() && !self.library.old.is_empty() {
                ui.request_repaint();
            }
        }
        let mut unpick = false;
        let sum = (!picked.is_empty()).then(|| t::picked_clips(clips_text(picked.len()), size_text(picked.iter().map(|c| c.bytes).sum())));
        look::unfold(ui, "picked", sum, (12.0, look::BLACK), |ui, sum| {
            ui.row().w_fill().p(8).pl(14).gap(8).items_center().bg(SURFACE).border(1, LINE).rounded(14).children(|ui| {
                ui.text(sum).text_color(SOFT).w_fill().truncate();
                let tags = ui.button(t::tags()).icon(IconName::Tag).response();
                act = ui.dropdown_menu(&tags).align(Align::End).children(|ui| tag_choices(ui, &picked, &known, Act::AddTags)).flatten().or(act.take());
                if ui.button(t::to_bin()).icon(IconName::Trash).clicked() && !picked.is_empty() {
                    act = Some(Act::Delete(picked.iter().map(|c| c.path.clone()).collect()));
                }
                unpick = ui.button(t::unpick()).icon(IconName::Close).icon_only().ghost().tooltip(t::unpick()).clicked();
            });
        });
        let mut give_up = false;
        let shrinks = self.shrink.as_ref().map(|s| (s.title.clone(), s.percent));
        look::unfold(ui, "shrink", shrinks, (12.0, look::BLACK), |ui, (title, percent)| {
            ui.row().w_fill().p(8).pl(14).gap(8).items_center().bg(SURFACE).border(1, LINE).rounded(14).children(|ui| {
                ui.column().w_fill().gap(6).children(|ui| {
                    ui.text(t::shrinking(title, *percent)).text_color(SOFT).tabular_nums(true).w_fill().truncate();
                    look::progress(ui, *percent, t::for_discord());
                });
                give_up = ui.button(t::cancel()).ghost().clicked();
            });
        });
        if give_up {
            self.shrink = None;
        }
        let (ctrl, shift) = self.held();
        match act {
            // With some selected, a click goes on with that.
            Some(Act::Unfold(path)) if ctrl || shift || !picked.is_empty() => {
                let shown: Vec<PathBuf> = shown.iter().map(|c| c.path.clone()).collect();
                self.library.pick(&shown, &path, shift);
                ui.request_repaint();
            }
            Some(act) => self.act(ui, act),
            None => {}
        }
        self.dialogs(ui);
        // After the menus and dialogs, which it closes first.
        if unpick || (!self.library.picked.is_empty() && ui.take_key(Key::Escape)) {
            self.library.unpick();
            ui.request_repaint();
        }
    }

    pub fn stats_ui(&mut self, ui: &mut Ui<'_>) {
        self.look_for_files(ui);
        let missing = self.library.missing.lock().unwrap().clone();
        let clips: Vec<&Clip> = self.clips.iter().filter(|c| !missing.contains(&c.path)).collect();
        let deleted = self.clips.len() - clips.len();
        let (stock, grid) = (self.config().stock(), self.config().grid);
        let mut act = None;
        if clips.is_empty() {
            ui.empty(t::nothing_to_count()).description(t::stats_later()).icon(IconName::Film);
        } else {
            let mut all = Sum::default();
            clips.iter().for_each(|c| all.add(c));
            let games = sums(&clips, |c| vec![game(c)]);
            let tags = sums(&clips, |c| c.tags.iter().map(String::as_str).filter(|t| *t != INBOX).collect());
            ui.scroll().fill().children(|ui| {
                ui.column().w_fill().gap(18).pr(4).children(|ui| {
                    let film = !look::boring();
                    // Without the edges of the film their place is part of the room.
                    let room = if film { 14.0 } else { 14.0 - reel::BAND };
                    ui.column().w_fill().h(reel::HEIGHT + 74.0 + room).pt(room).bg(SURFACE).border(1, LINE).rounded(14).overflow_hidden().children(|ui| {
                        let l = &mut self.library;
                        let latest = clips.iter().rev().filter_map(|c| l.faces.entry(c.path.clone()).or_insert_with(|| load(&c.path, stock, grid)).clone());
                        let pictures: Vec<Bitmap> = latest.take(reel::CLIPS).collect();
                        l.reel.show(ui, &pictures);
                        ui.row().fill().px(20).gap(10).items_center().justify_between().children(|ui| {
                            for (value, name, about) in [
                                (all.clips.to_string(), t::clip_word(all.clips), None),
                                (long_text(all.secs), t::recorded(), None),
                                (film_text(all.secs), t::of_film(), Some(t::footage_about())),
                                (size_text(all.bytes), t::on_disk(), None),
                            ] {
                                // Metres of film.
                                if about.is_some() && !film {
                                    continue;
                                }
                                let (_, sum) = ui.column().gap(1).children_with_response(|ui| {
                                    ui.text(value).text_size(24).font_semibold().tabular_nums(true);
                                    ui.text(name).text_sm().muted();
                                });
                                if let Some(about) = about {
                                    ui.tooltip_with(&sum, about);
                                }
                            }
                        });
                    });
                    for (name, list, tag) in [(t::games(), &games, false), (t::tags(), &tags, true)] {
                        ui.column().w_fill().gap(4).children(|ui| {
                            ui.text(name).text_size(15).font_semibold();
                            for s in list {
                                act = sum_row(ui, s, list[0].clips, tag).or(act.take());
                            }
                            let bare = clips.iter().filter(|c| c.tags.iter().all(|t| t == INBOX)).count();
                            if tag && bare > 0 {
                                // In line with the names above.
                                ui.row().px(8).children(|ui| _ = ui.text(t::untagged(clips_text(bare))).text_sm().muted());
                            }
                        });
                    }
                    if deleted > 0 {
                        ui.text(t::not_counted(clips_text(deleted))).text_sm().muted();
                    }
                });
            });
        }
        if let Some(act) = act {
            self.act(ui, act);
        }
        self.dialogs(ui);
    }
}

/// The buttons under a dialog. Returns whether to save.
fn buttons(ui: &mut Ui<'_>, dialog: &str, ready: bool) -> bool {
    ui.row().w_fill().gap(8).children(|ui| {
        ui.spacer();
        if ui.button(t::cancel()).ghost().clicked() {
            ui.close_dialog(dialog);
        }
        ui.button(t::save()).primary().disabled(!ready).clicked()
    })
}

/// How high a clip is in the list while it is folded.
const ROW: f32 = 58.0;

/// The small picture of a clip.
const SMALL: (f32, f32) = (75.0, 42.0);

/// Between cards, and how high the text under the picture of one is.
const GAP: f32 = 12.0;
const UNDER: f32 = 50.0;
/// The narrowest card. In a wide window they grow, as there is a picture in memory for each.
const NARROW: f32 = 200.0;
const MOST: f32 = 6.0;

/// How many cards are beside each other in this width, and how wide they are.
fn cards(width: f32) -> (usize, f32) {
    let columns = (((width + GAP) / (NARROW.max(width / MOST) + GAP)) as usize).max(1);
    (columns, (width - GAP * (columns - 1) as f32) / columns as f32)
}

/// The face of a clip in the size for the list or the grid.
fn load(path: &Path, stock: Stock, grid: bool) -> Option<Bitmap> {
    if grid { film::load_card(path, stock) } else { film::load_face(path, stock) }
}

/// How far the picture is on its way down, and in its growth: it grows once it is under the title,
/// which takes its place meanwhile, so that it never covers it.
fn phases(turn: f32) -> (f32, f32) {
    ((turn * 2.5).min(1.0), ((turn - 0.4) / 0.6).max(0.0))
}

/// The picture of a clip, which grows out of its row to its place under the title as the clip unfolds.
fn picture(ui: &mut Ui<'_>, c: &Clip, picture: Option<&Bitmap>, turn: f32, picked: bool) {
    let (drop, grow) = phases(turn);
    let (w, h) = (SMALL.0 + (LARGE.0 - SMALL.0) * grow, SMALL.1 + (LARGE.1 - SMALL.1) * grow);
    let top = (ROW - SMALL.1) / 2.0;
    ui.stack().absolute().left(8).top(top + (ROW - top) * drop).size(w, h).bg(RAISED).rounded(8).children(|ui| {
        developed(ui, picture, (w, h), turn);
        check(ui, 4.0, picked);
        // Unfolded, the length is among the details.
        if turn >= 1.0 {
            return;
        }
        let length = nlu::clock_text(c.length());
        if picture.is_some() {
            ui.row().fill().items_end().justify_end().p(3).opacity(1.0 - turn).children(|ui| {
                ui.row().h(16).px(5).items_center().bg(look::BLACK.alpha(0.78)).rounded(5).children(|ui| {
                    ui.text(length).text_size(11).font_semibold().tabular_nums(true);
                });
            });
        } else {
            ui.row().fill().items_center().justify_center().opacity(1.0 - turn).children(|ui| {
                ui.text(length).text_size(11).font_semibold().tabular_nums(true);
            });
        }
    });
}

/// The picture of a clip, which comes out of the leader once it is made.
fn developed(ui: &mut Ui<'_>, picture: Option<&Bitmap>, (w, h): (f32, f32), open: f32) {
    let light = ui.spring("developed", if picture.is_some() { 1.0 } else { 0.0 });
    let Some(picture) = picture else { return look::leader(ui, (w, h), open) };
    if light < 1.0 {
        look::leader(ui, (w, h), open);
    }
    ui.stack().style(Style::stack().absolute().left(0).top(0).opacity(light)).size(w, h).children(|ui| {
        ui.image(picture).size(w, h).alt(t::clip_frame());
    });
}

/// How each of `rows` is drawn while the list changes: how bright, as new ones appear, and how far
/// from its place, as the others go there from where they were.
fn moves(ui: &mut Ui<'_>, rows: &[Row<'_>], lines: &[Range<usize>], grid: bool, (card, tall): (f32, f32), width: f32) -> Vec<(f32, (f32, f32))> {
    // A list that was not seen before comes in as a whole.
    let fresh = ui.local_mut("listed", || true, |fresh| std::mem::replace(fresh, false));
    let mut out = Vec::with_capacity(rows.len());
    let mut y = 0.0;
    for (n, line) in lines.iter().enumerate() {
        for i in line.clone() {
            let x = (i - line.start) as f32 * (card + GAP);
            let name: (u8, &Path) = match &rows[i] {
                Row::Head(name, _) => (0, Path::new(*name)),
                Row::More(_) => (1, Path::new("")),
                Row::Clip { clip, .. } => (2, &clip.path),
            };
            // In a window of another width all have other places at once.
            let key = (name, grid, width as i32);
            // No further than from just out of sight.
            let from = |now: f32, to: f32, most: f32| (now - to).clamp(-most, most);
            let away = (from(ui.spring((key, "x"), x), x, width), from(ui.spring((key, "y"), y), y, 2.0 * tall));
            out.push((look::arrive(ui, name, fresh), away));
        }
        y += match rows[line.start] {
            Row::Head(..) => if n > 0 { 44.0 } else { 28.0 },
            Row::More(_) => 34.0,
            Row::Clip { .. } => tall,
        };
    }
    out
}

/// The mark of a clip that is `picked`, this far from the corner of its picture. It grows out of its
/// middle.
fn check(ui: &mut Ui<'_>, at: f32, picked: bool) {
    let part = ui.spring("check", if picked { 1.0 } else { 0.0 }).clamp(0.0, 1.0);
    if part <= 0.0 {
        return;
    }
    ui.stack().absolute().left(at).top(at).size(18, 18).children(|ui| {
        ui.canvas(18, 18).pointer_events_none().aria_label(t::picked()).paint(|p| {
            let middle = |size: f32| Rect::new(9.0 - size / 2.0, 9.0 - size / 2.0, size, size);
            p.rounded(middle(18.0 * part), 9.0 * part, WHITE);
            p.icon(IconName::Check, middle(12.0 * part), look::BLACK);
        });
    });
}

/// All that is known of a clip, beside the place of its large picture. Under a line of cards the
/// picture is drawn here, or the one of the `card` until it is there.
fn details(ui: &mut Ui<'_>, c: &Clip, open: &mut Open, card: Option<Option<&Bitmap>>) {
    let mut rows: Vec<(&str, String)> = vec![(t::from_sources(), c.sources.join(" + "))];
    if !c.tags.is_empty() {
        rows.push((t::tags(), format!("#{}", c.tags.join(" #"))));
    }
    rows.push((t::length(), nlu::exact_text(c.secs)));
    rows.push((t::size(), t::mb_fine(c.bytes as f64 / 1048576.0)));
    rows.push((t::saved_at(), when(&c.time)));
    rows.push((t::file(), c.path.display().to_string()));
    let part = if open.turn < 1.0 { Style::column().w_fill().h(open.tall * open.turn).overflow_hidden() } else { Style::column().w_fill() };
    let (_, whole) = ui.column().style(part).children(|ui| ui.row().w_fill().px(8).pt(if card.is_some() { 8.0 } else { 0.0 }).pb(if card.is_some() { 8.0 } else { 12.0 }).gap(16).items_start().children_with_response(|ui| {
        ui.stack().size(LARGE.0, LARGE.1).children(|ui| {
            match card.map(|small| open.large.as_ref().or(small)) {
                Some(Some(picture)) => drop(ui.image(picture).size(LARGE.0, LARGE.1).alt(t::clip_frame())),
                Some(None) => drop(ui.stack().fill().bg(RAISED).rounded(8).children(|ui| look::leader(ui, LARGE, 1.0))),
                None => {}
            }
        });
        ui.column().w_fill().gap(6).children(|ui| {
            for (name, value) in &rows {
                ui.key(name, |ui| {
                    ui.row().w_fill().gap(10).items_start().children(|ui| {
                        ui.text(name).w(100).text_sm().line_height(look::SMALL_LINE).text_color(DIM).truncate();
                        ui.text(value).text_sm().line_height(look::SMALL_LINE).text_color(SOFT).w_fill().line_clamp(3).selectable();
                    });
                });
            }
        });
    }));
    open.tall = whole.rect().h;
}

/// `picked` are the clips selected, if this is one of them; `waits` is whether it is in the inbox.
fn clip_row(ui: &mut Ui<'_>, c: &Clip, face: Option<&Bitmap>, turn: f32, known: &[String], picked: &[&Clip], (waits, busy): (bool, bool)) -> Option<Act> {
    let mut act = None;
    let items = |ui: &mut Ui<'_>| if picked.is_empty() { clip_items(ui, c, known, busy) } else { picked_items(ui, picked, known) };
    let (back, over) = if picked.is_empty() { (SURFACE.alpha(0.0), SURFACE) } else { (RAISED, RAISED) };
    let (_, row) = ui.row().w_fill().h(ROW).px(8).gap(12).items_center().rounded(12).bg(back).hover(|s| s.bg(over)).children_with_response(|ui| {
        // The picture is drawn over the row, and leaves its place to the title.
        ui.column().w_fill().ml((SMALL.0 + 12.0) * (1.0 - phases(turn).1)).gap(2).children(|ui| {
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                let title = if c.title.is_empty() { game(c) } else { &c.title };
                ui.text(title).text_size(16).font_semibold().truncate();
                // Its section says that it is in the inbox.
                let tags: Vec<&String> = c.tags.iter().filter(|t| !waits || *t != INBOX).collect();
                for tag in tags.iter().copied().take(3) {
                    let chip = ui.key(tag, |ui| look::chip(ui, &format!("#{tag}"), false));
                    act = ui.dropdown_menu(&chip).children(|ui| tag_items(ui, tag)).flatten().or(act.take());
                }
                if tags.len() > 3 {
                    ui.text(format_args!("+{}", tags.len() - 3)).text_sm().muted();
                }
            });
            let about = format!("{} · {} · {}", c.sources.join(" + "), t::mb_fine(c.bytes as f64 / 1048576.0), when(&c.time));
            ui.text(about).text_sm().muted().truncate();
        });
        if ui.button(t::open()).icon(IconName::Play).icon_only().tooltip(t::open()).clicked() {
            act = Some(Act::Open(c.path.clone()));
        }
        picture(ui, c, face, turn, !picked.is_empty());
        let button = dots(ui, t::clip_actions());
        act = ui.dropdown_menu(&button).align(Align::End).children(items).flatten().or(act.take());
    });
    let act = ui.context_menu(&row).children(items).flatten().or(act);
    act.or_else(|| row.clicked().then(|| Act::Unfold(c.path.clone())))
}

/// A clip in the grid, `width` wide. One that `stays` unfolded is lit, as its details are under the
/// whole line. The rest is as in `clip_row`.
fn clip_card(ui: &mut Ui<'_>, c: &Clip, face: Option<&Bitmap>, (width, stays): (f32, bool), known: &[String], picked: &[&Clip], (waits, busy): (bool, bool)) -> Option<Act> {
    let mut act = None;
    let items = |ui: &mut Ui<'_>| if picked.is_empty() { clip_items(ui, c, known, busy) } else { picked_items(ui, picked, known) };
    let (back, over) = match (picked.is_empty(), stays) {
        (false, _) => (RAISED, RAISED),
        (true, true) => (SURFACE, SURFACE),
        (true, false) => (SURFACE.alpha(0.0), SURFACE),
    };
    let tall = width * 9.0 / 16.0;
    let (_, card) = ui.column().w(width).rounded(10).bg(back).hover(|s| s.bg(over)).children_with_response(|ui| {
        ui.stack().size(width, tall).bg(RAISED).rounded(10).children(|ui| {
            developed(ui, face, (width, tall), 0.0);
            check(ui, 8.0, !picked.is_empty());
            let length = nlu::clock_text(c.length());
            if face.is_none() {
                ui.row().fill().items_center().justify_center().children(|ui| {
                    ui.text(length).text_size(22).font_semibold().tabular_nums(true);
                });
                return;
            }
            ui.row().fill().items_end().justify_end().p(6).children(|ui| {
                ui.row().h(18).px(6).items_center().bg(look::BLACK.alpha(0.78)).rounded(6).children(|ui| {
                    ui.text(length).text_size(12).font_semibold().tabular_nums(true);
                });
            });
        });
        ui.row().w_fill().h(UNDER).pl(8).pr(4).gap(2).items_center().children(|ui| {
            ui.column().w_fill().gap(2).children(|ui| {
                ui.text(if c.title.is_empty() { game(c) } else { &c.title }).text_size(14).font_semibold().truncate();
                let tags = c.tags.iter().filter(|t| !waits || *t != INBOX).map(|t| format!("#{t}"));
                // A name that is that of the game is not told twice.
                let about: Vec<String> = tags.chain((!c.title.is_empty()).then(|| game(c).to_owned())).chain([when(&c.time)]).collect();
                ui.text(about.join(" · ")).text_sm().muted().truncate();
            });
            if ui.button(t::open()).icon(IconName::Play).icon_only().small().ghost().tooltip(t::open()).clicked() {
                act = Some(Act::Open(c.path.clone()));
            }
            let name = t::clip_actions();
            let button = ui.button(name).icon(IconName::More).icon_only().small().ghost().tooltip(name).response();
            act = ui.dropdown_menu(&button).align(Align::End).children(items).flatten().or(act.take());
        });
    });
    let act = ui.context_menu(&card).children(items).flatten().or(act);
    act.or_else(|| card.clicked().then(|| Act::Unfold(c.path.clone())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(path: &Path, title: &str, tags: &[&str], sources: &[&str], secs: f64) -> Clip {
        let list = |l: &[&str]| l.iter().map(|t| t.to_string()).collect();
        Clip { path: path.into(), title: title.into(), tags: list(tags), sources: list(sources), secs, bytes: 1 << 20, time: "2026-12-25 22-30-15".into(), ..Clip::default() }
    }

    #[test]
    fn clips_are_found_by_every_word() {
        let c = clip(Path::new(""), "Клатч", &["ace"], &["Desktop", "Lethal Company"], 1.0);
        assert!(matches(&c, "") && matches(&c, "клатч #ace") && matches(&c, "lethal"));
        assert!(!matches(&c, "lethal #fail"));
    }

    #[test]
    fn a_clip_is_as_long_as_asked_for_until_unfolded() {
        struct Host(Clipper);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.panel_ui(ui);
            }
        }
        use cpui_test::Role;
        let mut app = Clipper::new(None, true);
        // The second is of an older version, which did not note what was asked for.
        app.clips = vec![Clip { asked: Some(300.0), ..clip(Path::new("0.mp4"), "Клатч", &[], &["Minecraft"], 301.4333) }, clip(Path::new("1.mp4"), "Старый", &[], &["Minecraft"], 60.7)];
        app.panel.page = Page::Clips;
        let mut h = cpui_test::Harness::with(cpui_test::Setup::new().size(760.0, 720.0), Host(app));
        h.settle();
        assert!(h.find(Role::Label, "5:00").is_some() && h.find(Role::Label, "1:01").is_some());
        assert!(h.find(Role::Label, "5:01").is_none() && h.find(Role::Label, "5:01.433").is_none());
        let row = h.get(Role::Label, "Клатч").rect();
        h.click_at((row.x + 300.0, row.y + 5.0));
        h.settle();
        assert!(h.find(Role::Label, "5:01.433").is_some());
    }

    #[test]
    fn menus_change_the_clips() {
        struct Host(Clipper);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.panel_ui(ui);
            }
        }
        use cpui_test::Role;
        let mut app = Clipper::new(None, true);
        app.clips = vec![clip(Path::new("0.mp4"), "Клатч", &[], &["Minecraft"], 30.0)];
        app.panel.page = Page::Clips;
        let mut h = cpui_test::Harness::with(cpui_test::Setup::new().size(760.0, 720.0), Host(app));
        // One copy at a time, and it can be given up.
        h.app.0.shrink = Some(crate::shrink::Shrink::example(1, "Клатч", 43));
        h.frame();
        assert!(h.find(Role::Label, "Сжимаю «Клатч» для Discord: 43%").is_some());
        assert!(h.find(Role::ProgressIndicator, "Сжать для Discord").is_some());
        h.click(Role::Button, "Действия с клипом");
        assert!(h.find(Role::MenuItem, "Сжать для Discord").is_some());
        h.key(Key::Escape);
        h.settle();
        h.click(Role::Button, "Отмена");
        assert!(h.app.0.shrink.is_none());
        h.settle();
        h.click(Role::Button, "Действия с клипом");
        h.click(Role::MenuItem, "Переименовать…");
        h.key(cpui::Key::End);
        h.type_text(" #New");
        h.click(Role::Button, "Сохранить");
        assert_eq!((h.app.0.clips[0].title.as_str(), &h.app.0.clips[0].tags[..]), ("Клатч", &["new".to_owned()][..]));
        h.app.0.panel.page = Page::Stats;
        h.key(cpui::Key::End);
        h.click(Role::Button, "Действия с тегом");
        h.click(Role::MenuItem, "Убрать из всех клипов");
        h.click(Role::Button, "Убрать");
        assert!(h.app.0.clips[0].tags.is_empty());
    }

    #[test]
    fn a_clip_is_sorted_by_a_name_or_a_tag() {
        let mut app = Clipper::new(None, true);
        let tags = |app: &Clipper| app.clips[0].tags.clone();
        app.clips = vec![clip(Path::new("0.mp4"), "", &[INBOX], &["Minecraft"], 30.0)];
        // Saved as it was.
        app.rename_clip(Path::new("0.mp4"), "");
        assert_eq!(tags(&app), [INBOX]);
        app.rename_clip(Path::new("0.mp4"), "#ace");
        assert_eq!(tags(&app), ["ace"]);

        app.clips[0].tags = vec![INBOX.into()];
        add_tag(&mut app.clips[0], "fail");
        assert_eq!(tags(&app), ["fail"]);

        let dir = std::env::temp_dir().join(format!("clipper-inbox-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("2026-12-25 22-30-15 Minecraft.mp4");
        std::fs::write(&path, "x").unwrap();
        app.clips = vec![clip(&path, "", &[INBOX], &["Minecraft"], 30.0)];
        app.rename_clip(&path, "Клатч");
        assert!(app.clips[0].title == "Клатч" && tags(&app).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_inbox_is_over_the_other_clips() {
        struct Host(Clipper);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.panel_ui(ui);
            }
        }
        use cpui_test::Role;
        let mut app = Clipper::new(None, true);
        app.clips = (0..5).map(|i| clip(Path::new(&format!("{i}.mp4")), &format!("Ждёт {i}"), &[INBOX], &["Roblox"], 30.0)).collect();
        // Saved before the last of them, and still under them all.
        app.clips.insert(4, clip(Path::new("5.mp4"), "Клатч", &["ace"], &["Roblox"], 30.0));
        app.panel.page = Page::Clips;
        let mut h = cpui_test::Harness::with(cpui_test::Setup::new().size(760.0, 720.0), Host(app));
        let names = |h: &cpui_test::Harness<Host>| {
            let all = ["INBOX", "Ждёт 4", "Ждёт 3", "Ждёт 2", "Ждёт 1", "Ждёт 0", "КЛИПЫ", "Клатч"];
            let mut found: Vec<(f32, &str)> = all.into_iter().filter_map(|n| h.find(Role::Label, n).map(|e| (e.rect().y, n))).collect();
            found.sort_by(|a, b| a.0.total_cmp(&b.0));
            found.into_iter().map(|f| f.1).collect::<Vec<_>>().join(", ")
        };
        let few = "INBOX, Ждёт 4, Ждёт 3, Ждёт 2, КЛИПЫ, Клатч";
        assert_eq!(names(&h), few);
        assert!(h.find(Role::Label, "#inbox").is_none() && h.find(Role::Label, "#ace").is_some());
        // A range goes by what is seen.
        for (name, held) in [("Ждёт 2", (true, false)), ("Клатч", (false, true))] {
            let row = h.get(Role::Label, name).rect();
            h.app.0.library.held = held;
            h.click_at((row.x + 300.0, row.y + 5.0));
            h.app.0.library.held = (false, false);
            h.frame();
        }
        assert_eq!(h.app.0.library.picked, HashSet::from(["2.mp4".into(), "5.mp4".into()]));
        h.key(Key::Escape);

        h.click(Role::Button, "Ещё 2");
        h.settle();
        assert_eq!(names(&h), "INBOX, Ждёт 4, Ждёт 3, Ждёт 2, Ждёт 1, Ждёт 0, КЛИПЫ, Клатч");
        h.click(Role::Button, "Показать меньше");
        h.settle();
        assert_eq!(names(&h), few);

        // A search is over all of them at once.
        h.app.0.library.query.text = "#inbox".into();
        h.settle();
        assert_eq!(names(&h), "Ждёт 4, Ждёт 3, Ждёт 2, Ждёт 1, Ждёт 0");
        h.app.0.library.query.text.clear();
        // Sorted, they leave no section behind.
        h.app.0.clips.iter_mut().for_each(|c| c.tags.retain(|t| t != INBOX));
        h.settle();
        assert_eq!(names(&h), "Ждёт 4, Клатч, Ждёт 3, Ждёт 2, Ждёт 1, Ждёт 0");
    }

    #[test]
    fn clips_are_shown_as_cards() {
        struct Host(Clipper);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.panel_ui(ui);
            }
        }
        use cpui_test::Role;
        assert_eq!((cards(720.0).0, cards(560.0).0, cards(100.0)), (3, 2, (1, 100.0)));
        assert!(cards(1880.0).0 == 5 && cards(3800.0).0 == 5);
        let mut app = Clipper::new(None, true);
        app.clips = (0..9).map(|i| clip(Path::new(&format!("{i}.mp4")), &format!("Клип {i}"), if i > 4 { &[INBOX] } else { &[] }, &["Roblox"], 30.0)).collect();
        app.config.lock().unwrap().grid = true;
        app.panel.page = Page::Clips;
        let mut h = cpui_test::Harness::with(cpui_test::Setup::new().size(760.0, 720.0), Host(app));
        h.settle();
        let at = |h: &cpui_test::Harness<Host>, i: usize| h.find(Role::Label, &format!("Клип {i}")).map(|e| (e.rect().x, e.rect().y));
        // A line of the inbox and what is left of it, and two lines of the others.
        let [a, b, c, d, e] = [8, 7, 6, 4, 1].map(|i| at(&h, i).unwrap());
        assert!(a.1 == b.1 && b.1 == c.1 && a.0 < b.0 && b.0 < c.0 && at(&h, 5).is_none(), "{a:?} {b:?} {c:?}");
        assert!(d.0 == a.0 && d.1 > a.1 && e.0 == a.0 && e.1 > d.1, "{d:?} {e:?}");
        assert!(h.find(Role::Button, "Ещё 1").is_some());

        // Its details open under the line and push the next one down; another takes their place.
        for i in [4, 3] {
            let (x, y) = at(&h, i).unwrap();
            h.click_at((x + 5.0, y - 60.0));
            h.settle();
            assert!(h.find(Role::Label, &format!("{i}.mp4")).is_some() && h.app.0.library.open.len() == 1);
            assert!(at(&h, 4).unwrap() == d && at(&h, 1).is_none_or(|p| p.1 > e.1 + LARGE.1));
        }
        let (x, y) = at(&h, 3).unwrap();
        h.click_at((x + 5.0, y - 60.0));
        h.settle();
        assert!(h.app.0.library.open.is_empty() && at(&h, 1).unwrap() == e);

        // With Ctrl and Shift they are selected, in the order they are seen in.
        for (i, held) in [(8, (true, false)), (4, (false, true))] {
            let (x, y) = at(&h, i).unwrap();
            h.app.0.library.held = held;
            h.click_at((x + 5.0, y - 60.0));
            h.app.0.library.held = (false, false);
            h.frame();
        }
        assert_eq!(h.app.0.library.picked.len(), 4);
        assert!(h.find(Role::Button, "Показать списком").is_some());
    }

    #[test]
    fn a_large_window_keeps_its_cards() {
        struct Host(Clipper);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.panel_ui(ui);
            }
        }
        for size in [(760.0, 2000.0), (1920.0, 1080.0), (2560.0, 1440.0)] {
            let mut app = Clipper::new(None, true);
            app.clips = (0..300).map(|i| clip(Path::new(&format!("{i}.mp4")), "", &[], &["Roblox"], 30.0)).collect();
            app.config.lock().unwrap().grid = true;
            app.panel.page = Page::Clips;
            let mut h = cpui_test::Harness::with(cpui_test::Setup::new().size(size.0, size.1), Host(app));
            h.settle();
            // The next frame does not forget those of this one.
            h.app.0.library.faces.insert("kept".into(), None);
            h.frame();
            assert!(h.app.0.library.faces.contains_key(Path::new("kept")), "{size:?} {}", h.app.0.library.faces.len());
        }
    }

    #[test]
    fn clips_are_changed_together() {
        struct Host(Clipper);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.panel_ui(ui);
            }
        }
        use cpui_test::Role;
        let mut app = Clipper::new(None, true);
        // The last is at the top.
        app.clips = ["Раз", "Два", "Три", "Четыре"].map(|n| clip(Path::new(&format!("{n}.mp4")), n, &[], &["Roblox"], 30.0)).into();
        app.clips[3].tags = vec!["ace".into()];
        app.panel.page = Page::Clips;
        let mut h = cpui_test::Harness::with(cpui_test::Setup::new().size(760.0, 720.0), Host(app));
        let click = |h: &mut cpui_test::Harness<Host>, name: &str, held| {
            let row = h.get(Role::Label, name).rect();
            h.app.0.library.held = held;
            h.click_at((row.x + 300.0, row.y + 5.0));
            h.app.0.library.held = (false, false);
            h.frame();
        };
        let picked = |h: &cpui_test::Harness<Host>| {
            let mut names: Vec<String> = h.app.0.library.picked.iter().map(|p| p.display().to_string()).collect();
            names.sort();
            names.join(" ")
        };
        click(&mut h, "Четыре", (true, false));
        click(&mut h, "Два", (false, true));
        assert_eq!(picked(&h), "Два.mp4 Три.mp4 Четыре.mp4");
        assert!(h.find(Role::Label, "Выделено: 3 клипа · 3 МБ").is_some());
        // Without a key a click goes on, and unfolds nothing.
        click(&mut h, "Три", (false, false));
        assert_eq!(picked(&h), "Два.mp4 Четыре.mp4");
        assert!(h.app.0.library.open.is_empty());

        let tags = |h: &cpui_test::Harness<Host>| h.app.0.clips.iter().map(|c| c.tags.join(" ")).collect::<Vec<_>>();
        // One of the two has it: now both do, and then neither. The menu stays open meanwhile.
        h.click(Role::Button, "Теги");
        for after in [["", "ace", "", "ace"], ["", "", "", ""]] {
            h.click(Role::MenuItemCheckBox, "#ace");
            assert_eq!(tags(&h), after);
        }
        h.click(Role::MenuItem, "Новый тег…");
        h.type_text("fail #Win");
        h.key(Key::Enter);
        assert_eq!(tags(&h), ["", "fail win", "", "fail win"]);

        // What the search hides is let go of.
        h.settle();
        h.app.0.library.query.text = "Четыре".into();
        h.frame();
        assert_eq!(picked(&h), "Четыре.mp4");
        h.key(Key::Escape);
        assert_eq!(picked(&h), "");
        click(&mut h, "Четыре", (false, false));
        assert_eq!(h.app.0.library.open.len(), 1);
    }

    #[test]
    fn a_clip_unfolds() {
        struct Host(Clipper);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.panel_ui(ui);
            }
        }
        use cpui_test::Role;
        let mut app = Clipper::new(None, true);
        let c = clip(Path::new("0.mp4"), "Клатч", &[], &["Roblox"], 30.0);
        app.clips = vec![clip(Path::new("1.mp4"), "Другой", &[], &["Desktop"], 5.0), c];
        app.panel.page = Page::Clips;
        let mut h = cpui_test::Harness::with(cpui_test::Setup::new().size(760.0, 720.0), Host(app));
        let row = h.get(Role::Label, "Клатч").rect();
        let at = (row.x + 200.0, row.y + 5.0);
        assert!(h.find(Role::Label, "0.mp4").is_none());
        h.click_at(at);
        for text in ["0:30.000", "0.mp4", "Другой"] {
            assert!(h.find(Role::Label, text).is_some(), "{text}");
        }
        // What is in the row does its own.
        let dots = h.all(Role::Button).into_iter().find(|e| e.name() == Some("Действия с клипом")).unwrap().rect();
        h.click_at((dots.x + dots.w / 2.0, dots.y + dots.h / 2.0));
        assert!(h.find(Role::MenuItem, "Обрезать…").is_some());
        h.key(cpui::Key::Escape);
        assert!(h.find(Role::Label, "0.mp4").is_some());
        h.click_at(at);
        assert!(h.find(Role::Label, "0.mp4").is_none());
    }

    #[test]
    fn clips_are_found_in_another_folder() {
        let dir = std::env::temp_dir().join(format!("clipper-moved-{}", std::process::id()));
        let (old, new) = (dir.join("old").join("Game"), dir.join("new").join("Game"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        for (folder, name, text) in [(&new, "a.mp4", "12345"), (&new, "b.mp4", "other"), (&old, "c.mp4", "123"), (&new, "c.mp4", "123"), (&new, "e.mp4", "1")] {
            std::fs::write(folder.join(name), text).unwrap();
        }
        // Moved; another file of that name; copied; nowhere; and one that is listed there already.
        let clips = [(old.join("a.mp4"), 5), (old.join("b.mp4"), 9), (old.join("c.mp4"), 3), (old.join("d.mp4"), 1), (old.join("e.mp4"), 1), (new.join("e.mp4"), 1)];
        let moves = moved(&clips, &dir.join("new"));
        assert_eq!(moves, [(old.join("a.mp4"), new.join("a.mp4"))]);

        let mut app = Clipper::new(None, true);
        app.clips = vec![clip(&old.join("a.mp4"), "Клатч", &["ace"], &["Game"], 1.0), clip(&old.join("d.mp4"), "", &[], &["Game"], 1.0)];
        film::save_face(&old.join("a.mp4"), &[7; 128 * 72]).unwrap();
        app.follow(&moves);
        assert_eq!((app.clips[0].path.clone(), app.clips[0].title.as_str(), app.clips[1].path.clone()), (new.join("a.mp4"), "Клатч", old.join("d.mp4")));
        assert!(film::load_face(&new.join("a.mp4"), Stock::Grey).is_some() && film::load_face(&old.join("a.mp4"), Stock::Grey).is_none());
        film::move_face(&new.join("a.mp4"), &dir.join("gone.mp4"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn old_faces_are_made_anew_one_at_a_time() {
        struct Host(Clipper);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.panel_ui(ui);
            }
        }
        let paths = ["a", "b"].map(|n| std::env::temp_dir().join(format!("clipper-plain-{n}-{}.mp4", std::process::id())));
        for (stock, grid) in [(Stock::Grey, false), (Stock::Sepia, false), (Stock::Color, false), (Stock::Contrast, false), (Stock::Grey, true)] {
            let anew = stock.needs_color() || grid;
            let mut app = Clipper::new(None, true);
            app.config.lock().unwrap().set_stock(stock);
            app.config.lock().unwrap().grid = grid;
            app.panel.page = Page::Clips;
            app.clips = paths.iter().map(|p| clip(p, "", &[], &["Game"], 1.0)).collect();
            paths.iter().for_each(|p| film::save_face(p, &[7; 128 * 72]).unwrap());
            // There are no such files, so nothing is looked for: the clips would be gone from the list.
            app.library.busy.store(true, Ordering::Release);
            let mut h = cpui_test::Harness::with(cpui_test::Setup::new().size(760.0, 720.0), Host(app));
            h.settle();
            let l = &h.app.0.library;
            assert_eq!((l.making.len(), l.old.len(), l.faces.values().flatten().count()), if anew { (1, 1, 2) } else { (0, 0, 2) });
            if anew {
                // It fails here, and is not tried again.
                for path in paths.iter().rev() {
                    h.app.0.on_faced(path);
                    h.settle();
                }
                let l = &h.app.0.library;
                assert_eq!((l.making.len(), l.old.len(), l.tried.len()), (0, 0, 2));
            }
        }
        paths.iter().for_each(|p| film::drop_face(p));
    }

    #[test]
    fn the_picture_stays_under_the_title() {
        struct Host(Clipper);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.panel_ui(ui);
            }
        }
        use cpui_test::Role;
        let mut app = Clipper::new(None, true);
        let c = clip(Path::new("0.mp4"), "Клатч", &[], &["Roblox"], 30.0);
        app.clips = vec![c];
        app.panel.page = Page::Clips;
        app.library.faces.insert("0.mp4".into(), film::picture(&[], (4, 4), &[90; 16], 0.0, Stock::Grey));
        let mut h = cpui_test::Harness::with(cpui_test::Setup::new().size(760.0, 720.0).motion(true), Host(app));
        let small = h.get(Role::Image, "Кадр клипа").rect();
        assert_eq!((small.w, small.h), SMALL);
        // The picture is a part of the row too.
        let at = (small.x + 20.0, small.y + 20.0);
        h.click_at(at);
        let mut steps = Vec::new();
        for _ in 0..30 {
            h.advance(Duration::from_millis(17));
            let (now, title) = (h.get(Role::Image, "Кадр клипа").rect(), h.get(Role::Label, "Клатч").rect());
            // It covers the title at no moment.
            assert!(now.x + now.w <= title.x || now.y >= title.y + title.h, "{now:?} {title:?}");
            steps.push(now.w);
        }
        assert!(steps.iter().any(|w| *w > small.w && *w < LARGE.0), "{steps:?}");
        h.settle();
        let (large, title) = (h.get(Role::Image, "Кадр клипа").rect(), h.get(Role::Label, "Клатч").rect());
        assert_eq!((large.w, large.h), LARGE);
        assert!(large.y > title.y && large.y - title.y < ROW, "{large:?} {title:?}");
        assert!((large.x - title.x).abs() < 1.0);
        h.click_at((title.x + 100.0, title.y + 5.0));
        assert!(h.find(Role::Label, "0.mp4").is_some());
        h.settle();
        assert!(h.find(Role::Label, "0.mp4").is_none() && h.app.0.library.open.is_empty());
        assert_eq!(h.get(Role::Image, "Кадр клипа").rect(), small);
    }

    #[test]
    fn what_changes_moves_to_its_place_without_passing_it() {
        struct Host(Clipper);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.panel_ui(ui);
            }
        }
        use cpui_test::Role;
        for grid in [false, true] {
            let mut app = Clipper::new(None, true);
            app.config.lock().unwrap().grid = grid;
            app.clips = ["Первый", "Второй", "Третий"].iter().enumerate().map(|(i, name)| clip(Path::new(&format!("{i}.mp4")), name, &[], &["Roblox"], 30.0)).collect();
            app.panel.page = Page::Clips;
            let mut h = cpui_test::Harness::with(cpui_test::Setup::new().size(760.0, 720.0).motion(true), Host(app));
            let place = |h: &cpui_test::Harness<Host>, name: &str| {
                let r = h.get(Role::Label, name).rect();
                (r.x, r.y)
            };
            // A window just opened has all in its place.
            let (first, last) = (place(&h, "Третий"), place(&h, "Первый"));
            h.settle();
            assert_eq!((place(&h, "Третий"), place(&h, "Первый")), (first, last));

            // The others close up on the one that is gone.
            let between = place(&h, "Второй");
            h.app.0.clips.remove(1);
            h.frame();
            let mut way = vec![place(&h, "Первый")];
            for _ in 0..60 {
                h.advance(Duration::from_millis(16));
                way.push(place(&h, "Первый"));
            }
            assert_eq!((way[0], way[60]), (last, between));
            let to = |r: &(f32, f32)| if grid { r.0 } else { r.1 };
            assert!(way.iter().rev().is_sorted_by(|a, b| to(a) <= to(b)) && to(&way[5]) < to(&last) && to(&way[5]) > to(&between));

            // The bar of those selected folds with what it told, and does nothing any more.
            h.app.0.library.picked.insert("0.mp4".into());
            h.settle();
            let find = |h: &cpui_test::Harness<Host>| h.all(Role::Label).iter().any(|l| l.name().is_some_and(|n| n.contains("1 клип")));
            assert!(find(&h));
            h.app.0.library.unpick();
            h.frame();
            h.advance(Duration::from_millis(16));
            assert!(find(&h));
            h.settle();
            assert!(!find(&h));

            // Another page comes in from the side of its tab.
            h.app.0.panel.page = Page::Doctor;
            h.frame();
            let from = h.all(Role::Label).iter().map(|l| l.rect().x).fold(f32::MAX, f32::min);
            h.settle();
            let to = h.all(Role::Label).iter().map(|l| l.rect().x).fold(f32::MAX, f32::min);
            assert!(from < to, "{from} {to}");
        }
    }

    #[test]
    fn title_and_tags_are_told_apart() {
        assert_eq!(split("Клатч #ace за 3 минуты #Fail #ace"), ("Клатч за 3 минуты".into(), vec!["ace".into(), "fail".into()]));
        assert_eq!(split("#ace"), (String::new(), vec!["ace".into()]));
    }

    #[test]
    fn tags_are_renamed_merged_and_dropped() {
        let mut c = [clip(Path::new("a"), "", &["x", "y"], &[], 1.0), clip(Path::new("b"), "", &["z"], &[], 1.0)];
        replace_tag(&mut c, "x", Some("y"));
        assert_eq!((&c[0].tags[..], &c[1].tags[..]), (&["y".to_owned()][..], &["z".to_owned()][..]));
        replace_tag(&mut c, "y", None);
        assert!(c[0].tags.is_empty());
    }

    #[test]
    fn games_and_tags_add_up() {
        let p = Path::new("a");
        let c = [clip(p, "", &["x"], &["Desktop", "Minecraft"], 60.0), clip(p, "", &["x", "y"], &["Minecraft", "Desktop"], 30.0), clip(p, "", &[], &["Desktop"], 5.0)];
        let all: Vec<&Clip> = c.iter().collect();
        assert_eq!([0.5, 256.0, 2186.0, 7200.0].map(film_text), ["≈1 м", "≈117 м", "≈999 м", "≈3.3 км"]);
        let games = sums(&all, |c| vec![game(c)]);
        assert_eq!((games[0].name.as_str(), games[0].clips, games[0].secs, games[1].name.as_str()), ("Minecraft", 2, 90.0, "Desktop"));
        let tags = sums(&all, |c| c.tags.iter().map(String::as_str).collect());
        assert_eq!(tags.iter().map(|t| (t.name.as_str(), t.clips)).collect::<Vec<_>>(), [("x", 2), ("y", 1)]);
        assert_eq!([1, 2, 5, 11, 21, 112].map(clips_text), ["1 клип", "2 клипа", "5 клипов", "11 клипов", "21 клип", "112 клипов"]);
    }

    #[test]
    fn files_are_renamed_and_missed() {
        let dir = std::env::temp_dir().join(format!("clipper-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("2026-12-25 22-30-14 Minecraft.mp4");
        std::fs::write(&path, "x").unwrap();
        std::fs::write(dir.join("2026-12-25 22-30-14 Клатч 1в4.mp4"), "other").unwrap();
        let c = clip(&path, "", &[], &["Minecraft"], 1.0);
        let new = rename(&c, "Клатч: 1в4").unwrap();
        assert_eq!(new.file_name().unwrap().to_str().unwrap(), "2026-12-25 22-30-14 Клатч 1в4 (2).mp4");
        assert!(gone(&path) && !gone(&new) && !gone(Path::new(r"Q:\нет такого диска\a.mp4")));
        assert!(rename(&c, "Ещё").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_bin_is_shown() {
        struct Host(Clipper);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.panel_ui(ui);
            }
        }
        use cpui_test::Role;
        let mut app = Clipper::new(None, true);
        let path = Path::new(r"Q:\Игра\a.mp4");
        app.clips = vec![clip(path, "Клатч", &["ace"], &["Roblox"], 30.0), clip(Path::new("b.mp4"), "Другой", &[], &["Roblox"], 30.0)];
        app.panel.page = Page::Clips;
        let mut h = cpui_test::Harness::with(cpui_test::Setup::new().size(760.0, 720.0), Host(app));
        // Nothing is looked for meanwhile: what is found is put here.
        h.app.0.library.busy.store(true, Ordering::Release);
        h.click(Role::Button, "Корзина");
        h.frame();
        assert!(h.app.0.library.in_bin && h.find(Role::Label, "В корзине нет клипов").is_none());
        *h.app.0.library.binned.lock().unwrap() = Some(vec![bin::tests::example(path)]);
        h.frame();
        assert!(h.find(Role::Label, "Клатч").is_some() && h.find(Role::Label, "Другой").is_none());
        assert!(h.find(Role::Label, "1 клип · 1 МБ").is_some());
        *h.app.0.library.binned.lock().unwrap() = Some(Vec::new());
        h.frame();
        assert!(h.find(Role::Label, "В корзине нет клипов").is_some());
        h.key(Key::Escape);
        h.frame();
        assert!(h.find(Role::Label, "Другой").is_some());
    }

    /// Puts a file into the recycle bin of Windows and takes it back out.
    #[test]
    #[ignore]
    fn files_are_recycled() {
        // Written in full, as Windows notes it.
        let dir = std::fs::canonicalize(std::env::temp_dir()).unwrap();
        let path = Path::new(dir.to_str().unwrap().trim_start_matches(r"\\?\")).join(format!("clipper-test-{}.mp4", std::process::id()));
        std::fs::write(&path, "x").unwrap();
        assert!(system::recycle(&path) && gone(&path));
        let found = bin::look(&[path.clone()]);
        assert_eq!(found.len(), 1);
        assert_eq!(system::file_time(found[0].at)[..13], system::local_time()[..13]);
        bin::restore(&found[0]).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "x");
        assert!(bin::look(&[path.clone()]).is_empty());
        std::fs::remove_file(&path).unwrap();
    }
}
