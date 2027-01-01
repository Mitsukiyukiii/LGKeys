# LGKeys

LGKeys is a Windows tray app written in Rust. It adjusts an LG TV's OLED pixel
brightness over the local network. Keep the wording in the window short and
plain. Keep the LGTV Companion attribution and the license notices.

## Where to look

- `ui/panel.slint` draws the main window. The other Slint files cover shared
  controls, Add TV and hotkey editing. `src/win/` connects the UI to Windows,
  the tray, hotkeys and settings. `src/shortcuts.rs` handles imports and exports.
- `src/main.rs` owns panel state and the worker. See `src/backend.rs` for
  requests, `src/direct.rs` for the connection and `src/webos.rs` for TV messages.
- `src/add.rs`, `src/tvs.rs` and `src/store.rs` handle discovery, choice and
  pairing. `src/lan.rs` and `src/recovery.rs` locate a TV that moved.
  `src/companion.rs` reads optional LGTV Companion settings.
- `packaging/` holds the installer, MSIX tooling and tests. Keep the uninstall
  ID stable. Installer tests change the machine and belong on disposable CI runners.

## Build and check

Start from `dev`. Use a `claude/...` topic branch for Windows packaging CI.
Keep `main` for tested changes approved by the maintainer. Ask before a release.

Enable the staged-file check once per clone with `git config core.hooksPath .githooks`.
Keep images under `docs/images/`. Check the diff for private data as well.

On Windows with Rust MSVC and the C++ build tools, run these commands from
the repo root. See the README for prerequisites.

```powershell
cargo build --release --locked
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The normal tests run offline. On Windows they render sample views in
`target/screens/`. Use made-up TV data in tests and screenshots.

## Behaviors to preserve

- After a write that might have arrived, read the level back. Never resend
  automatically. Only a matching read counts as success. Keep rapid slider
  changes grouped and wait 400 ms after the last relative hotkey press.
- Match the TV by MAC address. Confirm its hardware before using a saved key.
  Keep discovery on the local subnet, allow time for a second ARP request and
  keep the TV certificate pinned for the session.
- Changing TVs drops queued changes. Ignore late results for the previous TV.
  Leave Companion's files alone and never pair a TV it already knows.
- Keep pairing keys encrypted per Windows user. Keep all TV data out of app
  settings and exports. If a chosen settings folder goes away, use defaults in
  memory until it returns. Never log real keys, addresses or personal details.

## Real TVs

Get permission before running live tests. Pair only with the owner present.
Use one PC and one tester at a time. Read values first and restore them
afterward. Never power off, change inputs, reset, update, open the service
menu or write calibration settings during tests.
