# Jellybean GL preview 1

Release notes and install note for the AppImage `Jellybean-GL-<version>-x86_64.AppImage`.
Publish it as a GitHub **prerelease** with a tag that is not `vX.Y.Z` (for example
`v0.7.2-gl.1`). The Jellybean updater reads only `releases/latest`, ignores prereleases,
and accepts only `vX.Y.Z` tags and `Jellybean-<version>-x86_64.AppImage` assets, so the
installed Jellybean never sees this file (`GL-20`, tested in `self_update::tests`).

## Release notes (for the release page)

**Jellybean GL preview 1. An experiment, not a new version.**

This build draws the whole screen itself with SDL3 and OpenGL instead of GTK. We want to
know if it starts faster, scrolls smoother and plays video well on a Steam Machine. It is
a separate app. It does not replace Jellybean and it does not update itself.

What works:

- Home with the hero, Continue Watching, Next Up, Recently Added and Libraries.
- Library grids (7 columns at 1280 wide) with Sort, Order and Show, and whole-row scrolling.
- Series open their episodes as a grid. Collections open their items.
- Select on a movie or episode plays it from where you stopped, through libmpv in the same
  window. Play and pause, seek 10 seconds, Back to stop. Progress goes to the server.
- Back on home asks to quit.
- Fullscreen in Game Mode, a window on the desktop.

What does not exist yet: sign-in, search, settings, the title page, audio and subtitle
choice, subtitle search, the server list. Sign in with the normal Jellybean first. This
build reads the same saved server and sign-in (`~/.local/state/jellybean/accounts.ini`)
and the same `config.ini` and `keybindings.ini`. If the sign-in is refused it says so and
quits on Back.

Please try it and tell us:

1. The numbers from the frame HUD. Press **F3**, or the **View** (Back) button on the pad,
   to show it. When you quit, the same numbers are added as one line to
   `~/.local/state/jellybean/gl-perf.log`. Send us that file. It shows frames a second,
   frame time p50 and p95, the window size, the GPU and the video decoder.
2. Does hardware decoding work? The HUD shows `decoder:` while a video plays. `-` means
   software. Say which video (codec, 4K or not) you tried.
3. Does the gamepad work in Game Mode? Every button you press, and the remote's keys over
   HDMI-CEC (they should act as Select, Back and the arrows).
4. Does it run smoothly in Game Mode (gamescope)? Any stutter while scrolling, tearing, or a
   frame rate that is not 60 (or the display's rate).
5. Anything that looks wrong: text, pictures, the focus ring, titles in other alphabets
   (only the Latin font is built in, so other scripts show boxes).

## Install note (SteamOS)

1. In Desktop Mode, download `Jellybean-GL-<version>-x86_64.AppImage` and make it
   executable:
   `chmod +x ~/Downloads/Jellybean-GL-*.AppImage`. A folder such as `~/Applications` is a
   good place for it. No Nix, and no root, are needed.
2. Add it to Steam: Steam (Desktop Mode) > Games > Add a Non-Steam Game to My Library >
   Browse > pick the AppImage > Add Selected Programs. Leave the launch options empty. Rename
   the entry to `Jellybean GL` so it does not get mixed up with Jellybean.
3. Controller: open the entry's controller settings and use the standard **Gamepad**
   template (the one that makes Steam's virtual Xbox-style pad). The app reads the gamepad
   directly through SDL3: D-pad and left stick move, A selects, B goes back, the shoulder
   buttons jump a page in a grid, View shows the HUD. The keyboard layouts that Jellybean's
   own installer adds (`jellybean_*.vdf`, keys instead of a pad) also work, because this
   build reads the same key bindings, but they are not needed.
4. Back in Game Mode, start it from the library. It goes fullscreen by itself (the
   `[window] fullscreen = auto` setting looks for Steam's environment). In Desktop Mode, run
   the AppImage and it opens as a 1280x720 window (`--fullscreen` or `--windowed` override).

To remove it: delete the AppImage and the Steam entry. The only file it adds is
`~/.local/state/jellybean/gl-perf.log`.

## What was checked, and what was not

Checked in headless sway (the AppImage with an empty environment and `/nix` hidden):
start, home, library, series, playing the test clip with the overlay, reports to the server,
the quit card, the HUD, the log line, a refused token and a missing server. A virtual SDL
gamepad drove the buttons.

Not checked: a real Steam Machine or Deck, gamescope, Steam Input with a real pad, HDMI-CEC
keys, hardware decoding (the headless host has no VA-API through the image's Mesa), real
Jellyfin libraries with many scripts in their titles.

## Known issue

On the test PC with Mesa's software renderer (llvmpipe, in a headless sway), the video
goes black about four seconds after it starts, although libmpv keeps playing and reporting
and the UI still draws. It does not happen with the same build on the PC's NVIDIA GPU, and
it does not happen with `JELLYBEAN_GL_VSYNC=0` (swap without waiting for the display). The
cause is not found. libmpv's own log shows the right window and video sizes the whole time.
It is probably between Mesa's software Wayland swap and a frame callback that never comes,
which a real GPU under gamescope should not do, but this is not checked. If the picture
goes black on the Steam Machine, run it once with `JELLYBEAN_GL_VSYNC=0` (Steam launch
options: `JELLYBEAN_GL_VSYNC=0 %command%`) and say whether that fixes it.
