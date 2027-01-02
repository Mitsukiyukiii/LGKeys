# LGKeys

> [!IMPORTANT]
> **Pre-release for testing.** LGKeys has been tested on an LG G5. Other models may behave differently. Please [report problems](https://github.com/Mitsukiyukiii/LGKeys/issues) with your LGKeys version and TV model. Leave out network addresses and pairing keys.

LGKeys is a Windows tray app that adjusts your LG OLED TV’s brightness with a slider or keyboard shortcuts. It reads the brightness back from the TV to check that the change worked.

**Based on [LGTV Companion](https://github.com/JPersson77/LGTVCompanion) by Jörgen Persson.** Parts of LGKeys are adapted from its code. LGKeys is a separate project and is not affiliated with LG or LGTV Companion. See [Acknowledgments](#acknowledgments).

## Install and uninstall

For 64-bit Windows 10 (version 2004 or later) and Windows 11, open [Releases](https://github.com/Mitsukiyukiii/LGKeys/releases) and look under **Assets**. If no build is listed yet, you can [build from source](#build).

| Download | How to use it |
| --- | --- |
| **Setup** (`-setup-x64.exe`) | Recommended. Run the installer for your Windows account. LGKeys itself needs no administrator rights. |
| **Portable** (`-portable-x64.zip`) | Extract the whole ZIP, keep the Licenses folder beside `LGKeys.exe`, and run the app. |

Both downloads are unsigned. Windows may warn you or block the app.

### Setup options

- You choose where LGKeys is installed and where it saves its settings.
- You can add [LGTV Companion](https://github.com/JPersson77/LGTVCompanion), which is off by default. It turns the TV on and off with the PC, and lets LGKeys control older TVs that have no encrypted connection. Setup uses its official winget package, and Windows asks for administrator approval for that part only.
- LGKeys and LGTV Companion are separate entries under **Installed apps** in Windows Settings. Removing LGKeys asks whether to delete your settings and saved TVs too, and keeps them unless you say yes. It never touches LGTV Companion.

For a silent install, run the setup file with `/VERYSILENT /SUPPRESSMSGBOXES`. Add `/DIR="path"` or `/SETTINGSDIR="path"` to choose the folders, `/TASKS=startup` to start LGKeys at sign-in, and `/INSTALLCOMPANION` to add LGTV Companion.

Unfinished work happens on the [`dev` branch](https://github.com/Mitsukiyukiii/LGKeys/tree/dev) and may not work.

## Use

If another copy is running, right-click its tray icon and choose **Exit LGKeys** before opening `LGKeys.exe`.

- Drag the slider or use the arrow keys. The TV follows when you pause or let go. LGKeys checks that the TV took the level and warns you if it did not. Use the cog to open or close Settings.
- The slider snaps to steps of 10 by default. In **Settings → Options**, type a step from 1 to 100 or turn off **Snap slider** for a smooth track without ticks. Hold **Shift** while dragging to temporarily reverse snapping. Both ends stay reachable, and hotkeys keep their own steps.
- **Options** includes sign-in startup, appearance, settings files and **Exit**. **About** includes feedback and planned features.
- **Retry** appears if the TV does not respond or keeps another value. It repeats the last request.
- Close the window to keep shortcuts running in the tray. **Esc** backs out of an edit or Settings and closes the compact window to the tray. Click the TV icon in the system tray to reopen it.
- Sign-in startup is optional and uses the current executable path. Turn it off before moving or deleting the app. For a silent launch, use `LGKeys.exe --tray`.

### Shortcuts

By default, hold **Ctrl + Alt** and tap a top-row key on a US keyboard. For minimum brightness, press the key left of **1** without Shift.

| Key | Grave / tilde | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 0 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Brightness | 0 | 10 | 20 | 30 | 40 | 50 | 60 | 70 | 80 | 90 | 100 |

**Ctrl + Alt + plus** and **Ctrl + Alt + minus** move the brightness by 10. Quick taps add up, and the TV only gets the last value.

In **Settings → Shortcuts**, choose a tile to edit the level or step size and its shortcut. Click **Edit** to record a key, or **Choose input** to pick one. **Test shortcut** applies it to your TV. An exclamation mark means the shortcut is in use. You can swap conflicting shortcuts, reset a value or key, and undo edits.

**Default modifiers** change all linked shortcuts together. A dot marks a separate binding. Media buttons and F13–F24 can work alone. Ordinary keys need Ctrl, Alt or Win to keep everyday typing available. Windows or another app may already use a shortcut.

**Options → Export** saves your shortcuts, appearance and slider choices to a JSON file. Older builds may not recognize media buttons.

LGKeys keeps its own copy in `%APPDATA%\LGKeys\LGKeys settings.json`, or in the folder you chose during setup. Neither file holds anything about your TV, its address or its pairing. If a folder you chose goes missing, LGKeys says so and uses the defaults without saving until it is back.

## TV connection

Choose **Add TV** on first launch or in **Settings → TV connection**. Choose **Pair** next to your TV and accept LGKeys with the TV remote. If your TV isn't listed, enter its IP address and choose **Find**. Use **Switch TV** to choose a saved TV or select it again to reconnect.

Under **TV connection**, type an optional **Alias** and press Enter or click away. Clear it to use the original name. **Network details** shows the TV’s IP and MAC addresses.

**PC display** shows the HDMI port this PC connects to. LGKeys reads it from Windows when there’s one saved TV and one active LG TV display with a direct HDMI connection. It shows **Unknown** if there are multiple TVs or the port can’t be determined. This is a best guess because Windows can give different TVs the same name. LGKeys never switches inputs. Brightness control uses the network and can work without a video cable.

Aliases stay on this PC under the current Windows account in `HKCU\Software\LGKeys\TVLabels`. They follow the TV’s hardware address and are excluded from settings files. LGKeys ignores older manual display labels and doesn’t save detected ports.

LGKeys automatically uses existing LGTV Companion pairings. It only reads Companion's settings, and is tested with the format of versions 5.7.0 and 6.0.0. A TV in both places shows once. LGKeys prefers its own pairing. If that pairing is lost, select the same TV again to use its existing Companion pairing. **Paired with** in Settings shows which pairing is in use. A TV marked **Via Companion** in search doesn't need a second pairing.

- **Where pairings are kept:** `%LOCALAPPDATA%\LGKeys\TVs.json`. Windows encrypts the keys for your account, so another account or PC has to pair again. They are never part of the settings file.
- **If the address changes:** LGKeys looks for the TV by its hardware address (MAC) on every connected network, and remembers where it found it. It sends the pairing key only to an address with that hardware. The TV has to be on the same local network as the PC.
- **If a pairing is lost**, open **Settings → TV connection**. Use **Pair again** for a lost LGKeys pairing, or check the TV in LGTV Companion if it was paired there. LGKeys stops using a key the TV has rejected.
- **Several PCs:** each one has its own pairing. The last change wins, and an open window shows a change made elsewhere within a few seconds.
- **Changes are never repeated by themselves.** If the connection drops during one, LGKeys connects again and reads the level before offering **Retry**.
- **Older TVs** without an encrypted connection work only through LGTV Companion's own tool, and only the ones added there.

Use this on a home network you trust. LGKeys accepts the TV's own certificate and remembers it until you exit.

## Build

Before contributing, run `git config core.hooksPath .githooks` once per clone. The hook checks staged files. Keep images in `docs/images/` and leave out build output, apps, installers, archives and files over 1 MB. It flags some likely TV pairing keys. Always check the diff for private details yourself.

You need Windows and:

1. [Rust](https://rustup.rs/), with the default MSVC toolchain.
2. The Microsoft C++ build tools and a Windows SDK. The **Desktop development with C++** workload in the Visual Studio installer includes both. The Rust installer offers to set them up if they are missing, and [rustup's guide](https://rust-lang.github.io/rustup/installation/windows-msvc.html) covers the manual steps.

Then run `cargo build --release --locked` and open `target\release\LGKeys.exe`.

### Versioning

LGKeys uses `major.minor.patch`. A patch fixes a bug, a minor release adds
compatible features, and a major release marks a compatibility break. The
0.x series is still in development. Each published build gets a new number,
including builds marked as pre-releases on GitHub.

For maintainers, `./packaging/bump-version.ps1 minor -WhatIf` previews the
next minor version. Use `major`, `minor` or `patch` without `-WhatIf` to
update the Cargo manifest and lockfile. The app, Windows file properties,
installer and portable ZIP use that version. The command never publishes
anything or changes the download pinned in `install.ps1`.

### Testing

Run `cargo test --locked` for offline tests. Three more tests need a real TV that is on. They use a temporary folder instead of your saved TVs:

- `cargo test --locked -- --ignored --exact --nocapture direct::tests::live_read_only` searches, connects to a TV paired in LGTV Companion and reads its level and model.
- `direct::tests::live_brightness_round_trip` makes three small brightness changes, checks each one and restores the level.
- `direct::tests::live_pairing` makes the TV ask whether to accept LGKeys. Set `LGKEYS_TEST_DATA` to an empty folder first.

## License

LGKeys is [MIT licensed](LICENSE). The portions adapted from LGTV Companion keep their own MIT copyright notice, below.

## Acknowledgments

Portions adapted from LGTV Companion v5.7.0 by Jörgen Persson. Copyright (c) 2021-2026 Jörgen Persson. MIT licensed. See the [manifest source and edits](third_party/LGTVCompanion/README.md) and [complete license](third_party/LGTVCompanion/LICENSE). Include that license, the LGKeys license and applicable dependency notices when distributing LGKeys.

The window is built with [Slint](https://slint.dev), used under its [royalty-free license](https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md), and set in [Archivo](https://github.com/Omnibus-Type/Archivo), under the [SIL Open Font License](ui/fonts/OFL.txt).

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg)](https://slint.dev)
