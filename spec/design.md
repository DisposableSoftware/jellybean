# Design brief

The look of Jellybean on a TV: slick to look at, snappy to use. `appearance.md` holds the checkable rules (`LOOK-12` to `LOOK-21`); this file says why and how they fit together. The [style guide](https://github.com/DisposableSoftware/style-guide) wins where it applies; the exceptions are named in `LOOK-5`.

## Hierarchy

1. The item in focus is the hero of the screen: its backdrop, title and a short line about it.
2. Rows and grids are the second level: one clear heading per row, one rhythm.
3. Chrome (hint bar, page heading) is the third level and stays quiet: `subtext0`, no boxes.

## Spacing scale (logical px at 720p, times the scale of `LOOK-10`)

`4 · 8 · 12 · 16 · 24 · 32 · 48`. Page margin 48 at the sides. Gap between cards 24. Gap between rows 32. Gap between a heading and its row 8. Text blocks in the hero use 12.

## Type scale (px at 720p; nothing under 20)

| Role | Size | Weight | Used for |
|------|------|--------|----------|
| Display | 56 | 800 | the title on a title page |
| Title | 40 | 800 | the title in the home hero |
| Heading | 32 | 800 | screen headings (library, search) |
| Row | 26 | 800 | row headings |
| Body | 20 | 400 or 700 | everything else: card titles, overview, buttons, chips, hints |

Secondary text is `subtext0`, not smaller.

## Colour roles (Catppuccin mocha)

`base` the page; `mantle` art placeholders and skeletons; `surface0` buttons, cards, chips; `surface1` a focused card or button, skeleton highlight; `text`; `subtext0` secondary text; `mauve` the one accent: focus, progress, the primary button; `red` errors only.

## Focus

Instant, never animated in position. The focused card gets a solid `mauve` outline (4 px, 2 px gap), a soft `mauve` glow and a scale of 1.04. The scale eases over at most 120 ms; the outline and glow appear on the first frame. Room for all three is left inside the scrolled container, so nothing is clipped. The primary button is `mauve` filled with `base` text; focused, it takes the outline and the glow like a card.

## Motion

Only these, each at most 150 ms, none delaying input: card scale on focus (120 ms), a new screen fading in (120 ms), the player overlay fading in and out (150 ms), backdrop swap fading in once the image is decoded (150 ms), skeleton shimmer is not used (static `surface0` blocks at 55 % opacity). Focus moves, scrolling and key handling never wait for any of it.

## Screens

- **Home.** Hero on top (backdrop of the focused card under a scrim, title, year and run time, two lines of overview), then the rows under it, scrolling: Continue Watching (landscape cards, 16:9, progress bar), the rows the data layer adds (Next Up, Latest: plain rows in the same style), Libraries (posters). The page heading and `Sign out` / `Servers` sit at the bottom. No art: the hero shows text on `base`.
- **Library, series, season, search.** Heading, then a grid of poster cards (episodes as landscape cards). Loading shows skeleton cards; empty and error show a centred card with a short line and, for errors, `Try again`.
- **Title.** Backdrop full width behind a scrim, large title, chips (year, run time, rating, watched), overview, the primary button (`Resume from …` or `Play`), then `Play from the start`.
- **Quit card.** `back` on the first screen dims the screen under a `base` scrim and shows a `mantle` card: the heading `Quit Jellybean?`, one line in `subtext0`, then `Stay` (primary, focused) and `Quit` side by side. It is the only dialog and it is part of the window, so it carries the theme, the focus outline and the scale like every other screen.
- **Player.** Video, and a bottom bar over a scrim: title, a thin progress bar with the time, the state. It fades in on a key press and out after a few seconds. Track lists use the same card look as other panels.
