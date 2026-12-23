# Renderer experiment (`GL`)

An experiment, on the branch `custom-renderer`. It will not ship as it is. The question: should Jellybean draw its own UI (SDL3 window and input, one OpenGL context shared with libmpv, a small retained renderer) instead of GTK 4? GTK gives the app a virtualized GridView, CSS, text layout and focus handling for free, and those are also its buggiest parts (focus and z-order quirks, scroll snapping, the focus ring on a separate layer). This file says what a thin vertical slice must do and how it is judged. The comparison and the recommendation are at the end, filled in from measurements.

The slice is a second binary, `jellybean-gl`, behind the cargo feature `gl`. The GTK binary stays the default and does not change. The slice shares the non-UI code (`src/jellyfin*`, `accounts`, `config`, `imagecache`, `homecache`, `keys`, `mpv`, `perf`) through a library target.

Nothing here changes the behaviour of the shipped app. The `GL` rows apply to `jellybean-gl` only. Behaviour that is copied from the GTK app keeps the GTK requirement ID in its row.

## Dependencies (approved categories only)

| Need | Crate | Why |
|------|-------|-----|
| Window, GL context, input, gamepad | `sdl3` 0.23 over system SDL3 (pkg-config, `pkgs.sdl3`) | The safe wrapper has the event loop, window and gamepad types; `sdl3-sys` alone would repeat them as unsafe C. It links the system SDL3, so the Nix package supplies it. |
| GL functions | `glow` | A thin, safe-ish loader over `SDL_GL_GetProcAddress`. No code generation. |
| Text | `cosmic-text` (no `fontconfig` feature, `swash` rasteriser) | Shaping (kerning, ligatures, bidi), line breaking, ellipsis and font fallback are the hard parts of text. `fontdue` or `ab_glyph` only rasterise: shaping, wrapping and ellipsis would be our own code, and a Jellyfin library has titles in every script. Without the `fontconfig` feature it needs no system fonts: the app bundles Inter (`tools/steam-art/fonts`), which SteamOS needs anyway. |

Image decoding stays what `imagecache` does today (GdkTexture on a worker thread); the slice only reads the decoded pixels back. No other crate is added.

