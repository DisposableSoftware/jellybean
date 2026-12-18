# Roadmap

The order of approved work: `planned` requirements, and `partial` ones with a known bug from `/bug`. Change it here when priorities change. `/implement` works through this file: the verification backlog first, then the requirements in the order listed.

1. Playback, in this order (`BRW-4` and `KEY-8` finish with it):
   1. `PKG-16` (libmpv in the build and `src/mpv.rs` linking), then `PLAY-3`, `PLAY-1`, `PLAY-2`, `PLAY-4`: a title plays and can be paused and seeked.
   2. `BRW-7`, `PLAY-5`, `PLAY-7`: resume, and the server hears about it.
   3. `PLAY-6`, `PLAY-9`, `PLAY-10`, `PLAY-11`, `UPD-10`: tracks, idle inhibit, errors, the hint bar, no update while playing.
   4. `BRW-8`, `PLAY-8`, `BRW-9`: series, seasons and episodes, next and previous, mark watched.
   5. `BRW-10`: search.
2. `LOOK-3`: the four Catppuccin palette files.
3. `CONF-6`, `CONF-7`: `[appearance]` keys (`flavor`, `accent`, `opacity`).
4. `LOOK-2`, `LOOK-5`, `LOOK-6`: theme module and the generic scoped `style.css`; the window gets its binary-name class.
5. `LOOK-7`: the user's `style.css`.
6. `LOOK-4`: `flavor = gtk`.
7. `LOOK-8`: selection contrast test.
8. `KEY-5`, `WIN-5`: the `?` shortcut overlay.
9. `INT-42`, `INT-43`: symbolic icon, README shape and Catppuccin credit.
10. Packaging for the Steam Machine: done except the hardware and release checks in the backlog.

These bring the template in line with the [style guide](https://github.com/DisposableSoftware/style-guide). Apps copy the theme module, palette files and `style.css` from the template afterwards, so keep them generic.

## Verification backlog

Built requirements that are not fully verified. Clear these before starting new planned work.

- `KEY-7`: wait for the app menu and the first screen with options.
- `KEY-8`: wait for the player screen.
- `KEY-9`: try a CEC remote on a Steam Machine (`wev` for the key names).
- `ACCT-5`, `ACCT-6`: list servers from a real discovery reply on a LAN.
- `ACCT-10`: Quick Connect against a real Jellyfin server (also the code-expiry status).
- `ACCT-18`: the Steam+X keyboard chord in Game Mode on a Deck.
- `INT-44`: a successful https session.
- `PKG-1`, `PKG-2`: run the AppImage on a Steam Machine and a Steam Deck (GPU renderer, Game Mode, user namespaces).
- `PKG-8`, `PKG-13`, `PKG-14`, `KEY-10`: run the installer on a Deck against a real Steam (the shortcut and art show, Steam closes and restarts, the layout is listed and each button reaches its key).
- `WIN-7`: fullscreen under gamescope in Game Mode on a Steam Machine and a Deck (the aspect ratio fills the screen).
- `BRW-5`, `BRW-6`: drive the 401 and unreachable paths and the cancel through the browse screens.
- `UPD-7`: add a step to `scripts/manual/steam-install.sh`: a rerun of the installer after the app swapped its own AppImage is `already installed`.
- `UPD-8`: restart through Steam on a Steam Machine (Steam keeps tracking the new copy).

