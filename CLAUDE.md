# Jellybean

A controller-first Jellyfin client for the Steam Deck and Steam Machine (gamepad and HDMI-CEC remote), playing through libmpv. Display name **Jellybean**, binary `jellybean`, app ID `io.github.DisposableSoftware.Jellybean`.

**What the app does is defined in [`spec/`](spec/README.md).** This file covers how to work on it.

## Spec-first workflow (mandatory)

Every change follows these steps, in order. Three skills run them. `/feature` (`.claude/skills/feature/`) turns a request into spec rows, and `/bug` (`.claude/skills/bug/`) reproduces a bug and finds the spec gap that let it happen. Both end by asking the user to **approve and implement** or **approve the spec only**, and neither writes code itself. `/implement` (`.claude/skills/implement/`) builds what is approved: it works through `spec/roadmap.md`, the verification backlog first and then the listed rows in order, with one commit per requirement.

1. **Spec.** Before touching code, update the relevant `spec/*.md`.
   - **New behaviour or a changed requirement:** add or edit a requirement row. A new row gets the next free ID in its prefix, with status `planned`. If the request is unclear, settle the wording with the user before coding.
   - **Bug fix:** find the requirement the bug breaks. If no requirement covers the behaviour, the bug is a gap in the spec, so add one.
   - **Refactor with no behaviour change:** no spec edit, but it must still pass step 3.
   - Commit the spec change on its own, before the code: `spec: <summary>`.
2. **Code.** Implement only what the spec says. If the code needs behaviour the spec doesn't describe, go back to step 1.
3. **Confirm against the spec.** Before the code commit:
   - Run `cargo test`. It includes `src/spec_tests.rs`, which checks the keybinding and config tables in the spec against the code and `data/config.example.ini`.
   - For every requirement ID touched, verify it as its **Verified by** column says (unit test, or a manual or screenshot check, headless by default). Prefer adding a unit test where one is possible.
   - Re-read the changed code against the requirement text and look for behaviour the spec doesn't mention.
   - Update the row: set the status to `done` (or `partial` with the gap written in), and fill in **Verified by**. Update `roadmap.md` if a planned item landed.
4. **Commit** the code with a `Spec: ID, ID` trailer listing the requirements it implements or affects, and tell the user which IDs were verified and how.

When reporting to the user, say plainly if something could only be partly verified (e.g. the check needs Hyprland and the user had the app open, so the manual test was skipped).

## Commands

```bash
nix develop                    # devshell: cargo, clippy, rustfmt, rust-analyzer, gtk4
cargo run                      # run (inside devshell)
cargo clippy --all-targets -- -D warnings    # must pass
cargo fmt
cargo test                     # unit tests + spec conformance tests
nix build                      # package -> ./result/bin/jellybean (also runs the tests)
nix flake check
git config core.hooksPath .githooks   # once per clone: enables the pre-push release check
```

The flake only sees git-tracked files. Run `git add` on new files before `nix build` or `nix develop`. After adding crates, commit `Cargo.lock`, which `nix/package.nix` reads through `cargoLock.lockFile`. `spec/` is part of the package source, because the spec tests `include_str!` it.

## Code layout

Keep this table current: one line per module, with the spec IDs it implements.

