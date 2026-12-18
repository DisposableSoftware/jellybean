# Roadmap

The order of approved work: `planned` requirements, and `partial` ones with a known bug from `/bug`. Change it here when priorities change. `/implement` works through this file: the verification backlog first, then the requirements in the order listed.

1. `LOOK-3`: the four Catppuccin palette files.
2. `CONF-6`, `CONF-7`: `[appearance]` keys (`flavor`, `accent`, `opacity`).
3. `LOOK-2`, `LOOK-5`, `LOOK-6`: theme module and the generic scoped `style.css`; the window gets its binary-name class.
4. `LOOK-7`: the user's `style.css`.
5. `LOOK-4`: `flavor = gtk`.
6. `LOOK-8`: selection contrast test.
7. `KEY-5`, `WIN-5`: the `?` shortcut overlay.
8. `INT-42`, `INT-43`: symbolic icon, README shape and Catppuccin credit.
9. Packaging for the Steam Machine: done except the hardware and release checks in the backlog.

These bring the template in line with the [style guide](https://github.com/DisposableSoftware/style-guide). Apps copy the theme module, palette files and `style.css` from the template afterwards, so keep them generic.

## Verification backlog

Built requirements that are not fully verified. Clear these before starting new planned work.

- `KEY-7`: wait for the app menu and the first screen with options.
- `KEY-8`: press `Shift+N` and `Shift+P` on a keyboard, and the next and previous keys on a CEC remote, while an episode plays.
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
- `PLAY-2`, `PLAY-6`, `PLAY-7`, `BRW-7`, `BRW-8`: play from a real Jellyfin server: a direct play, a transcoded (HLS) title, an external subtitle file, the watched state after the end, a series from a real library.
- `PLAY-3`: hardware decoding (`hwdec-current`), sound and the 5 s first-frame time on a Steam Machine and a Deck; the same from the AppImage (`PKG-16`).
- `PLAY-10`: a file that fails midway keeps its position and offers `Try again`.

