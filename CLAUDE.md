# Clipper

Clipper is a Windows program in Rust that keeps the last minutes of the screen or the game in memory and saves
them as a clip on a hotkey. It is two processes: the **app** (`clipper.exe`) lives in the tray, tells games from other
programs, and draws the save window, the clip list, the settings and the **Doctor**, which checks everything a clip
depends on; the **recorder** (`clipper-rec.exe`) captures and encodes with libobs into a buffer in memory. The app
starts the recorder, talks to it in lines of JSON, and starts it again when it ends or goes silent. The built folder
`dist/Clipper` is portable: settings, clip list, thumbnails and logs live inside it.

## Workflow

- A step is one logical change. After each step run `cargo test` from the root; it builds and tests both crates.
- `build.ps1` makes the release build and assembles `dist/Clipper`. It cannot replace the programs while Clipper runs
  from there, so it is run only when the user asks for it or has closed Clipper. `build.ps1 -Release` does not touch
  `dist/Clipper`: it assembles the clean folder `dist/release/Clipper` and packs it into `dist/Clipper-v<version>.zip`.
  Only this archive is given to others, as `dist/Clipper` holds the user's data.
- Behaviour that can be tested without a screen or a recorder gets a test in the `tests` module of its file; the save
  window is driven through `cpui_test::Harness` (`app/src/popup.rs`).
- Seven tests are ignored by default and run by name with `-- --ignored`:
  - `pictures` draws every screen as raw BGRA into the folder in `OUT`; use it to look at a change of the interface.
    `TAG` is the language, such as `de`; `STOCK` is the film for pictures of clips, such as `sepia`, in `real_frames` too.
    `BORING=1` draws them without anything of a film.
  - `real_clip` checks the clip in `CLIP`: one video track and four of sound.
  - `real_cut` cuts the middle third of the clip in `CLIP` into the new file `OUT`.
  - `real_frames` decodes pictures of the clip in `CLIP` and draws the trim dialog and the list with them into the folder `OUT`. It
    needs `clipper-rec.exe` and the DLLs of OBS in `target/debug/deps/engine/bin/64bit`.
  - `real_shrink` makes the copy for Discord of the clip in `CLIP`, of at most `MB` megabytes. It needs the same as
    `real_frames`.
  - `tray_right_click` puts an icon in the tray for a moment and checks that its right click still reaches Clipper.
  - `files_are_recycled` puts a file into the recycle bin and takes it back out.
- What a user can notice (a key, a setting, what the save window understands) is updated in `README.md` in the same
  step if it tells of it.
- Commit only when the user asks, and only what builds and passes the tests; one step is one commit. Push only when the
  user asks.
- Commit subjects are short imperative English sentences in sentence case without a trailing period.

## Language

- `CLAUDE.md`, code comments and test names are English. `README.md` is English too: short, for those who see
  Clipper for the first time. It is copied into `dist/Clipper`. The comments and messages of `build.ps1` are English.
- Text the user sees is in `app/src/text.rs`, in all five languages (English, Russian, Spanish, Brazilian Portuguese,
  German): a new one is added there in each and used as `t::name()`. The recorder sends its errors in English, and
  `text::told` translates them. Tests run in Russian unless they call `lang::choose`.
- In chat, answer in the language the user writes in.
- Comments and docs describe the current behaviour and the reason for it, not its history: no "previously…",
  "used to…" or "now…". Compatibility notes are the exception: say what older data is handled and why.

## Do not run

- Never stop, restart or replace a running `clipper.exe` or `clipper-rec.exe` (also not through `clipper.exe --quit`):
  the user records with it, and the buffer is lost with the process. Ask the user to close it.
- Never edit or delete `clipper.json`, `clips.jsonl`, `thumbs/` or `logs/` in `dist/Clipper`, nor the clips themselves:
  they are the user's data. `logs/recorder.log` and the older `recorder.1.log` to `recorder.4.log` may be read
  to diagnose the recorder.
- Never edit `vendor/`: it is the downloaded OBS and its sources, kept to read and to copy from.

