# Window

## Requirements

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `WIN-1` | Starting the app opens a window titled "Jellybean" that shows the server list (`ACCT-1`), at the size from `[window] width` and `height` (`CONF-4`). | done | `scripts/manual/smoke.sh` (title, size, app ID, a second window), `scripts/manual/signin.sh` (screenshot `1-empty-list`: the server list) |
| `WIN-2` | The app is single-instance: starting it again while it runs opens another window in the running process. `new-window` does the same from a window. | done | `scripts/manual/smoke.sh` (`<Ctrl>n` opens a second window in the same pid) |
| `WIN-3` | Every window has the Wayland app ID `io.github.DisposableSoftware.Jellybean`, so compositor window rules match it. | done | `scripts/manual/smoke.sh` (headless: `swaymsg` reports the app ID) |
| `WIN-4` | `close-window` closes the focused window; closing the last window quits the app. `quit` closes every window. | done | `scripts/manual/smoke.sh` |
| `WIN-5` | The shortcut overlay (`KEY-5`) is a hidden panel over the window content, built from the live keybinding table so remaps show. It shows every binding without scrolling at the default size, and any non-modifier key press or click dismisses it and does nothing else. Style guide: layout.md, "Overlays and dialogs". | planned | manual (screenshot, headless) |
| `WIN-6` | A hint bar along the bottom of every screen lists that screen's actions, each as its label and the first key bound to it from the live bindings (`KEY-2`), so remaps show. It never shows a gamepad glyph, because the app sees only keys (`KEY-10`). | done | `scripts/manual/input.sh` (headless sway, screenshots `hint-bar` and `hint-bar-remapped`: `accept = x` shows `X  Select`) |
| `WIN-7` | The window is fullscreen when `[window] fullscreen` is `true`, and by default (`auto`) when the app was started by Steam Game Mode: `GAMESCOPE_WAYLAND_DISPLAY`, `SteamGameId` or `SteamAppId` is set, or `XDG_CURRENT_DESKTOP` is `gamescope`. `false` keeps it a window. Fullscreen takes the whole output at its own aspect ratio (16:9 and 16:10 both fill the screen). | partial: a fullscreen window takes the whole output at 1280×800 (16:10) and 1920×1080; not yet run under gamescope in Game Mode | `window::tests::fullscreen_follows_game_mode_unless_told_otherwise`, `scripts/manual/browse.sh` (`[window] fullscreen = true`: the window is the output's size) |
| `WIN-8` | A new window is 1280×720 logical px (16:9), not 800×600, so a windowed start has the shape of a TV. (`CONF-4` gives the defaults.) | done | `config::tests`, `spec_tests::config_defaults_match_spec`, `scripts/manual/smoke.sh` (1280×720) |
