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
| `GL-1` | `jellybean-gl` opens an SDL3 window on Wayland with an OpenGL 3.3 core context, vsync on. The window is 1280×720 logical px (`WIN-8`) unless `--fullscreen` (or `[window] fullscreen` in config) is set. The drawable is sized in physical pixels and the UI scale follows the window height as in `LOOK-10`, so a 4K window shows the layout of a 720p one. | planned | `scripts/manual/gl-smoke.sh` (headless sway at 1280×720 scale 1 and 3840×2160 scale 2, screenshots looked at) |
| `GL-2` | The renderer draws rounded rectangles (fill, optional border), soft shadows or glows, linear gradients, textured rounded images with cover-fit, text and clip rectangles. A frame is built from a scene (a list of draw commands) and drawn in as few draw calls as the clip and texture changes allow. | planned | `renderer::tests` (batching and clip maths), `gl-smoke.sh` screenshot |
| `GL-3` | Text is shaped by cosmic-text from the bundled Inter font, rasterised to a glyph atlas on the GL thread and drawn as textured quads at the pixel grid of the window. It supports weight 400, 700 and 800, a size in logical px times the UI scale, and ellipsis at a given width on one line. Kerning and ligatures come from the shaper; no glyph is raster-scaled. | planned | `text::tests` (measure, ellipsis), screenshots at 1280×720 and 3840×2160 looked at |
| `GL-4` | Colours and sizes come from `src/theme.rs` and `spec/design.md`: the Catppuccin mocha palette, the type scale (56, 40, 32, 26, 20), the focus outline (4 px, 2 px gap, `mauve`), the glow and the 1.04 scale. | planned | screenshot of home and library compared with the GTK app's |
| `GL-5` | Posters and backdrops are fetched by the shared `jellyfin::Client` and the disk cache of `imagecache` (`PERF-2`), decoded on a worker thread (`PERF-12`) to RGBA and uploaded to a GL texture on the GL thread, at most a few per frame so a burst of uploads cannot stall a frame. Textures of cards far off screen are freed (an LRU of at most 96). | planned | `gl-perf.sh`: frame times while scrolling, RSS |
| `GL-6` | Input comes from SDL: keyboard keys and gamepad buttons become the app's actions (`up`, `down`, `left`, `right`, `accept`, `back`, `menu`, `next`, `previous`). Keyboard keys follow `keys::BINDINGS` and the overrides of `keybindings.ini` (`KEY-1`, `KEY-2`, `KEY-4`). A gamepad maps D-pad and left stick to the directions (a stick repeats at the rate of a held key), A to accept, B to back, Start to menu, shoulder buttons to previous and next. | planned | `input::tests` (key and button to action), `gl-input.sh` for the keyboard; the gamepad only through SDL's virtual joystick, not a real device |
| `GL-7` | Focus is owned by the app, not by the toolkit: the focused element is one id in the scene. Directional moves choose the nearest element in that direction by real layout (grid-aware: down from a card goes to the card below, the last row's missing cells go to the last card, up and down keep the column). Focus is never lost: a move with nothing in that direction keeps the focus where it is, and a screen always has a focus. | planned | `focus::tests` (grid, rows, ragged last row, no neighbour), `gl-browse.sh` |
| `GL-8` | Home (`BRW-1`, `LOOK-13`): a hero (backdrop of the focused item under a scrim, title, year and run time, two lines of overview) and rows below it, scrolled vertically with the focused row: Continue Watching (landscape cards with a progress bar), Libraries, Latest. Each row scrolls sideways to keep the focused card in view. `accept` on a library opens it. | planned | `gl-browse.sh` screenshots, compared with `scripts/manual/browse.sh` of the GTK app |
| `GL-9` | The library grid (`BRW-2`, `BRW-11`, `BRW-17`): a heading and the Sort, Order and Show buttons on one line, then the posters in as many columns as fit (7 at 1280 logical wide, `BRW-2`), a title and year under each. The grid loads in pages of 100 (`PERF-5`) as the focus nears the end. The view moves in whole rows, instantly, with the focused row wholly in view (`BRW-17`). The three buttons are focusable and cycle their value on `accept`. `back` returns to home. | planned | `gl-browse.sh` (focus read from the perf log), `layout::tests` (row snapping) |
| `GL-10` | The focus ring (outline, glow) and the 1.04 scale of the focused card are drawn after every card and picture in the scene, in every screen, so no neighbour can cover them (`LOOK-25`): by construction, as the last items of the frame, not by a layer that has to be kept above. | planned | `gl-focus-ring.sh` (pixel check as in `focus-ring.sh`), `layout::tests` (the ring is the last command) |
| `GL-11` | Playback proof: `accept` on a title plays it through libmpv's OpenGL render API in the same GL context (`mpv_render_context_create` with `SDL_GL_GetProcAddress`), into the window's framebuffer, and the same frame draws an overlay on top: the title and a progress bar with the time. `back` stops and returns. Hardware decode stays at the default. | planned | `gl-player.sh` (screenshot shows a frame of the generated clip with the overlay; the position advances) |
| `GL-12` | Not in the slice: sign-in, settings, search, subtitles and audio track pickers, series and season screens, the quit card, the server list, self-update. The slice reads a pre-seeded `accounts.ini`. | planned | n/a |

## How the slice is judged

All numbers are from a headless sway on the development PC against `scripts/manual/fake-jellyfin.py`, not a Deck or a TV. Frame times in headless sway include a software or shared GPU compositor and a timer-driven vsync, so they show the shape of the cost, not Deck-class frames. Each measure has a row to fill in.

| ID | Measure | Method | GTK app (0.7.2) | `jellybean-gl` |
|----|---------|--------|-----------------|----------------|
| `GL-P1` | Frame time p50 / p95 / max while scrolling a 250-item library at 1280×720 | `gl-perf.sh`, per-frame times logged (`JELLYBEAN_PERF`) | | |
| `GL-P2` | The same at 3840×2160 (scale 1, so the drawable is 4K) | `gl-perf.sh` | | |
| `GL-P3` | Cold start to first frame, and to home content | `gl-perf.sh`, as `perf.sh` | 511 ms first frame, about 800 ms home content | |
| `GL-P4` | Memory (RSS) after scrolling the library | `gl-perf.sh` | | |
| `GL-P5` | Binary size (release, stripped) | `ls -l` | | |
| `GL-P6` | Added lines of code, against the GTK UI the slice would replace (`screens.rs`, `browse.rs`, `theme.rs`, `window.rs`, `focus_ring.rs`, `player.rs`; settings and help excluded) | `wc -l` | | |
| `GL-P7` | Focus ring, z-order and scroll snapping are correct | `gl-focus-ring.sh`, `gl-browse.sh`, screenshots looked at | | |
| `GL-P8` | Text quality at 1280×720 and 3840×2160: kerning, hinting, ellipsis | screenshots looked at | | |
| `GL-P9` | Gamepad navigation works | SDL virtual joystick (no real pad) | | |
| `GL-P10` | Video plays with the overlay | `gl-player.sh` | | |

## Results and recommendation

Written when the slice is measured.
