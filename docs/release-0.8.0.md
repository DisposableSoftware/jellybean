# Jellybean 0.8.0

**A new drawing engine, in preview quality.**

Jellybean 0.8.0 draws its own screens with SDL3 and OpenGL. Before, it used GTK 4. The new
engine starts about three times faster and uses less memory (in tests on a PC: first screen
in 0.19 s instead of 0.52 s). Video plays in the same window, with the same libmpv as before.

It is a **preview**. Some things that GTK gave us are not built yet. If you need them, go
back (see "How to go back" below).

## What works

- Home: the big picture, Continue Watching, Next Up, Recently Added and Libraries.
- Library grids with Sort, Order and Show. Collections and series open as grids.
- Play a movie or an episode. It starts where you stopped. Play and pause, seek 10 s, back.
  The server is told how far you got.
- The same saved server and sign-in as before. The same keys (`keybindings.ini`) and
  gamepad buttons. Fullscreen starts by itself in Game Mode.
- F3, or the View button on the pad, shows a small box with the frame rate and the video
  decoder.

## What is missing in this version

- **Sign-in.** It cannot sign in or switch server. It uses the sign-in the older Jellybean
  saved. If that is gone or refused, it says so and quits on Back.
- Search, Settings, the title page, subtitles and audio choice, the server list.
- **Updates.** It cannot update itself. To get a newer version, install it by hand.
- Text in scripts other than Latin (for example Japanese) shows as boxes.

## How to go back to the GTK version

The update keeps your old file next to the new one. In Desktop Mode, in a terminal:

```sh
cd ~/Applications
mv Jellybean.AppImage.previous Jellybean.AppImage
```

If that file is gone, download `Jellybean-0.7.2-x86_64.AppImage` from the 0.7.2 release on
GitHub (https://github.com/DisposableSoftware/jellybean/releases/tag/v0.7.2), put it at
`~/Applications/Jellybean.AppImage` and make it executable. Or run the install command for
that release again. Your servers and sign-in are not touched.

## Please tell us

1. Press F3 in the app (or View on the pad) and send the numbers. When you quit, the same
   numbers are added to `~/.local/state/jellybean/gl-perf.log`. Please attach that file.
2. Hardware decoding: the box shows `decoder:` while a video plays. `-` means software.
   Say which video (codec, 4K or not).
3. The gamepad in Game Mode: which buttons work. The remote over HDMI-CEC: which keys work.
4. Gamescope: does it stay smooth, at the display's rate? Any stutter, tearing or black
   picture? If the video goes black, try once with `JELLYBEAN_GL_VSYNC=0 %command%` in the
   Steam launch options and say if that helps.
5. Anything that looks wrong.

## For testers: how it was checked

The update from the real 0.7.2 release to this build was run in a test with a local release
server (`scripts/manual/self-update.sh`). It was not run with GitHub, or on a real Steam
Machine. A real gamepad, the CEC remote and hardware decoding were not tested.
