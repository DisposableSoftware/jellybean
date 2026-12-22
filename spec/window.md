# Window

## Requirements

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `WIN-1` | Starting the app opens a window titled "Jellybean" that shows the server in use (`ACCT-19`): home, a sign-in or `Add server`, at the size from `[window] width` and `height` (`CONF-4`). | done | `scripts/manual/smoke.sh` (title, size, app ID, a second window), `scripts/manual/signin.sh` (screenshot `1-first-run`: `Add server`), `scripts/manual/browse.sh` (a saved server starts on home) |
| `WIN-2` | The app is single-instance: starting it again while it runs opens another window in the running process. `new-window` does the same from a window. | done | `scripts/manual/smoke.sh` (`<Ctrl>n` opens a second window in the same pid) |
| `WIN-3` | Every window has the Wayland app ID `io.github.DisposableSoftware.Jellybean`, so compositor window rules match it. | done | `scripts/manual/smoke.sh` (headless: `swaymsg` reports the app ID) |
| `WIN-4` | `close-window` closes the focused window; closing the last window quits the app. `quit` closes every window. | done | `scripts/manual/smoke.sh` |
| `WIN-5` | The help screen (`KEY-5`) lists every binding with its current keys, from the live key table so remaps show, in three groups: `Navigate`, `Playback` and `App`. A binding with no key shows `unbound`. `up` and `down` scroll it, `back` closes it, and a binding that is missing from every group fails a test. Style guide: layout.md, "Overlays and dialogs". | done | `help::tests` (every binding is in one group, remaps and `unbound`), `scripts/manual/settings.sh` (screenshots) |
| `WIN-6` | A hint bar along the bottom of every screen listed that screen's actions as key labels. | dropped | the bar took a row of the screen and said what the help screen (`KEY-5`, `WIN-5`) already says; its height now belongs to the page (`LOOK-24`) |
| `WIN-7` | The window is fullscreen when `[window] fullscreen` is `true`, and by default (`auto`) when the app was started by Steam Game Mode: `GAMESCOPE_WAYLAND_DISPLAY`, `SteamGameId` or `SteamAppId` is set, or `XDG_CURRENT_DESKTOP` is `gamescope`. `false` keeps it a window. Fullscreen takes the whole output at its own aspect ratio (16:9 and 16:10 both fill the screen). | partial: a fullscreen window takes the whole output at 1280×800 (16:10) and 1920×1080; not yet run under gamescope in Game Mode | `window::tests::fullscreen_follows_game_mode_unless_told_otherwise`, `scripts/manual/browse.sh` (`[window] fullscreen = true`: the window is the output's size) |
| `WIN-8` | A new window is 1280×720 logical px (16:9), not 800×600, so a windowed start has the shape of a TV. (`CONF-4` gives the defaults.) | done | `config::tests`, `spec_tests::config_defaults_match_spec`, `scripts/manual/smoke.sh` (1280×720) |