## Contracts

- **Commands and events.** `Command` in `recorder/src/main.rs` is what the app sends (`scene`, `mark`, `save`, `drop`,
  `pause`, `quit`); `Event` and `Status` in `app/src/recorder.rs` are what the recorder's `emit` calls report. The app
  silently skips an event it cannot read, so a change of either side changes both.
- **A game that cannot be hooked.** With `auto`, `wants_hook` in `recorder/src/main.rs` drops a hook that never gave a
  picture after a minute beside a working window capture, and tries again for a minute when the window loses its picture
  or has it back. The method `game` never gives up. A `scene` with the same `pid`, method and kind of window is the same
  running game: its captures stay, and only its name, title and `away` change.
- **Away from the game.** With the setting `screen_away`, off by default, `detect::watch` tells when another program has
  been in front on the recorded screen for `SETTLES`, and `scene` carries it as `away`. The recorder then shows the
  screen over the captures of the game, which stay shown: OBS unhooks a game whose capture is hidden. The capture of the
  screen runs only meanwhile, and `mode` in the status is `away`.
- **Recorder settings.** They go as JSON in the first argument: `spawn` in `app/src/recorder.rs` writes them, `Config` in
  `recorder/src/main.rs` reads them. A setting added there is also added to `Config::needs_restart`.
- **The size of the picture.** The app chooses it at each start of the recorder: `picture_size` in `app/src/config.rs` keeps
  the height of the settings and takes the proportions of the recorded screen, at most 4096 wide, or 16:9 if there is
  none. Which screen that is, `Config::picture` in the app and `start` in the recorder must decide alike. A screen that
  changes while recording does not restart the recorder, as that clears the buffer: the picture gets bars until the next start.
- **Heartbeat.** The recorder reports a status every second, and the app restarts it after 30 seconds of silence, so
  nothing may block the recorder's main loop for long.
- **The end of the recorder.** On `quit`, or when its stdin closes, the recorder first finishes the clips it was asked to
  save, and goes on reporting meanwhile, for at most `FINISH`, which is the same in `recorder/src/main.rs` and
  `app/src/recorder.rs`. `Recorder::restart` kills it with its clips. So the app closes only through `Clipper::quit` and
  restarts it through `restart_recorder`: both wait until the clips are in the list, but not longer than `PATIENCE`, nor
  for a recorder that is silent.
- **The log of the recorder.** Runs go on in the same `recorder.log`, so a crash is found before the start that followed
  it; a run without `the recorder ends` or `fatal` crashed or was killed. Paths and titles of clips are not logged. Only the thread of
  `log.rs` touches the files; `log::last` waits for it, a second at most, and is only for when the process is about to end.
- **The moment of a clip.** A clip ends when the hotkey is pressed, not when it is confirmed: `mark` is sent before
  anything else is done, and `save` or `drop` follows with the same `id`.
  The encoder is behind the screen, so the recorder keeps a `Moment` and writes the clip once its last pictures are there.
- **The length of a clip.** A file begins at a keyframe, so it is up to two seconds longer than asked for. The app tells
  what was asked for (`Clip::length`); only the details of a clip tell `secs`, the length of the file, which everything
  that works with the file goes by. A file that came out shorter has no `asked`.
- **Other disks.** With `spare` in `save`, a clip that cannot be written to its folder goes to `Videos\Clipper` or to another
  disk inside the computer, never to one connected by USB or over the network, and `elsewhere` in `saved` tells why. The
  muxer of OBS ends without an error on a full disk, so `is_whole` in `recorder/src/places.rs` checks each file.
- **Saved data.** `clipper.json` and `clips.jsonl` of older versions must still load. `Config` fills missing fields with
  defaults; `Clip` does not, and a line that cannot be read is dropped from the list, so a new field of `Clip` needs
  `#[serde(default)]`. Both keep in `rest` the fields they do not know and write them back, so that a file
  shared with another version loses nothing.
