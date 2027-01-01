# LGKeys

> [!WARNING]
> **This is a personal project, it is 100% vibe coded, and it is not ready for release.** I don't recommend using it yet. There is no download, things will break or change, and `main` may contain code that has not been tested on a real TV.

LGKeys is a Windows tray app that sets LG OLED TV brightness with a slider and hotkeys, then checks the level the TV reports. That is all it does today. For what might come next, see the [tentative ideas](IDEAS.md).

**Based on [LGTV Companion](https://github.com/JPersson77/LGTVCompanion) by Jörgen Persson.** LGKeys adapts parts of that project and needs it installed and paired with your TV. If you want something finished, use LGTV Companion itself. LGKeys is a separate project and is not affiliated with LG or LGTV Companion. See [Acknowledgments](#acknowledgments).

Unfinished work happens on the [`dev` branch](https://github.com/Mitsukiyukiii/LGKeys/tree/dev) and may not work.

## Use

Pair the TV as `Device1` in LGTV Companion. Keep `LGTVcli.exe` in the default installation folder for fallback. Close any older copy before launching `LGKeys.exe`, which you currently have to [build yourself](#build).

- Drag the slider, or click a shade. The TV follows when you pause or let go. LGKeys checks that the TV took the level and warns you if it did not. The window shows the TV model when available.
- **Advanced** lists what is planned. None of it works yet.
- **Retry** appears if the TV does not respond or keeps another value. It repeats the last request.
- Close the window or press **Esc** to keep the hotkeys running. Click the TV icon in the system tray to reopen it.
- **Settings** has starting at sign-in, appearance, slider snapping, the TV's details, **Disconnect** and **Exit**, which releases the hotkeys. A shade marked **Hotkey in use** means another app has those keys.
- Sign-in startup is optional and uses the current executable path. Turn it off before moving or deleting the app. For a silent launch, use `LGKeys.exe --tray`.

### Hotkeys

By default, hold **Ctrl + Alt** and tap a top-row key on a US keyboard. For minimum brightness, press the key left of **1** without Shift.

| Key | Grave / tilde | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 0 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Brightness | 0 | 10 | 20 | 30 | 40 | 50 | 60 | 70 | 80 | 90 | 100 |

**Ctrl + Alt + plus** and **Ctrl + Alt + minus** move the brightness by 10. Quick taps add up, and the TV only gets the last value.

**Settings → Hotkeys** changes the brightness and the keys of each one, and **Reset** puts either back. Keys need Ctrl, Alt or Win, except F13 to F24, which work alone. **Export** saves your hotkeys, appearance and slider choice to a JSON file you can share or import on another PC.

LGKeys keeps its own copy in `%APPDATA%\LGKeys\LGKeys settings.json`, or in the folder you chose during setup. Neither file holds anything about your TV, its address or its pairing. If a folder you chose goes missing, LGKeys says so and uses the defaults without saving until it is back.

## TV connection

LGKeys uses the existing Device1 pairing and one encrypted WebSocket for OLED pixel brightness (`picture.backlight`), verification and the model label. No separate pairing step or External API option is needed.

Direct mode requires Companion's encrypted connection setting, a private IPv4 address and a matching TV MAC on the same Ethernet or Wi-Fi subnet. Use this on a trusted home network. LGKeys remembers the TV certificate for the life of the process.

If the router changes the address, LGKeys checks the saved address and any matching entries in Windows' local neighbor table when it connects or needs the CLI. If none answers promptly, it also searches the local network for webOS TVs, sending the request twice because Wi-Fi can drop it. It checks the actual hardware address before using a candidate, and allows about three seconds because a TV on Wi-Fi can miss the first check. An ambiguous device, changed certificate or unverified move stops the operation. If the TV is asleep or unreachable, wake it and use **Settings → TV connection → Check now**.

After verifying a move, LGKeys updates only `Device1.IP` in Companion's configuration so the next CLI process uses the same address. It checks for concurrent edits and keeps no second pairing file. If the file is locked or read-only, a verified direct session can still work, but the CLI cannot use a stale address. LGKeys does not restart Companion's service. Reopen any Companion settings window left open during a move before applying edits.

If direct connection setup fails, LGKeys uses the CLI and tries a direct connection again on a later request after 15 seconds. After 30 seconds of inactivity it checks the socket before sending a change. If the connection fails during a write, LGKeys checks the level via the CLI before offering Retry. It never automatically repeats a possibly applied write. Only a matching TV readback verifies a change.

## Build

You need Windows and:

1. [Rust](https://rustup.rs/), with the default MSVC toolchain.
2. The Microsoft C++ build tools and a Windows SDK. The **Desktop development with C++** workload in the Visual Studio installer includes both. The Rust installer offers to set them up if they are missing, and [rustup's guide](https://rust-lang.github.io/rustup/installation/windows-msvc.html) covers the manual steps.

Then run `cargo build --release --locked` and open `target\release\LGKeys.exe`.

The executable is unsigned, so Windows Smart App Control may block it. It can also block the build itself.

Run `cargo test --locked` for offline tests. On a Windows PC with the paired TV already on, `cargo test --locked -- --ignored --exact direct::tests::direct_read_only` checks two brightness reads and a model lookup on the same direct connection. It bypasses CLI fallback and does not change settings.

## License

LGKeys is [MIT licensed](LICENSE). The portions adapted from LGTV Companion keep their own MIT copyright notice, below.

## Acknowledgments

Portions adapted from LGTV Companion v5.7.0 by Jörgen Persson. Copyright (c) 2021-2026 Jörgen Persson. MIT licensed. See the [manifest source and edits](third_party/LGTVCompanion/README.md) and [complete license](third_party/LGTVCompanion/LICENSE). Include that license, the LGKeys license and applicable dependency notices when distributing LGKeys.

The window is built with [Slint](https://slint.dev), used under its [royalty-free license](https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md), and set in [Archivo](https://github.com/Omnibus-Type/Archivo), under the [SIL Open Font License](ui/fonts/OFL.txt).

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg)](https://slint.dev)