```
src/lib.rs         the non-UI code both binaries share (accounts, address, bindings, discovery, config, homecache, imagecache, jellyfin, mpv, perf)
src/bindings.rs   the key table (BINDINGS), shared; keys.rs re-exports it     KEY-1
src/bin/jellybean-gl/update.rs  the GL app's self-update: updater thread, home button, update screen   GL-24 UPD-12
scripts/manual/gl-update.sh  the GL AppImage updates itself from a fake release server under bwrap   GL-24
src/bin/jellybean-gl/  the renderer experiment (cargo feature gl): SDL3 window, own renderer, text, input, focus, home, library and episode grids, quit card, error panel, player with reports, HUD, title and series pages with their Cast & Crew and More Like This rows (title.rs), option lists, track and subtitle lists, next episode   GL-1 to GL-20, GL-40 to GL-45, GL-100 to GL-109
src/bin/jellybean-gl/  the renderer experiment (cargo feature gl): SDL3 window, own renderer, text, input, focus, home, library and episode grids, quit card, error panel, player with reports, HUD, title and series pages (next-up button, seasons row or episode rows, `Go to series`) with their Cast & Crew row (title.rs), option lists, track and subtitle lists, next episode   GL-1 to GL-20, GL-40 to GL-45, GL-100 to GL-103
src/bin/jellybean-gl/anim.rs  Spring and Tween on one frame clock, follow() for scrollers, ring() slide, appear() fades, the animations switch   GL-90 to GL-95
scripts/manual/gl-anim.sh  scroll offsets between start and end, the ring on the card mid-scroll, animations off   GL-90 to GL-94
src/bin/jellybean-gl/episode_list.rs  the episode list (compact rows under the hero of the focused episode on a season page, full rows on a series page), the hero's crossfade (`EpHero`)   GL-48 GL-49
scripts/manual/gl-series-page.sh  a series always opens its page (one season, no overview, no seasons), `Go to series`, the season hero after each `down`, a mid-fade shot   GL-42 GL-46 to GL-49
src/bin/jellybean-gl/person.rs  the person page (photo, name, birth line, biography, grid of titles, paged) and the stack of pages that `back` walks (Frame, App::trail)   GL-102 GL-103
scripts/manual/gl-cast.sh  Cast & Crew row, person page, five pages deep and back, no titles, no people, a series and an episode, a cast of 40, a long biography   GL-100 to GL-105
scripts/manual/gl-similar.sh  More Like This row: Down through buttons and cast to it, along it, accept and back (no new request), empty, failing and dirty answers, no cast row, series and episode pages, slow posters   GL-106 to GL-109
scripts/manual/gl-images.sh  a library opened with one key and a slow server, no key after: every poster in view is drawn, the loop idles again   GL-104 GL-105
src/bin/jellybean-gl/widgets/  the text field (caret, selection, clipboard, mask, IME composition), buttons, the focus ring   GL-50 GL-51
src/bin/jellybean-gl/screens/mod.rs search.rs signin.rs  pages over home: search, add server, enter address, sign-in, start-up routing and the ended session   GL-52 to GL-55
scripts/manual/gl-overview.sh  long overviews stay in their boxes (hero, title page), `text::Text::shape_block`   GL-80
scripts/manual/gl-text.sh gl-signin.sh  typing with wtype, search, add server, Quick Connect, password, ended session   GL-50 to GL-55
src/bindings.rs   the key table (BINDINGS), the help groups and key labels, shared; keys.rs re-exports it     KEY-1 WIN-5
src/bin/jellybean-gl/screens/shell.rs  the stack of settings, help, server list and cards over home, `App::shell_act`, the effects (`Effect::AddServer`, `SignIn`, `OpenUpdate`), sign-out of the server in use   GL-60 to GL-63 GL-70
src/bin/jellybean-gl/screens/settings.rs help.rs servers.rs ui.rs  settings, keyboard shortcuts, server list, cards and the error panel buttons of the GL app (screens/ui.rs has the shared rows)   GL-60 to GL-63
scripts/manual/gl-settings.sh  menu, settings written to config.ini, help, options, server list, error panel, read-only config   GL-60 to GL-63
scripts/manual/gl-integrate.sh  sign out and in, Switch server, ? and menu in a field, search to title, settings to the next title, fullscreen, the update row   GL-70 to GL-74
docs/release-0.8.0.md  the release notes of 0.8.0 (the GL build ships): what works, what is missing, how to go back, what to report   GL-20 to GL-23
src/bin/jellybean-gl/health.rs  swap failure counter and the display-loss watchdog   GL-111
scripts/manual/gl-orphan.sh  idle and hidden CPU, exit when sway is killed (also while playing)   GL-111
scripts/manual/gl-*.sh  jellybean-gl checks (gl-lib.sh helpers; smoke, browse, series, errors, input, focus-ring, player, perf; appimage-gl.sh runs the image with /nix hidden)   GL
src/cli.rs         --help and --version, before GTK starts                   INT-30, INT-31
src/config.rs      config.ini + keybindings.ini, first-run files, OnceLock   CONF KEY-2
src/keys.rs        keys::BINDINGS, overrides, the shortcut controller, key labels   KEY
src/window.rs      the main window, navigation actions             WIN, KEY-6
src/address.rs     what the user types for a server address                  ACCT-7
src/accounts.rs    device id, servers and tokens in accounts.ini            ACCT-8, ACCT-14, ACCT-15
src/jellyfin.rs    Jellyfin HTTP calls over libsoup (src/jellyfin/tests.rs has a fake server)  ACCT-7 to ACCT-17
src/discovery.rs   LAN discovery over UDP 7359                               ACCT-6
src/self_update.rs  (in the library, both binaries) release check, download, checks, swap, record, restart, Updater  UPD-1 to UPD-10
scripts/manual/browse.sh  sign in to the fake server and walk home, a library and a title, fullscreen  WIN-7 LOOK BRW
scripts/manual/self-update.sh  the real AppImage updates itself from a fake release server  UPD
src/perf.rs        timing lines for scripts/manual/perf.sh (JELLYBEAN_PERF)    PERF-1
scripts/manual/perf.sh  start-up, home, library, focus-move and memory numbers from the fake server  PERF
src/imagecache.rs  the poster cache on disk, the last decoded posters in memory, the decode on a worker thread   PERF-2 PERF-3 PERF-4 PERF-12 PERF-13
src/homecache.rs   the last home rows on disk                                  PERF-9
src/theme.rs       the TV look: scaled CSS, dark scheme, window class                  LOOK-9 to LOOK-12, LOOK-16, LOOK-19, LOOK-20
src/focus_ring.rs  the focus outline and glow of a card, one widget above the whole screen  LOOK-25
scripts/manual/focus-ring.sh  pixel check that the ring shows whole on a grid card and a home card  LOOK-25
src/browse.rs      home, search, library (virtual grid, pages), series, season and title screens, cards, poster jobs, library bar and letter jumps, Continue Watching options   BRW-1 to BRW-15, LOOK-13 to LOOK-18, PERF-4 to PERF-14
src/mpv.rs         the hand-written libmpv binding: async commands, render API, waker  PLAY-3
src/player.rs      the player screen: GtkGLArea, overlay, keys, track list, error screen, reports, buffering line, reconnects  PLAY-1 to PLAY-11 KEY-8, LOOK-20, STRM
src/screensaver.rs  the org.freedesktop.ScreenSaver Inhibit/UnInhibit hold (Game Mode)  PLAY-13
src/jellyfin/playback.rs  PlaybackInfo, the device profile, streams, play reports          PLAY-2 PLAY-7
src/tracks.rs      (in the library, both binaries use it) audio and subtitle names, Jellyfin index to mpv id, first choice, remote subtitle labels, the new file after a download   PLAY-6 PLAY-12 PLAY-15 to PLAY-17
src/jellyfin/subtitles.rs  remote subtitle search and download, the account's rights, the library's save option   PLAY-14 to PLAY-17
scripts/manual/subtitles.sh  Find subtitles against the fake server: results, states, a download, the save note   PLAY-14 to PLAY-17
scripts/manual/player.sh  plays a generated clip from the fake server, drives the keys; fake-screensaver.py is the fake org.freedesktop.ScreenSaver  PLAY PLAY-13
scripts/manual/series.sh  a series, its seasons and episodes, next and previous, mark watched  BRW-8 BRW-9 PLAY-8
scripts/manual/layout.sh  home with focus moved along and back, a long overview (LONG=1)  LOOK-21 LOOK-22
scripts/manual/servers.sh  twelve servers: start-up opens the one in use, the list (Switch server) scrolls with the focus and comes back  LOOK-21 ACCT-19 ACCT-20
scripts/manual/streaming.sh  fault injection (slow, throttled, cut, transcode, bitrate cap) and start-up times  STRM
scripts/manual/real-jellyfin.sh  the app against a real Jellyfin (nixpkgs) with ffmpeg media, behind real-proxy.py; lib-real.sh starts and stops the server  ACCT-10 ACCT-11 ACCT-12 PLAY STRM-6 STRM-7 BRW-8
src/jellyfin/fixtures/  answers recorded from a real Jellyfin, scrubbed of tokens
scripts/manual/search.sh  the Search card, typing, the one request, results, opening one  BRW-10
scripts/manual/library.sh  the library bar, letter jumps, a collection, Continue Watching options, poster fallback, a failing page  BRW-11 to BRW-15 PERF-5 PERF-10
scripts/manual/library-scroll.sh  Down and back Up through a long library, also where under two rows fit: each Up lands one row above, whole rows, the last item is reached (focus read from the perf log)  BRW-2 BRW-16 BRW-17 PERF-5
scripts/manual/unreachable.sh  home from the cache with the server gone, and with no cache: Try again, Switch server, Settings  ACCT-12 ACCT-21
scripts/manual/home-update.sh  the update button on home with a newer release (a local release server)  UPD-3
src/screens.rs     start-up (the server in use, no picker), the screens, the way back through them, the quit card, the server list behind Switch server   ACCT-1 to ACCT-13, ACCT-19 to ACCT-22, KEY-6, LOOK-23
src/settings.rs    the settings screen, live settings, home options             SET-1 to SET-10
src/help.rs        the keyboard shortcuts screen                              KEY-5, WIN-5
scripts/manual/settings.sh  menu, changes written to config.ini, help, read-only symlink  SET KEY-5 WIN-5
src/test_support.rs  warm_up(): register GIO and soup types once (a GLib deadlock in parallel tests)
src/spec_tests.rs  spec ↔ code conformance tests
src/ui_tests.rs    the one test that initialises GTK (keys, window); window tests run only from scripts/manual/unit.sh
scripts/manual/    UI checks (lib.sh helpers; headless.sh runs one in a headless sway)
scripts/release-check.sh  recommended version bump since the last v* tag (spec delta)
scripts/release.sh  bump, commit "Jellybean X.Y.Z", tag, draft notes (no push)
.githooks/pre-push  on a push of main, offers to release
data/              desktop entry, metainfo, icon, config.example.ini +
                   keybindings.example.ini (first-run files)                 CONF-2
                   jellybean.1 (man page, checked by spec_tests)                  INT-32
nix/appimage.nix     the AppImage: closure + Mesa + libmpv + patched AppRun (PKG-1 to PKG-6, PKG-16)
scripts/clean-builds.sh  removes old Jellybean builds: old dist/ images, stale result links, unrooted store paths (dry run unless --yes)  PKG-18
scripts/manual/clean-builds.sh  the cleanup in a fake repo: dry run, --yes, the newest and the rooted stay  PKG-18
scripts/build-appimage.sh  nix build .#appimage into dist/
scripts/install-steamos.sh  the SteamOS one-command installer (curl | bash), ported from Anchorage's  PKG-8 to PKG-14
scripts/release-assets.sh  stages dist/vX.Y.Z/ for a release                    PKG-7
scripts/render-steam-art.sh  draws data/steam/ from tools/steam-art (--check)     PKG-12
tools/steam-art/   generate.py (the icon and Steam art), shell.nix, fonts/ (Inter)       PKG-12
tools/steam-input/ generate.sh writes data/steam-input/jellybean_<type>.vdf         PKG-13
src/art_tests.rs, src/layout_tests.rs   the art and the Steam Input layouts, key by key   PKG-12 PKG-13
scripts/manual/steam-install.sh  the installer against fake Steam, GitHub and Steam folders (steam-install/)  PKG-8 to PKG-14
nix/               package.nix, nixos-module.nix, hm-module.nix              INT-2x
spec/              the specification
```