- **Languages.** The tags in `lang::ALL` are written in settings, so they stay.
- **Trimming.** `app/src/mp4.rs` reads only what the recorder's muxer writes: an unfragmented file, one sample
  description per track, an edit list of an optional gap and one stretch. A change of the muxer's arguments is checked
  with `real_cut`. A cut leaves out `udta`, as chapters there are of the whole clip.
- **Pictures of a clip.** `clipper-rec.exe --frames <clip>` is a process of its own beside the one that records. It
  answers each line of JSON (`at`, `w`, `h`) with the size and the picture in binary: `recorder/src/frames.rs` writes
  what `Source` in `app/src/frames.rs` reads. All pictures, those of the buffer too, are in YUV 4:2:0 of BT.709 in the
  full range with even sides, whatever film they are shown on: that is the setting `stock`, applied when drawing.
  Its tags in `Stock::ALL` are written in settings, so they stay, and `color` is kept beside it for older versions.
  Small pictures are always 16:9, in the buffer too: those of
  other proportions come with black bars, never stretched. An open file cannot be renamed or removed, so whatever
  does that first closes the `Making` of the clip.
- **Faces.** Each clip has one picture in `thumbs`, `film::FACE` large, for both the list and the unfolded clip. It is made
  out of the file by `Making` once the clip is saved or trimmed. Older versions kept only a small one: the first time
  such a clip is unfolded, the face is made anew. Others kept only the brightness. Faces without
  colour on a film that needs it, and small ones in the grid, are made anew once they are seen, one at a time.
- **Copies for Discord.** `clipper-rec.exe --shrink <JSON>` is another process of its own: `Job` in
  `recorder/src/shrink.rs` reads what `Shrink::start` in `app/src/shrink.rs` writes, and `Line` there reads what it
  tells. It gives up when its stdin closes. FFmpeg writes much to stderr, so it must not be a pipe that nobody reads.
- **Sound tracks.** The order is mix, game, microphone, Discord, in `TRACKS`, `PEAKS` and the mixer bits of the recorder
  and in the app's `sound`.
- **Version.** It is one whole number, and each release adds one: v1, v2, v3. It is the first number of `version` in the
  root `Cargo.toml`, the other two stay 0, and both crates take it from there. Shown as `v1`.
- **Updates.** A release on GitHub has the tag `v2` and the files `Clipper-v2.zip` and `update.txt`, which `Write-Update` in
  `build.ps1` writes and `read_release` in `app/src/update.rs` reads. Versions that are out there find, check and install
  the next one with their own code, so these names, the format, the key in `app/assets/update.pub`, the folder `Clipper`
  in the archive and the places of `clipper.exe` and `clipper-rec.exe` in it stay. An update replaces whatever lies at the
  top of the archive except the names in `KEPT`: a new file of the user's beside the program is added there. A new version
  counts as working when its recorder reports `ready`; until then the old one waits to be put back.
- **Releases.** `.github/workflows/release.yml` tests, builds and signs on a tag, and leaves a draft that the user
  publishes. Tags are pushed only when the user asks. It has the version of Rust, and that of OBS with the checksum of its
  sources; actions are pinned to a commit.
- **The key of updates.** The private key is outside of the project, in `%USERPROFILE%\.clipper\update.key`. Never read,
  print, copy or commit it, and never make a new one once a release is out.
- **OBS version.** 33.0.3 is fixed in `build.ps1` (with its checksum and the names of its DLLs), in the struct layouts of
  `recorder/src/ffi.rs`, in those of FFmpeg and its DLL names in `recorder/src/frames.rs` and `recorder/src/shrink.rs`, in the muxer's
  arguments and packet header in `recorder/src/buffer.rs`, and in the release workflow. An update checks all of them against the
  OBS sources. The OBS modules are listed in both `build.ps1` and `start` in `recorder/src/main.rs`.
- **CPUI.** `cpui`, `cpui-desktop` and `cpui-test` are pinned to one exact version and change together. `take_over` in
  `app/src/menu.rs` relies on the window class and the messages of the tray in `cpui-desktop`, so an update checks them.

