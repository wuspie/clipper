# <img src="app/assets/icon.svg" width="48" align="absmiddle" alt=""> Clipper

[![Release](https://img.shields.io/github/v/release/wuspie/clipper?label=Release&logo=github&logoColor=white&color=black)](https://github.com/wuspie/clipper/releases/latest)
![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-black)
[![License: GPL-3.0](https://img.shields.io/badge/License-GPL--3.0-black)](LICENSE)

Keeps the last minutes of your screen or game in memory<br>and saves them when you press a key.

[Download](https://github.com/wuspie/clipper/releases/latest)

## Use

Unpack the archive and run `clipper.exe`. It stays in the tray.

Press **Alt+F8** and type what happened:

```
fell down the stairs last 3 minutes #funny
```

Clipper finds the length, the tag and the title in it. Without a length it keeps the whole buffer. **Enter** saves the clip.

No time to type? **Ctrl+F8** saves the whole buffer at once and tags the clip `#inbox`. Such clips wait at the top of the list until you give them a name or a tag.

## Good to know

- The clip ends when you press the key, not when you finish typing.
- The game, the microphone and Discord get sound tracks of their own.
- While a game runs, only the game is recorded. A setting, off by default, records the screen whenever the game is not
  in focus.
- If the folder of clips is full, a clip goes to another disk inside the computer. This can be turned off.
- Clips are trimmed without losing quality.
- Clips are shown as a list or as a grid with large pictures.
- Pictures of clips are black and white. The settings have other kinds of film: colour, contrast, sepia, silver and two
  colours. The clips themselves stay as they are.
- Clipper looks a little like a film. If that is too much, the settings have a boring mode.
- A clip is compressed for Discord in one click and lands on the clipboard.
- Settings and the list of clips stay in the folder of Clipper, so it is portable.
- It goes online only to update itself, and that can be turned off.

## Build

Needs Rust and Visual Studio Build Tools with the Windows SDK.

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

## License

[GPL-3.0-or-later](LICENSE). Made with [OBS Studio](https://github.com/obsproject/obs-studio), [CPUI](https://github.com/DEEIX-AI/cpui) and [Inter](https://github.com/rsms/inter).