## Conventions

- Keep the dependency list short. Ask before adding a crate, and prefer GIO/GLib equivalents (`PROD-1`).
- Use async GIO APIs for file I/O. Never block the main loop.
- Avoid strong reference cycles in signal closures: use `glib::clone!` with `#[weak]` for widgets and models.
- Look up gtk4-rs and GTK docs before guessing at APIs, because the bindings change between minor versions. Read the vendored source in `~/.cargo/registry/src/*/gtk4-0.11.*` for exact signatures.
  - https://gtk-rs.org/gtk4-rs/stable/latest/docs/gtk4/
  - https://docs.gtk.org/gtk4/
- To match another app's behaviour, read its source (`nix build nixpkgs#<app>.src`) rather than guessing.
- Comments only when the reason is not obvious.
- Unit tests that use GTK must call `gtk::init()` and skip if it fails, because the `nix build` sandbox has no display. GTK may only be initialised on one thread, so keep GTK checks in one test.
- Every test that touches GIO or libsoup starts with `crate::test_support::warm_up()`. Without it two threads can deadlock inside GLib while registering types, which hung `nix build` for an hour.
- A test that opens a window goes in `ui_tests::gtk` and runs through `scripts/manual/headless.sh scripts/manual/unit.sh`, never on the user's desktop. `cargo test` outside a display skips GTK tests silently, so a green plain run proves nothing about them.
- Commits: `spec: <summary>` for spec changes, a `Spec: ID, ID` trailer on code commits, `BREAKING` in the body for incompatible changes (`scripts/release-check.sh` reads all three). No Claude-Session links in commit messages.

