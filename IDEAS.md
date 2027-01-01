# Tentative ideas

These are ideas for [LGKeys](README.md), not promises. Nothing here has a date, and any of it may change or be dropped. Many items depend on what a particular TV model supports.

Today LGKeys only controls OLED brightness and shows the TV model.

## Likely first goal

- [ ] A ready-to-run download: a portable executable, plus an installer and uninstaller

## Finding the TV

- [ ] More reliable recovery when the TV's IP address changes
- [ ] Find every LG TV on the network and pick one
- [ ] Pair inside LGKeys, without setting it up in LGTV Companion first
- [ ] Work out which TV is connected over HDMI, then ask for confirmation
- [ ] Support several TVs

## Picture

- [ ] Picture mode switcher for SDR, HDR and Dolby Vision
- [ ] Contrast, black level, color, sharpness and color temperature
- [ ] HDR tone mapping, peak brightness and dynamic contrast
- [ ] Motion settings
- [ ] Advanced white balance and color adjustments
- [ ] Saved profiles
- [ ] Undo, and restore of earlier values

## Gaming, inputs and sound

- [ ] Gaming panel: Game Optimizer, instant response, FreeSync and black stabilizer
- [ ] HDMI input switching, labels and PC mode
- [ ] Volume, mute, sound mode and sound output

## Convenience

- [ ] Advanced controls in the window
- [ ] Custom hotkeys
- [ ] Turn the screen off without powering down the TV
- [ ] Profiles that switch by app or time of day
- [ ] On-screen remote and app launcher
- [ ] Live updates when a setting is changed with the TV remote
- [ ] Optional local MCP server, so AI assistants can read and set brightness. It would be off by default.

## Calibration, much later

- [ ] Guided calibration by eye with test patterns
- [ ] Automatic color calibration with a calibrated USB colorimeter, as its own guided step-by-step process. This would be a large project, and writing bad calibration data could damage a TV. An ordinary webcam is probably not accurate enough.

## Risky and undecided

If these are added at all, they would be off by default.

- [ ] Raw requests for undocumented settings
- [ ] Service menu and panel protection settings (TPC and GSR)
