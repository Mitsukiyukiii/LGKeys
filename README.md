# LGKeys

A Windows tray app for LG OLED brightness. It uses [LGTV Companion](https://github.com/JPersson77/LGTVCompanion) and checks the level reported by the TV after each change.

## Use

Pair the TV as `Device1` in LGTV Companion. LGKeys expects `LGTVcli.exe` in the default installation folder. Close any older copy before launching `LGKeys.exe`.

- Drag the slider and release to apply, or click a preset. **Refresh** reads the TV without changing it.
- Close the panel or press **Esc** to keep the hotkeys running. Click the sun in the system tray to reopen it.
- **Options** lists shortcut conflicts, lets you toggle **Start at sign-in**, and offers **Exit LGKeys** to release the hotkeys. Right-clicking the tray icon opens the same menu.
- Sign-in startup is optional and uses the current executable path. Turn it off before moving or deleting the app. For a silent launch, use `LGKeys.exe --tray`.

Hold **Ctrl + Alt** and tap a top-row key on a US keyboard. For minimum brightness, press the key left of **1** without Shift.

| Key | Grave / tilde | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 0 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Brightness | 0 | 10 | 20 | 30 | 40 | 50 | 60 | 70 | 80 | 90 | 100 |

## Build

With [Rust](https://rustup.rs/) installed on Windows, run `cargo build --release --locked` and open `target\release\LGKeys.exe`.