## Releasing

`scripts/release-check.sh` recommends a bump from the commits since the last `v*` tag: major for `BREAKING` or a removed config key or binding, minor when a requirement became `done` or `partial`, patch for other package changes. `scripts/release.sh LEVEL NOTES` bumps `Cargo.toml`, `Cargo.lock`, the metainfo and the man page, runs the tests, commits and tags, and drafts notes; then `git push origin main vX.Y.Z` and `gh release create vX.Y.Z -F NOTES`. With the hook enabled, pushing main offers all of this (`NO_RELEASE_CHECK=1` skips it). `/release` (`.claude/skills/release/`) runs all of this: it pushes main, releases a patch or minor bump without asking, and asks first for a major one. Otherwise ask before pushing.

## Manual testing

Prefer adding a script to `scripts/manual/` (source `lib.sh`, which has the guards below built in) over ad-hoc commands. Each script names the spec IDs it checks. Run it after `nix build`.

### Headless (default)

Run checks with `./scripts/manual/headless.sh ./scripts/manual/<name>.sh`. It starts a headless sway with its own D-Bus session and runtime dir, so it works while the screen is locked or the user has the app open, and never touches their windows. `lib.sh` switches to `swaymsg` when `HEADLESS` is set, so scripts don't change.

- The output defaults to 3840×2160 at scale 2, a common 4K HiDPI setup. Set `HEADLESS_RES` and `HEADLESS_SCALE` to test other scales. Windows float, so they open at their default size.
- Send screenshots (`shot`, into `$OUT`) to the user when a change is visual.
- Headless sway drops the first key after `wtype` loads its keymap; `keys` sends a Shift tap first to absorb it.
- The runner keeps tests out of the user's session. It uses a private bus without portals (a portal started there attaches to the user's compositor and mounts a document portal), temp `XDG_STATE_HOME`, `XDG_CONFIG_HOME`, `XDG_CACHE_HOME`, `XDG_DATA_HOME` and runtime dir, no `$DISPLAY` (a GTK app that misses the headless display can open on the user's desktop through Xwayland), and `GDK_BACKEND=wayland`. The user's `gtk-4.0/settings.ini` comes in through `XDG_CONFIG_DIRS`, so fonts and icons match. Scripts still set their own config and state dirs: never rely on the runner to protect the user's files.
- In headless mode `hyprctl` only answers `cursorpos` (tracked from `wlrctl` moves) and `monitors`; anything else, and `ydotool` (kernel-level input), fails instead of reaching the real session. Pointer clicks at fixed positions don't always register; run those on Hyprland.
- Headless sway is not Hyprland. Use a real Hyprland session (below) for compositor behaviour: window states, focus rules, drag icons.
- `scripts/manual/scales.sh` runs `scale-check.sh` at scales 1, 1.25, 1.5 and 2 by itself (`LOOK-1`).

### On Hyprland

Run `./scripts/manual/<name>.sh` directly.

- Screenshots: `hyprctl clients -j` gives the window geometry, and `grim -g` captures it. Use an `XDG_CONFIG_HOME` in a temp dir to test config variants.
- Check `pidof hyprlock` first: if the screen is locked, grim captures the lock screen. `systemd-inhibit --what=idle` works, because hypridle respects inhibitors.
- New windows don't take focus. Run `hyprctl dispatch 'hl.dsp.focus({ window = "class:io.github.DisposableSoftware.Jellybean" })'` (Hyprland 0.56 uses a Lua config), then send keys with `wtype`. Always check `hyprctl activewindow` first, so keys never land in the user's other apps.
- The Nix wrapper renames the process to `.jellybean-wrapped`, so `pgrep -x jellybean` never matches, and `pgrep -f` matches the test's own shell. Find and kill test windows through `hyprctl clients -j` (`.pid`).
- The app is single-instance. If the user already has it open, a test launch only opens a window in *their* process, and killing that pid closes their windows. Check there are no `io.github.DisposableSoftware.Jellybean` clients before testing, and don't go ahead if there are.