## Code map

Read only the file you need. Update this map in the same step when you add, move or rename a module.

- `app/src/main.rs`: `Clipper`, the state of the app: tray, hotkey, single instance and its arguments (`--background`,
  `--clip`, `--quit`), the recorder's events, saving a clip.
- `app/src/recorder.rs`: the recorder process: start, restart, commands and events.
- `app/src/detect.rs`: the window in front, and whether it is a game (the user's rules, installed games, known apps).
- `app/src/doctor.rs`: the checks of the Doctor and their fixes, as pure functions of `Facts`.
- `app/src/nlu.rs`: length, tags and title out of what is typed when saving; rules only.
- `app/src/popup.rs`: the save window and the note it shrinks into.
- `app/src/menu.rs`: the menu of the icon in the tray, and taking its right click over from CPUI.
- `app/src/panel.rs`: the main window: its pages, the Doctor page and the settings.
- `app/src/clips.rs`: the clips and statistics pages, and what is done with clips and tags.
- `app/src/bin.rs`: finding files in the recycle bin of Windows and putting them back.
- `app/src/trim.rs`: the dialog that trims a saved clip into a new one or in its place.
- `app/src/mp4.rs`: cutting an MP4 file at keyframes without encoding it again.
- `app/src/frames.rs`: pictures out of a saved clip, asked of a process of `clipper-rec.exe`.
- `app/src/shrink.rs`: the small copy of a clip for Discord, asked of a process of `clipper-rec.exe`.
- `app/src/film.rs`: the strip of small pictures, and choosing and keeping the faces of clips.
- `app/src/stock.rs`: the kinds of film that pictures of clips are shown on.
- `app/src/lang.rs`: the current language.
- `app/src/text.rs`: every text of the app in every language.
- `app/src/glow.rs`: caret, selection and highlights of text inputs.
- `app/src/reel.rs`: the film of the latest clips that runs on the statistics page.
- `app/src/roll.rs`: the time with rolling digits.
- `app/src/icon.rs`: drawing the icon, for the app and for `build.rs`.
- `app/src/look.rs`: theme, font and shared widgets. The look is black and white: meaning is told by brightness
  and shape, never by hue. Only pictures of clips may have colour, if the user chooses such a film.
  With the setting `boring` nothing looks like film: what draws one asks `look::boring`. What moves stays.
  What moves goes on a spring without bounce, `Ui::spring` at its usual pace, and stands still with `motion` 0.
- `app/src/config.rs`: settings, the clip list on disk, file names, reading MP4 files.
- `app/src/update.rs`: finding, downloading and installing new versions, and putting the old one back.
- `app/src/net.rs`: downloading over HTTP, SHA-256 and signatures, with what Windows has.
- `app/src/system.rs`: small calls to Windows (autostart, recycle bin, clipboard, disk space).
- `recorder/src/main.rs`: libobs set up, scene and capture choice, encoders, marks, status, the command loop.
- `recorder/src/buffer.rs`: the ring of encoded packets, cutting a clip, writing it through `obs-ffmpeg-mux.exe`.
- `recorder/src/log.rs`: the log: its files and their limit, counting lines that repeat, panics.
- `recorder/src/places.rs`: the folder a clip is written to, and other disks when it is full or out of reach.
- `recorder/src/frames.rs`: `--frames`, decoding pictures of a saved clip with the FFmpeg of OBS.
- `recorder/src/shrink.rs`: `--shrink`, encoding a small copy of a clip with the FFmpeg of OBS.
- `recorder/src/ffi.rs`: the part of libobs the recorder uses, declared by hand.
- `build.rs`: the icon, the version and the name in the files of both programs; both crates build with it.
- `.github/workflows/release.yml`: the release on GitHub.
- `build.ps1`: downloads OBS once, builds, assembles `dist/Clipper` or the archive of a release, collects the licenses of
  the libraries.
- `vendor/`, `dist/`, `target/`: OBS, the built program, Cargo's output (ignored by git).
