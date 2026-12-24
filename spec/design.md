# Design brief

The look of Jellybean on a TV: slick to look at, snappy to use. `appearance.md` holds the checkable rules (`LOOK-12` to `LOOK-21`); this file says why and how they fit together. The [style guide](https://github.com/DisposableSoftware/style-guide) wins where it applies; the exceptions are named in `LOOK-5`.

## Hierarchy

1. The item in focus is the hero of the screen: its backdrop, title and a short line about it.
2. Rows and grids are the second level: one clear heading per row, one rhythm.
3. Chrome (page heading) is the third level and stays quiet: `subtext0`, no boxes.

## Spacing scale (logical px at 720p, times the scale of `LOOK-10`)

`4 · 8 · 12 · 16 · 24 · 32 · 48`. The page uses the whole window: nothing sits under it, and the margin to the edge of the window is 16 at the sides and 8 at the top and bottom. Every scrolled row and grid adds a focus room of 16 (outline 4, gap 2, scale growth up to 6 on a poster, the rest for the glow), so a card is never closer than 32 to the side of the window, 2.5 % of its width. That is what a TV with a little overscan needs, and more than the Steam Deck's 1280×800 does; the glow fades before the edge. Hero and title text start at the same 32 as the cards. Gap between cards 16 in a row; in a grid 12 across and 20 down (the card carries 6 at each side and 10 above and below), and a grid poster is 156×234 against the 200×300 of a row, so a 1280-wide page shows 7 columns and two whole rows. Gap between rows 24. Gap between a heading and its row 8. Text blocks in the hero use 12.

## Type scale (px at 720p; nothing under 20)

| Role | Size | Weight | Used for |
|------|------|--------|----------|
| Display | 56 | 800 | the title on a title page |
| Title | 40 | 800 | the title in the home hero |
| Heading | 32 | 800 | screen headings (library, search) |
| Row | 26 | 800 | row headings |
| Body | 20 | 400 or 700 | everything else: card titles, overview, buttons, chips |

Secondary text is `subtext0`, not smaller.

## Colour roles (Catppuccin mocha)

`base` the page; `mantle` art placeholders under a loaded picture and skeletons; a poster tile with no picture is `surface0` with its letter in `subtext0`; `surface0` buttons, cards, chips; `surface1` a focused card or button, skeleton highlight; `text`; `subtext0` secondary text; `mauve` the one accent: focus, progress, the primary button; `red` errors only.

## Focus

The focused card gets a solid `mauve` outline (4 px, 2 px gap), a soft `mauve` glow and a scale of 1.04. The scale eases over 120 ms. The focus itself moves at once, but the outline and glow slide from the old card to the new one in 120 ms (`GL-92`); at rest they sit exactly on the card, whole. With animations off (`GL-90`) the outline and glow appear on the first frame, as before. Room for all three is left inside the scrolled container, so nothing is clipped. The outline and glow are drawn on a layer above the whole screen, following the focused card, so no neighbour and no picture can cover them (`LOOK-25`). The primary button is `mauve` filled with `base` text; focused, it takes the outline and the glow like a card.

## Motion

Motion says where things went; it never makes the user wait. Focus moves, key handling and the target of every scroll are instant and exact: only what is drawn catches up. Every animation is driven by the clock, not by the frame count, so it takes the same time at 60 and at 120 Hz and under dropped frames. A new key press retargets a running animation from where it is, with its speed, so held keys and the stick feel continuous and nothing overshoots. The app draws only while something moves.

| What | Motion | Time |
|------|--------|------|
| Scrolling: grids, home, rows, lists, settings, help | critically damped spring to the whole-row target (`BRW-17`), no overshoot | settles in about 200 ms |
| Focus outline and glow | slide from the old card's place to the new one, ease out | 120 ms |
| Card scale on focus | 1.00 to 1.04, ease out | 120 ms |
| A new screen, page, list or card | fade in | 150 ms |
| Hero backdrop | crossfade to the new picture | 150 ms |
| A poster that has just arrived | fades in over the placeholder | 150 ms |
| Error panel, toasts, status lines | fade in | 150 ms |
| Player overlay | fades in and out | 150 ms |

`[appearance] animations = off`, or `Animations` in settings, turns all of it off: scrolls and the ring jump, the rest appears at once, as in 0.9. Skeleton shimmer is not used (static `surface0` blocks at 55 % opacity).

## Screens

- **Home.** Hero on top (backdrop of the focused card under a scrim, title, year and run time, two lines of overview: the overview is one paragraph, its line breaks folded into spaces, cut with an ellipsis and clipped to its box, `GL-80`), then the rows under it, scrolling: Continue Watching (landscape cards, 16:9, progress bar), the rows the data layer adds (Next Up, Latest: plain rows in the same style), Libraries (posters). The page heading and `Sign out` / `Servers` sit at the bottom. No art: the hero shows text on `base`.
- **Library, series, season, search.** Heading (in a library the sort and filter bar sits to the right of it on the same line, with 48 px buttons), then a grid of poster cards (episodes as landscape cards). Loading shows skeleton cards; empty and error show a centred card with a short line and, for errors, `Try again`.
- **Title.** Backdrop full width behind a scrim, large title, chips (year, run time, rating, watched), overview (at most four lines, three on a series page, line breaks kept, an ellipsis when it is longer, `GL-80`), the primary button (`Resume from …` or `Play`), then `Play from the start`. A series page has the same parts, with the next-up episode as the primary button and, under the buttons, a `Seasons` row, or the list of its episodes when the series has one season (`GL-46`, `GL-48`: wide rows with the episode's picture, number and full title, air date, run time and overview, as on a season page); an episode page links up with `Go to series` in its options (`GL-47`). Under the buttons (under the seasons or episodes on a series page) a `Cast & Crew` row of round photos with the name and role, as the official Jellyfin apps show it (`GL-100`, `GL-101`); `accept` opens the **Person** page: a large photo, name, birth line, a clamped biography and a grid of that person's titles (`GL-102`, `GL-103`).
- **Quit card.** `back` on the first screen dims the screen under a `base` scrim and shows a `mantle` card: the heading `Quit Jellybean?`, one line in `subtext0`, then `Stay` (primary, focused) and `Quit` side by side. It is the only dialog and it is part of the window, so it carries the theme, the focus outline and the scale like every other screen.
- **Player.** Video, and a bottom bar over a scrim: title, a thin progress bar with the time, the state. It fades in on a key press and out after a few seconds. Track lists use the same card look as other panels.
