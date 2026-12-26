<div align="center">

<img src="app/assets/icon.svg" width="96" alt="">

# Clipper

Keeps the last minutes of your screen or game in memory<br>and saves them when you press a key.

[Download](https://github.com/wuspie/clipper/releases/latest)

</div>

## Use

Unpack the archive and run `clipper.exe`. It stays in the tray.

Press **Alt+F8** and type what happened:

```
fell down the stairs last 3 minutes #funny
```

Clipper finds the length, the tag and the title in it. Without a length it keeps the whole buffer. **Enter** saves the clip.

## Good to know

- The clip ends when you press the key, not when you finish typing.
- The game, the microphone and Discord get sound tracks of their own.
- Clips are trimmed without losing quality.
- Settings and the list of clips stay in the folder of Clipper, so it is portable.
- It goes online only to update itself, and that can be turned off.

## Build

Needs Rust and Visual Studio Build Tools with the Windows SDK.

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

## License

[GPL-3.0-or-later](LICENSE). Made with [OBS Studio](https://github.com/obsproject/obs-studio), [CPUI](https://github.com/DEEIX-AI/cpui) and [Inter](https://github.com/rsms/inter).
