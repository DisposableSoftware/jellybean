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
