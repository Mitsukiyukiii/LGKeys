# LGKeys

A Windows tray app for LG OLED brightness. It uses [LGTV Companion](https://github.com/JPersson77/LGTVCompanion) and checks the level reported by the TV after each change.

## Use

Pair the TV as `Device1` in LGTV Companion. LGKeys expects `LGTVcli.exe` in the default installation folder. Close any older copy before launching `LGKeys.exe`.

- Drag the slider and release to apply, or click a preset. The panel shows the requested level and the last confirmed reading. It displays the TV model when available.
- **Refresh** reads the TV. After a timeout or mismatch, **Retry** repeats the last request. Use **Options → Read current brightness** to check without resending.
- Close the panel or press **Esc** to keep the hotkeys running. Click the sun in the system tray to reopen it.
- **Options** lists shortcut conflicts, lets you toggle **Start at sign-in**, and offers **Exit LGKeys** to release the hotkeys. Right-clicking the tray icon opens the same menu.
- Sign-in startup is optional and uses the current executable path. Turn it off before moving or deleting the app. For a silent launch, use `LGKeys.exe --tray`.

Hold **Ctrl + Alt** and tap a top-row key on a US keyboard. For minimum brightness, press the key left of **1** without Shift.

| Key | Grave / tilde | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 0 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Brightness | 0 | 10 | 20 | 30 | 40 | 50 | 60 | 70 | 80 | 90 | 100 |

## Measure window movement

Choose **Options → Profile next drag**, dismiss the prompt and drag the title bar continuously for 3–5 seconds. The report shows move intervals and time spent handling messages and painting. It stays in memory. These measurements cannot establish display or remote streaming latency.

## Build

With [Rust](https://rustup.rs/) installed on Windows, run `cargo build --release --locked` and open `target\release\LGKeys.exe`.
