# Roadmap

The order of approved work: `planned` requirements, and `partial` ones with a known bug from `/bug`. Change it here when priorities change. `/implement` works through this file: the verification backlog first, then the requirements in the order listed.

1. `LOOK-3`: the four Catppuccin palette files.
2. `CONF-6`, `CONF-7`: `[appearance]` keys (`flavor`, `accent`, `opacity`).
3. `LOOK-2`, `LOOK-5`, `LOOK-6`: theme module and the generic scoped `style.css`; the window gets its binary-name class.
4. `LOOK-7`: the user's `style.css`.
5. `LOOK-4`: `flavor = gtk`.
6. `LOOK-8`: selection contrast test.
7. `KEY-5`, `WIN-5`, `SET-1` to `SET-10`, `CONF-11` to `CONF-13`, `PLAY-12`: the settings screen and the help screen (`spec/settings.md`).
8. `INT-42`, `INT-43`: symbolic icon, README shape and Catppuccin credit.
9. Packaging for the Steam Machine: done except the hardware and release checks in the backlog.

These bring the template in line with the [style guide](https://github.com/DisposableSoftware/style-guide). Apps copy the theme module, palette files and `style.css` from the template afterwards, so keep them generic.

## Verification backlog

Built requirements that are not fully verified. Clear these before starting new planned work.

- `KEY-7`: wait for the app menu and the first screen with options.
- `KEY-8`: press `Shift+N` and `Shift+P` on a keyboard, and the next and previous keys on a CEC remote, while an episode plays.
- `KEY-9`: try a CEC remote on a Steam Machine (`wev` for the key names).
- `ACCT-5`, `ACCT-6`: list servers from a real discovery reply on a LAN.
- `ACCT-10`: the status a real Jellyfin gives for an expired Quick Connect code (the rest is verified against a real server by `scripts/manual/real-jellyfin.sh`).
- `ACCT-18`: the Steam+X keyboard chord in Game Mode on a Deck.
- `INT-44`: a successful https session.
- `PKG-1`, `PKG-2`: run the AppImage on a Steam Machine and a Steam Deck (GPU renderer, Game Mode, user namespaces).
- `PKG-8`, `PKG-13`, `PKG-14`, `KEY-10`: run the installer on a Deck against a real Steam (the shortcut and art show, Steam closes and restarts, the layout is listed and each button reaches its key).
- `WIN-7`: fullscreen under gamescope in Game Mode on a Steam Machine and a Deck (the aspect ratio fills the screen).
- `BRW-5`, `BRW-6`: drive the unreachable path and the cancel through the browse screens (the 401 at sign-in is driven against a real server).
- `UPD-7`: add a step to `scripts/manual/steam-install.sh`: a rerun of the installer after the app swapped its own AppImage is `already installed`.
- `UPD-8`: restart through Steam on a Steam Machine (Steam keeps tracking the new copy).
- `BRW-9`, `STRM-8`, `PLAY-5` on an item with a bitmap subtitle: `scripts/manual/real-jellyfin.sh` has no PGS file and does not drive mark watched; the HEVC title, the unicode title and a title with no image are in its library but not yet played or checked by it.
- `PLAY-3`: hardware decoding (`hwdec-current`), sound and the 5 s first-frame time on a Steam Machine and a Deck; the same from the AppImage (`PKG-16`).
- `PLAY-14` to `PLAY-17`: search and download against a real server with the OpenSubtitles plugin installed and a library with `Save subtitles with media` on and off: the provider names and ratings in the list, the file next to the video, how long the refresh takes, and whether Jellyfin renumbers the streams (the new track is picked by language, `PLAY-16`).
- `PLAY-10`: a file that fails midway keeps its position and offers `Try again`.
- `PLAY-13`, `PLAY-9`: on a Steam Machine in Game Mode, play a title past the dim and suspend timers (set them to 1 minute) with and without a helper that owns `org.freedesktop.ScreenSaver` (DeckyInhibitScreenSaver). Check with `busctl --user list | grep ScreenSaver` and `dbus-monitor` that `Inhibit` arrives, and whether Steam then holds off dimming. If stock SteamOS stays dim, the fix is on the SteamOS side, not in the app.


## 1.0 definition

Jellybean 1.0 is a couch app: a user signs in once, finds something in seconds, and it plays without stalls. Three bars, in this order:

1. **Solid streaming.** A title starts within 3 s on a LAN, seeks within 1 s, and never freezes the UI. A bad network shows buffering, then recovers or says why not; it never leaves a black screen. Direct play where possible; a transcode (HLS, with a bitrate cap the user can set) when the server or network needs it. Tested against throttled, flaky and refusing fake servers.
2. **Snappy.** Cold start to the first screen under 1 s on a Deck; focus moves within one frame; posters appear from a disk cache, not the network; nothing on the main loop waits on I/O, libmpv or the network. Libraries of thousands of items scroll smoothly (paging past 200).
3. **Slick.** A designed TV look beyond the first-cut cards: backdrops and hero art, Next Up and Latest rows, a considered title page, motion that is fast and gentle (focus, page changes), loading skeletons instead of `Loading…`, a player overlay worth looking at. Style guide rules still win where they apply.

Not in 1.0: music, Live TV, downloads, profiles, admin.

Workstreams (one owner each; keep commits small and spec-first):
- **Streaming** (`src/player.rs`, `src/mpv.rs`, `src/jellyfin/playback.rs`): `STRM` rows.
- **Performance** (`src/jellyfin.rs`, `src/browse.rs` data paths, caches, start-up): `PERF` rows.
- **Design** (`src/theme.rs`, widget layout in `src/browse.rs` and the player overlay's looks): `LOOK` rows.
