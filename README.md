# LGKeys

A Windows tray app for LG OLED brightness. It uses [LGTV Companion](https://github.com/JPersson77/LGTVCompanion) and checks the level reported by the TV after each change.

## Use

Pair the TV as `Device1` in LGTV Companion. Keep `LGTVcli.exe` in the default installation folder for fallback. Close any older copy before launching `LGKeys.exe`.

- Drag the slider and release to apply, or click a preset. The panel shows the requested level and the last confirmed reading. It displays the TV model when available.
- **Refresh** reads the TV. After a timeout or mismatch, **Retry** repeats the last request. Use **Options → Read current brightness** to check without resending.
- Close the panel or press **Esc** to keep the hotkeys running. Click the sun in the system tray to reopen it.
- **Options** lists shortcut conflicts, lets you toggle **Start at sign-in**, and offers **Exit LGKeys** to release the hotkeys. Right-clicking the tray icon opens the same menu.
- Sign-in startup is optional and uses the current executable path. Turn it off before moving or deleting the app. For a silent launch, use `LGKeys.exe --tray`.

Hold **Ctrl + Alt** and tap a top-row key on a US keyboard. For minimum brightness, press the key left of **1** without Shift.

| Key | Grave / tilde | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 0 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Brightness | 0 | 10 | 20 | 30 | 40 | 50 | 60 | 70 | 80 | 90 | 100 |

## TV connection

LGKeys uses the existing Device1 pairing and one encrypted WebSocket for OLED pixel brightness (`picture.backlight`), verification and the model label. No separate pairing step or External API option is needed.

Direct mode requires Companion's encrypted connection setting, a private IPv4 address and a matching TV MAC on the same Ethernet or Wi-Fi subnet. Use this on a trusted home network. LGKeys remembers the TV certificate for the life of the process.

If the router changes the address, LGKeys checks the saved address and any matching entries in Windows' local neighbor table when it connects or needs the CLI. If none answers promptly, it also searches the local network for webOS TVs, sending the request twice because Wi-Fi can drop it. It checks the actual hardware address before using a candidate, and allows about three seconds because a TV on Wi-Fi can miss the first check. An ambiguous device, changed certificate or unverified move stops the operation. If the TV is asleep or unreachable, wake it and use **Refresh**.

After verifying a move, LGKeys updates only `Device1.IP` in Companion's configuration so the next CLI process uses the same address. It checks for concurrent edits and keeps no second pairing file. If the file is locked or read-only, a verified direct session can still work, but the CLI cannot use a stale address. LGKeys does not restart Companion's service. Reopen any Companion settings window left open during a move before applying edits.

If direct connection setup fails, LGKeys uses the CLI and tries a direct connection again on a later request after 15 seconds. After 30 seconds of inactivity it checks the socket before sending a change. If the connection fails during a write, LGKeys checks the level via the CLI before offering Retry. It never automatically repeats a possibly applied write. Only a matching TV readback verifies a change.

## Measure window movement

Choose **Options → Profile next drag**, dismiss the prompt and drag the title bar continuously for 3–5 seconds. The report shows move intervals and time spent handling messages and painting. It stays in memory. These measurements cannot establish display or remote streaming latency.

## Build

With [Rust](https://rustup.rs/) installed on Windows, run `cargo build --release --locked` and open `target\release\LGKeys.exe`.

Run `cargo test --locked` for offline tests. On a Windows PC with the paired TV already on, `cargo test --locked -- --ignored --exact direct::tests::direct_read_only` checks two brightness reads and a model lookup on the same direct connection. It bypasses CLI fallback and does not change settings.

## Acknowledgments

Portions adapted from LGTV Companion v5.7.0 by Jörgen Persson. Copyright (c) 2021-2026 Jörgen Persson. MIT licensed. See the [manifest source and edits](third_party/LGTVCompanion/README.md) and [complete license](third_party/LGTVCompanion/LICENSE). Include that license and applicable dependency notices when distributing LGKeys.
