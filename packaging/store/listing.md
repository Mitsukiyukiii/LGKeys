# Microsoft Store submission draft

Nothing here has been submitted. The name LGKeys is reserved in Partner Center.

## Settings

| Field | Value |
| --- | --- |
| Name | LGKeys |
| Product type | MSIX or PWA app |
| Price | Free |
| Audience | Private, with the tester group |
| Category | Utilities & tools |
| Privacy policy | Link to `PRIVACY.md` on the main branch |
| Age ratings | A utility with no user content, purchases, ads or web browsing. Answer each question from the live questionnaire. |

## Description

Change the OLED pixel brightness of a compatible LG TV from your Windows PC. Use the slider, 11 customizable presets or keyboard shortcuts, and see the level your TV reports after each change.

- Hold Ctrl + Alt and tap a number key to set brightness in steps of 10
- Keep it in the system tray while you work or play
- Start it when you sign in, if you choose
- Connect over your home network with no account
- Free and open source under the MIT license: https://github.com/Mitsukiyukiii/LGKeys

Based on LGTV Companion by Jörgen Persson, which is also MIT licensed. This app is not affiliated with or endorsed by LG Electronics or LGTV Companion.

## Why the app needs runFullTrust

This is a Win32 desktop app. It registers system-wide keyboard shortcuts, shows a system tray icon, finds and controls TVs on the local network, and stores their pairing keys encrypted for the current user. If LGTV Companion is installed, it also reads that app's settings in ProgramData and runs its command-line tool for older TVs. It does not request administrator access.

## Notes for certification

The app needs no other software. LGTV Companion, a separate free app, is optional.

Full testing needs a compatible LG OLED TV on the same network. The panel always opens. With no TV added it says to add one, and with no reachable TV it offers Retry.

To test: open the app, move the slider and release it. Close the panel to keep it in the system tray, then select the TV icon to reopen it. Choose Settings > Exit to quit.

## Still needed

- Package name, publisher ID and publisher display name from the Product identity page, for the package build
- At least one screenshot, taken from the packaged app
- A short video of the app controlling the TV, so reviewers without one can see it work