## Requirements

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `GL-1` | `jellybean-gl` opens an SDL3 window on Wayland with an OpenGL 3.3 core context, vsync on. The window is 1280×720 logical px (`WIN-8`) unless `--fullscreen` (or `[window] fullscreen = always` in config) is set. The drawable is sized in physical pixels and the UI scale follows the window height as in `LOOK-10`, so a 4K window shows the layout of a 720p one. | partial: works at 1280×720 scale 1, 2560×1440 scale 2 (a 1280×720 window on a scale-2 output) and 3840×2160 fullscreen, in headless sway on an NVIDIA GPU; the `auto` fullscreen mode (Game Mode) is not wired; not seen in gamescope or on a TV | `scripts/manual/gl-smoke.sh` (screenshots at the three sizes looked at), `theme::tests::the_scale_follows_the_height_like_the_gtk_app` |
| `GL-2` | The renderer draws rounded rectangles (fill, optional border), soft shadows or glows, linear gradients, textured rounded images with cover-fit, text and clip rectangles. A frame is built from a scene (a list of draw commands) and drawn in as few draw calls as the clip and texture changes allow. | done: one shader (signed-distance shapes), batches broken only by a picture or a clip; clips are axis-aligned rectangles (no rounded clip) | `gfx::gl_tests` (batching, clip culling, scale about a point; runs on an offscreen SDL GL context), screenshots |
| `GL-3` | Text is shaped by cosmic-text from the bundled Inter font, rasterised to a glyph atlas on the GL thread and drawn as textured quads at the pixel grid of the window. It supports weight 400, 700 and 800, a size in logical px times the UI scale, and ellipsis at a given width on one line. Kerning and ligatures come from the shaper; no glyph is raster-scaled. | partial: kerning, three weights, ellipsis and two-line wrap checked, hinting on, text crisp at 1280×720 and 3840×2160; only Inter is loaded, so a title in a script Inter lacks (CJK, Arabic) has no fallback font and was not tried; the focused card's text is scaled 1.04 as a quad, so it is slightly soft | `text::tests` (font found, ellipsis inside its width, wrap to two lines, kerning of AV, weights), screenshots at both sizes looked at |
| `GL-4` | Colours and sizes come from `src/theme.rs` and `spec/design.md`: the Catppuccin mocha palette, the type scale (56, 40, 32, 26, 20), the focus outline (4 px, 2 px gap, `mauve`), the glow and the 1.04 scale. | partial: palette, card sizes, outline, glow, scale and the 120 ms ease match; the watched check chip, the Search card and the hero's chips are not drawn | `theme::tests::the_palette_and_sizes_are_those_of_the_gtk_theme` (reads `src/theme.rs`), screenshots against the GTK app's |
| `GL-5` | Posters and backdrops are fetched by the shared `jellyfin::Client` and the disk cache of `imagecache` (`PERF-2`), decoded on a worker thread (`PERF-12`) to RGBA and uploaded to a GL texture on the GL thread, at most a few per frame so a burst of uploads cannot stall a frame. Textures of cards far off screen are freed (an LRU of at most 96). | done: 3 uploads a frame, 6 requests at a time, only pictures still on screen are fetched; 96 textures at most (81 to 96 seen) | `gl-perf.sh` (frame times with uploads, textures counted in the log), `gl-browse.sh` |
| `GL-6` | Input comes from SDL: keyboard keys and gamepad buttons become the app's actions (`up`, `down`, `left`, `right`, `accept`, `back`, `menu`, `next`, `previous`). Keyboard keys follow `bindings::BINDINGS` and the overrides of `keybindings.ini` (`KEY-1`, `KEY-2`, `KEY-4`). A gamepad maps D-pad and left stick to the directions (a stick repeats at the rate of a held key), A to accept, B to back, Start to menu, shoulder buttons to previous and next. | partial: keys, CEC raw codes (by their evdev number), overrides, buttons and the stick repeat unit-tested; keys and an SDL virtual gamepad driven end to end in headless sway; no real gamepad, no real CEC remote | `input::tests` (every default binding parses, overrides, raw codes, buttons, stick), `scripts/manual/gl-browse.sh` (keys), `scripts/manual/gl-input.sh` (virtual pad) |
| `GL-7` | Focus is owned by the app, not by the toolkit: the focused element is one id in the scene. Directional moves choose the nearest element in that direction by real layout (grid-aware: down from a card goes to the card below, the last row's missing cells go to the last card, up and down keep the column). Focus is never lost: a move with nothing in that direction keeps the focus where it is, and a screen always has a focus. | done | `nav::tests`, `app::tests::the_grid_moves_like_the_geometry_says` (index moves equal the geometric answer for 250 cards), `gl-browse.sh` |
| `GL-8` | Home (`BRW-1`, `LOOK-13`): a hero (backdrop of the focused item under a scrim, title, year and run time, two lines of overview) and rows below it, scrolled vertically with the focused row: Continue Watching (landscape cards with a progress bar), Libraries, Latest. Each row scrolls sideways to keep the focused card in view. `accept` on a library opens it. | done: Continue Watching, Next Up, Recently Added and Libraries (without the Search card), the hero fades its backdrop in; a title plays on `accept` | `gl-browse.sh` (focus read from the app's log), screenshots |
| `GL-9` | The library grid (`BRW-2`, `BRW-11`, `BRW-17`): a heading and the Sort, Order and Show buttons on one line, then the posters in as many columns as fit (7 at 1280 logical wide, `BRW-2`), a title and year under each. The grid loads in pages of 100 (`PERF-5`) as the focus nears the end. The view moves in whole rows, instantly, with the focused row wholly in view (`BRW-17`). The three buttons are focusable and cycle their value on `accept`. `back` returns to home. | partial: 7 columns and two whole rows at 1280×720, whole-row snapping, paging, the bar and the sort reaching the server all checked; the shoulder buttons jump a screen of rows (not the letter jumps of `BRW-12`); collections, series and the failed-page path are not built | `app::tests` (columns, rows, `snap_top` over 36 rows), `gl-browse.sh` |
| `GL-10` | The focus ring (outline, glow) and the 1.04 scale of the focused card are drawn after every card and picture in the scene, in every screen, so no neighbour can cover them (`LOOK-25`): by construction, as the last items of the frame, not by a layer that has to be kept above. | done | `app::tests::the_focus_ring_is_drawn_after_the_cards`, `scripts/manual/gl-focus-ring.sh` (pixel check on all four edges: home card, home card between neighbours, grid card, grid card after a snapped scroll) |
| `GL-11` | Playback proof: `accept` on a title plays it through libmpv's OpenGL render API in the same GL context (`mpv_render_context_create` with `SDL_GL_GetProcAddress`), into the window's framebuffer, and the same frame draws an overlay on top: the title and a progress bar with the time. `back` stops and returns. Hardware decode stays at the default. | partial: a generated 640×360 clip plays with the overlay on it (pause, seek ±10 s, back), headless sway, software decode path only; no play reports to the server, no tracks, no reconnects, no resume saving | `scripts/manual/gl-player.sh` (screenshots looked at: video and overlay in one frame) |
| `GL-12` | Not in the slice: sign-in, settings, search, subtitles and audio track pickers, the title and season pages, the server list, self-update. The slice reads a pre-seeded `accounts.ini`. | n/a: scope | n/a |
| `GL-13` | `jellybean-gl` is fullscreen when `[window] fullscreen` is `true`, or, with `auto` (the default), when Game Mode started it (`WIN-7`, the same `config::should_fullscreen`); `false` keeps a window. `--fullscreen` and `--windowed` on the command line win over the config. | planned | `config` tests of `should_fullscreen` (via `window::tests`), `gl-smoke.sh` with `SteamGameId` set |
| `GL-14` | It opens the home of the server in use in the same `accounts.ini` as the GTK app (`ACCT-14`, `ACCT-20`), so no new sign-in is needed. When the server cannot be reached or the saved token is refused, home shows one line saying which (`jellyfin::Error::describe`) and, for a refused token, that the GTK app signs in; `back` quits. | planned | `gl-errors.sh` (a stopped server, an expired token) |
| `GL-15` | `back` on home asks `Quit Jellybean?` in a themed card with `Stay` (focused) and `Quit`; `accept` on `Quit` exits cleanly with status 0. | planned | `app::tests` (the card's moves), `gl-browse.sh` |
| `GL-16` | `accept` on a movie or episode plays it from its saved position (`PLAY-4`). A series opens all its episodes in order as a grid, and a collection opens its items as a library grid, both in the same grid as a library (without the sort bar for a series); `back` returns one step. Episodes play the same way. | planned | `gl-browse.sh` (series and collection), `gl-player.sh` (resume) |
| `GL-17` | While a title plays, the server is told as the GTK app tells it (`PLAY-7`): `/Sessions/Playing` at start, `/Sessions/Playing/Progress` every 10 s and on pause, and `/Sessions/Playing/Stopped` with the position at the end or on `back`. The stream carries the token in a header only (`PLAY-2`). Audio and subtitle choices, reconnects and the next-episode step of the GTK player are not built. | planned | `gl-player.sh` (the fake server's log) |
| `GL-18` | libmpv starts with `mpv::mpv_options_with` (`PLAY-3`: `hwdec=vaapi,vaapi-copy`, the cache and reconnect options), the same function the GTK player uses. The HUD (`GL-19`) shows which hardware decoder libmpv chose (`hwdec-current`). | planned | `gl-player.sh` (options shared by the same function; `JELLYBEAN_MPV_OPTS` for trying others) |
| `GL-19` | `F3`, or the gamepad's Back (View) button, toggles a debug HUD: frames a second, frame interval p50 and p95 over the last 120 frames, window size in pixels and UI scale, the GL renderer string, the decoder in use, and RSS. On exit the app appends one line with the same numbers over the whole session (and the frame count, p50, p95, max, the longest CPU time) to `$XDG_STATE_HOME/jellybean/gl-perf.log`. | planned | `gl-hud.sh` (screenshot, log line) |
| `GL-20` | The preview ships as its own AppImage, `Jellybean-GL-<version>-x86_64.AppImage`, built by `nix build .#appimage-gl`, with SDL3, libmpv, Mesa and Inter inside and no use of the host's Nix. It shares `accounts.ini` and `config.ini` with the GTK app and keeps its own state of nothing else. The GTK app's updater cannot see it: its release is a prerelease with a tag that is not `vX.Y.Z`, and its asset name is not `Jellybean-<version>-x86_64.AppImage` (`UPD-2`, `UPD-4`). | planned | `scripts/manual/appimage-gl.sh` (empty environment, `/nix` hidden, headless sway: starts, draws home, plays the clip), `self_update::tests` (a `-gl` tag is refused) |

## How the slice is judged

All numbers are from a headless sway on the development PC against `scripts/manual/fake-jellyfin.py`, not a Deck or a TV. Frame times in headless sway include a software or shared GPU compositor and a timer-driven vsync, so they show the shape of the cost, not Deck-class frames. Each measure has a row to fill in.

| ID | Measure | Method | GTK app (0.7.2) | `jellybean-gl` |
|----|---------|--------|-----------------|----------------|
| `GL-P1` | Frame time p50 / p95 / max while scrolling a 250-item library at 1280×720 | `gl-perf.sh`: down to the last title and back up, one row every 67 ms, 289 frames, per-frame times in the perf log | no per-frame log; key to next frame while holding Down, 47 moves: 8.1 / 15.4 / 18.4 ms (`perf.sh`) | vsync on: interval 16.76 / 17.15 / 18.40 ms (60 Hz, no missed frame), CPU 0.68 / 1.32 / 2.93 ms; warm disk cache 16.74 / 17.14 / 18.18, CPU 0.64 / 1.45 / 1.70. Capacity (vsync off, `glFinish`): 0.22 / 0.32 / 2.41 ms. Real key presses, key to submitted frame: 0.7 / 4.9 / 21.1 ms |
| `GL-P2` | The same at 3840×2160 (scale 1, so the drawable is 4K) | `gl-perf.sh` with `--fullscreen` | key to next frame, 45 moves: 9.1 / 15.1 / 16.1 ms | vsync on: interval 17.71 / 19.38 / 19.59 ms, CPU 1.51 / 3.05 / 3.51; warm 17.49 / 17.81 / 18.08, CPU 0.98 / 1.81 / 2.67. Capacity: 0.31 / 0.44 / 2.51 ms. Key to frame: 0.5 / 4.7 / 12.6 ms |
| `GL-P3` | Cold start to first frame, and to home content | `gl-perf.sh`, as `perf.sh` (same fake server, 40 ms an answer) | first frame 532 ms (4K: 521), home content 795 ms (4K: 790) | first frame 186 ms (180 to 193 over seven runs), home content 253 ms (231 to 256); 4K: 185 / 237. The GL app does not yet do the `GET /Users/Me` check or read the home cache, which adds one round trip (about 40 ms) |
| `GL-P4` | Memory (RSS) after scrolling the library | `gl-perf.sh` | 325 MB at start, 414 MB at most (4K: 490 MB) | 249 MB after the bench with an empty poster cache, 192 MB with a warm one (4K: 250 / 190 MB); 81 to 96 textures held |
| `GL-P5` | Binary size (release, stripped) | `ls -l`, `nix path-info -S` | 2,168,616 B (`.jellybean-wrapped`); closure 1,025 MB | 3,750,568 B (880 KB of it the bundled Inter); closure of the package with both binaries 1,103 MB (SDL3 adds 78 MB; GTK is still linked, see below) |
| `GL-P6` | Added lines of code, against the GTK UI the slice would replace (`screens.rs`, `browse.rs`, `theme.rs`, `window.rs`, `focus_ring.rs`, `player.rs`; settings and help excluded) | `wc -l` | 7,782 lines | 3,767 lines in `src/bin/jellybean-gl/` (3,289 without unit tests), for home, the library and a player overlay only; about 1,700 of them (renderer, text, input, nav, images) are what every other screen would reuse |
| `GL-P7` | Focus ring, z-order and scroll snapping are correct | `gl-focus-ring.sh`, `gl-browse.sh`, screenshots looked at | n/a | pass: ring whole on four edges in four places, snapping follows `snap_top`, focus never lost |
| `GL-P8` | Text quality at 1280×720 and 3840×2160: kerning, hinting, ellipsis | screenshots looked at | n/a | crisp at both sizes, kerning and the ellipsis right; open: no fallback font, the 1.04 focused card text is a little soft |
| `GL-P9` | Gamepad navigation works | SDL virtual joystick (no real pad) | n/a | pass through SDL's own mapping and events; not a real pad |
| `GL-P10` | Video plays with the overlay | `gl-player.sh` | n/a | pass: video and overlay in one frame of one GL context |

## Results and recommendation

Measured on 2026-12-23 on the development PC (an NVIDIA RTX 3090 on the proprietary driver, not a Deck-class GPU), in headless sway at 60 Hz, against `fake-jellyfin.py` with 40 ms an answer. Both apps were run the same way (`perf.sh` for GTK at `PERF_ITEMS=250`, `gl-perf.sh` for the slice). The tables above hold the numbers; the short version:

| | GTK 0.7.2 | `jellybean-gl` slice |
|---|---|---|
| Cold start to first frame | 521 to 532 ms | 180 to 193 ms |
| Cold start to home content | 790 to 795 ms | 231 to 256 ms (without the `/Users/Me` check, about 40 ms more) |
| Frames while scrolling a 250-title library | not logged; key to frame 8 to 9 ms median, 15 ms p95, 16 to 18 ms max | 60 Hz held, no missed frame; 0.7 to 1.5 ms of CPU a frame; 0.2 to 0.3 ms of GPU and CPU together with vsync off |
| RSS | 325 MB at start, 414 to 490 MB after scrolling | 192 to 250 MB |
| Binary | 2.2 MB | 3.8 MB (with Inter inside) |
| Package closure | 1,025 MB | 1,103 MB with both binaries (SDL3 +78 MB; GTK still linked) |
| UI code for what exists | 7,782 lines (home, library, player and shell) | 3,767 lines (home, library, a player overlay, and the renderer, text, input and focus code the rest would reuse) |

### What the slice proves

- The bug classes that motivated the experiment cannot occur here. The grid is arithmetic (a row and a column, no recycled cells), the focus ring and the focused card are the last commands of the frame, whole-row snapping is `snap_top` (10 lines, tested over 36 rows), and a focus move that has nowhere to go stays put. `gl-focus-ring.sh` finds the ring whole in all four places it looks.
- One GL context serves the UI and libmpv. libmpv's render context takes `SDL_GL_GetProcAddress` and the window's framebuffer; the overlay is drawn in the same frame afterwards. There is no `GtkGLArea` and no second surface.
- SDL3 gives window, input and gamepad in one dependency: Wayland, high-DPI by pixel size (a 1280×720 window on a scale-2 output renders at 2560×1440 with UI scale 2), fullscreen, and a gamepad event path that a virtual joystick drove end to end.
- cosmic-text is enough for text: kerning, three weights from one variable font, ellipsis and wrapping, with hinting, from a bundled font and no fontconfig.
- The refactor to a library target cost nothing: the GTK binary and its 99 tests are unchanged.

### What it does not prove, and what could not be verified

- No real gamepad, no real CEC remote, no TV, no gamescope, no Steam Machine, no Steam Deck. Input was SDL's virtual joystick and `wtype`. Frame times are a 3090's: only the CPU times (0.6 to 3.5 ms a frame) carry over to weaker hardware, and the Deck's GPU should be measured. The numbers are from headless sway, where vsync is the compositor's timer.
- Hardware decode was left at libmpv's default and the clip was decoded in software.
- Start-up compares a slice with the whole app: the GL app does not check the session, read the home cache or load settings, and the GTK 520 ms is mostly GTK, GL and CSS set-up that a slice with fewer screens does not change. About 40 ms of the 540 ms gap is the missing check.
- Real artwork, long titles in many scripts, 5,000-title libraries and the title, series and search screens were not tried. The 250 titles use generated stripes.

### What is hard or missing for the rest of the app

- **Text entry** (sign-in, search, Quick Connect codes, server address): SDL3 has `SDL_StartTextInput` and text events, but the field, the caret, selection, copy and paste, and password masking would be ours. On the Deck, Steam+X opens Steam's own keyboard, which types into the focused window as key and text events, so it should work, but this was not tried.
- **IME and composition**: SDL gives editing events with candidates; drawing the composition and the candidate list is ours. CJK input in a TV app is rare; it is a feature GTK gives for free.
- **Fonts**: only Inter is loaded. A title in CJK, Arabic, Hebrew or Devanagari shows boxes. A fallback needs bundled fonts (Noto Sans CJK is about 16 MB as a collection; a subset is smaller) in the binary or the AppImage. SteamOS has no fontconfig guarantee, so bundling is needed anyway. cosmic-text without fontconfig will use only what we load.
- **Accessibility**: no AT-SPI at all. For a controller-first TV app this matters little today, but it is a loss against GTK, and not one a later change could cheaply win back.
- **Animation**: the focus scale is a 120 ms ease inside `App`. Screen fades, the overlay fade, row scrolling and skeletons need a small tween type; not hard, and the spec allows only 150 ms effects.
- **Mouse and touch**: the GTK app gets pointer and touch for free. Hit-testing our own layout is easy (we hold every rectangle) but is more code and was not written. The Deck's touch screen and the trackpads would need it.
- **Packaging**: `nix/package.nix` takes `withGl` and the package builds, tests and runs outside the devshell. SDL3 adds 78 MB to the closure, and `nix/appimage.nix` would need SDL3's Wayland, libdecor and audio libraries in the image and its launcher to point them at Mesa as it does now. The binary still links GTK 4, libsoup, GLib, pango and cairo because the shared code uses libsoup for HTTP, GdkTexture for decoding, GKeyFile for `accounts.ini` and the GLib main loop for async work. The closure would only shrink if those moved to crates (an HTTP client, an image decoder), each a decision for you, or to leaner GLib-only use. Until then the new UI pays for SDL3 on top of GTK.
- **Gamescope**: SDL3 supports it and Steam Input arrives as a gamepad, but it was not run. Frame pacing, fullscreen and the window class need a real Game Mode session.
- **Process shape**: GLib's main context is iterated by hand from the SDL loop. It works and the key-to-frame times are low, but a missed iteration would stall libsoup, so an idle loop has a 6 ms timeout.
- **Tests and scripts**: the 30 manual scripts drive keys and read screenshots, so most would carry over with a GL window class, but the ones that read GTK titles or widget geometry need rewriting. The unit tests of the UI logic (focus, snapping, layout) are plain functions and are easier to write than before.

### Work left to port the rest, roughly

The slice's 1,700 lines of renderer, text, input, image and focus code are reusable. The GTK files not covered are `settings.rs` (628 lines), `help.rs` (204), most of `screens.rs` (sign-in, Quick Connect, the server list, the quit card: about 1,000), the title, series, season and search parts of `browse.rs` (about 1,800), and the player's track pickers, error screen, subtitle search, reports and reconnects (about 1,400 of the 2,291 lines; the report and reconnect logic can move out of the UI first). That is about 5,000 lines of GTK to rewrite as 3,500 to 4,500 lines of scene code, plus a text field, a list and a dialog widget (about 600), a tween type, a fallback font and pointer hit-testing. Five to seven weeks of one person's work with the tests and manual scripts, plus a real Deck for every step that touches input.

### Recommendation: continue, in two steps, with a stop after each

The measured gap is large where the user feels it: the app opens in a third of the time, uses a third less memory, never drops a frame while scrolling, and the focus, z-order and scroll bugs the experiment targeted are impossible by construction. The slice was 3,300 lines of code, so the cost of the full port is bounded and the risk is in what the slice skipped, not in drawing.

1. **Stop or go on a real Steam Deck (or Steam Machine) in Game Mode.** Run `gl-perf.sh` there with the AppImage-style Mesa, check vsync and pacing in gamescope, a real gamepad and the CEC remote's keys, and hardware decode with the overlay. If gamescope or the input path misbehaves, stop: the gains are not worth a fight with the platform.
2. **Stop or go on text entry.** Build the sign-in or search screen (a text field, Steam's keyboard through Steam+X, paste). If typing is poor on the Deck, stop, or take the hybrid below.
3. Then port the remaining screens in the order above, keeping GTK as the default binary until the GL one has every `done` requirement.

If either gate fails, the **hybrid** is the fallback and is cheaper than it sounds: keep GTK for the shell, sign-in, search, settings and everything with text entry, and draw only the home rows and the library grid in one `GtkGLArea` with this renderer. That removes the GridView, focus and z-order bugs, keeps text entry, IME and accessibility, and loses the start-up and memory gains (GTK's own 520 ms stays). It needs no SDL3, so the closure does not grow. Stopping outright is the right choice only if the Deck run shows the GTK start-up and focus problems are not what users feel.

### Re-running

```sh
nix develop -c cargo build --release --features gl --bin jellybean-gl
HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-perf.sh
GL_ARGS=--fullscreen HEADLESS_RES=3840x2160 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-perf.sh
nix develop -c scripts/manual/headless.sh scripts/manual/gl-browse.sh   # also gl-smoke, gl-input, gl-focus-ring, gl-player
nix build .#jellybean-gl -o result-gl                                   # both binaries, tests included
```

`gl-perf.sh` takes `GL_VSYNC=0 GL_FINISH=1` for the cost of a frame with the swap not waiting. `JELLYBEAN_GL_FRAMES=1` writes every frame to the perf log, `JELLYBEAN_GL_PAD` drives a virtual gamepad.

### Commits on `custom-renderer`

- `d63d738` spec: this file (the slice and how it is judged)
- `a1ed693` the non-UI code moves to a library target (GTK binary and tests unchanged)
- `fac1a04` jellybean-gl: the slice, its tests and scripts, packaging (`withGl`)
