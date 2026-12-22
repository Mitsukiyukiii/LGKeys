# LGKeys

Control LG OLED brightness from Windows with global keyboard shortcuts.
LGKeys uses [LGTV Companion](https://github.com/JPersson77/LGTVCompanion) and checks the brightness the TV reports after each change.

## Run

Pair the TV as `Device1` in LGTV Companion. LGKeys expects `LGTVcli.exe` in the default installation folder.
With [Rust](https://rustup.rs/) installed, run this from the project folder on Windows.

```powershell
cargo run --release --locked
```

Hold **Ctrl + Alt** and tap a top-row key on a US keyboard.

| Key | Grave / tilde | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 0 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Brightness | 0 | 10 | 20 | 30 | 40 | 50 | 60 | 70 | 80 | 90 | 100 |

Use the key left of **1** without Shift for minimum brightness.
Minimize the console to keep the shortcuts active. Press **Ctrl + C** in the console to release them.
