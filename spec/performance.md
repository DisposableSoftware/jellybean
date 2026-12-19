# Performance

Jellybean must feel snappy on a Steam Deck. This file says how it is measured and what it promises. The numbers are measured in a headless sway on a desktop PC (1280×800, scale 1) against the fake server, not on a Deck, so they show the shape and the regressions, not the Deck's absolute times. Re-run on a Deck before trusting a budget.

## Measuring

`scripts/manual/perf.sh` runs the app against `scripts/manual/fake-jellyfin.py` with a 5,000-title library and 40 ms of delay on every answer (30 ms on every poster), with a saved session so it skips sign-in. The app writes its own timings when `JELLYBEAN_PERF` names a file (`src/perf.rs`).

```sh
HEADLESS_RES=1280x800 HEADLESS_SCALE=1 scripts/manual/headless.sh scripts/manual/perf.sh
```

### Baseline (before any `PERF` work, 2026-12-18)

| Measure | Before |
|---------|--------|
| Cold start to first frame | 532 ms |
| Home: open to content | 83 ms (1047 ms from the first frame to content, with the `GET /Users/Me` check first) |
| Library open to content (200 items, the cap) | 52 ms |
| Focus move, key to next frame: median / p95 / max | 11.7 / 19.2 / 42.0 ms |
| Main loop stall while moving focus | 24 ms |
| Second visit to the same library: posters fetched again | 200 of 200 |
| Largest main loop stall in the whole run | 629 ms |
| Memory (RSS) after two visits to a 200-item library | 573 MB |

### After `PERF-2` to `PERF-10` (2026-12-18, the same run, after the merge with the new look; Next Up and Recently Added rows on)

| Measure | Before | After |
|---------|--------|-------|
| Cold start to first frame | 532 ms | 519 ms (not worked on) |
| Home: open to content | 83 ms | 196 ms the first time (new look: hero, landscape cards, 5 requests); 3 ms from the cache on a second visit, 45 ms until the refresh is in |
| Library open to content | 52 ms (first 200 of 5,000) | 50 ms (first 100 of 5,000, the rest in pages) |
| Posters asked for on opening a library | 204 | 14 |
| Second visit to the library: posters fetched again | 200 | 0 |
| Focus move, key to next frame: median / p95 / max | 11.7 / 19.2 / 42.0 ms | 10.7 / 17.9 / 19.9 ms (at 1,700 items deep) |
| Main loop stall while moving focus | 24 ms | 25 ms (once; the median stall is under 5 ms) |
| Card widgets for the library | 200 | 193 (for 5,000 items) |
| Memory (RSS) | 573 MB | 472 MB (325 MB of it at start) |

## Requirements

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `PERF-1` | With `JELLYBEAN_PERF=<file>` set, the app appends timing lines to that file (`first_frame`, `server_list`, `home_open`, `home_content`, `library_open`, `library_content`, `poster`, `key_to_frame`, and a `sample` every 500 ms with the memory in use and the longest time the main loop did not run). With it unset the app does nothing extra. `scripts/manual/perf.sh` turns those lines into the measures in the table above. | done | `scripts/manual/perf.sh` (headless sway, 1280×800, 2026-12-18): the baseline above |
| `PERF-2` | A poster or a backdrop (on landscape cards, behind home and on a title page) is kept on disk under `glib::user_cache_dir()/jellybean/posters/`, in a file named by `p` or `b`, the item id, the image tag the server gave and the width asked for (`p-<id>-<tag>-400`). A picture that is on disk is shown without a request to the server, so it shows at once on a second visit, also after a restart. A new image tag is a new file, so a changed poster is fetched. A cache file that cannot be decoded is deleted and fetched again. The request to the server carries the tag (`&tag=`). Backdrops are decoded after the next frame is drawn, as posters are. | done | `imagecache::tests`, `jellyfin::tests::a_poster_request_carries_the_image_tag`, `scripts/manual/perf.sh` (headless sway, 1280x800, 2026-12-18): the second visit to a library asked the server for 0 posters |
| `PERF-3` | The poster cache is bounded: it is trimmed to 75% of 256 MiB when it is over 256 MiB, oldest written first, a few seconds after start-up and after every 100 posters written. Writing and trimming never block the main loop. | partial: the trim order and bound are unit-tested and the trim runs after 100 writes and 5 s after start, but no run has filled 256 MiB, so the real trim on a big folder is not seen | `imagecache::tests::a_trim_removes_the_oldest_down_to_the_target`, `imagecache::tests::a_poster_is_written_read_and_removed` |
| `PERF-4` | At most four poster jobs (disk or server) run at a time (`BRW-3`); a job waits without polling. A job whose card was reused for another item or left with its screen is skipped. The last 64 decoded posters stay in memory, so a poster that comes back into view shows in the same frame. | partial: jobs wait without polling, stale and out-of-view cards are skipped, 64 textures stay in memory, and a frame is drawn between two decodes; the decode itself still runs on the main loop (GdkTexture is not `Send` in gtk4-rs and no crate may be added) | `imagecache::tests::the_memory_list_drops_the_least_recently_used`, `scripts/manual/perf.sh`: 14 posters asked for on opening a 5,000-item library (before: 200) |
| `PERF-5` | A library is read in pages of 100 (`startIndex`, `limit`), and the next page is asked for when a card within 40 places of the end is shown, one request at a time. A failed page shows `Couldn't load more` and is asked for again after 3 seconds. | partial: paging works (1,400 items loaded by scrolling, `jellyfin::tests` checks `startIndex` and `limit`), but the `Couldn't load more` path was not driven | `jellyfin::tests::browsing_reads_libraries_continue_watching_and_a_library`, `scripts/manual/perf.sh` |
| `PERF-6` | A library is a virtual grid: the number of card widgets depends on the size of the window, not on the size of the library (193 at 1280×800 for 5,000 items, because GTK keeps 32 rows of cards), and the focus moves between cards as it did, one card per key press, scrolling to keep the focused card in view. | done: 193 card widgets at 1280x800 for 5,000 items (GTK keeps 32 rows of `max_columns` cards; the grid sets `max_columns` to the columns that fit plus 2), the same after scrolling 1,400 items deep | `scripts/manual/perf.sh` (`grid_widgets_for_5000_items`), `scripts/manual/browse.sh` (headless sway, 1280x800, 2026-12-18, screenshot looked at) |
| `PERF-7` | With the 5,000-item library of `perf.sh` scrolled to the end: a key press reaches the screen within 33 ms at the 95th percentile, the main loop never stalls for more than 50 ms while the focus moves, and the app uses at most 350 MB. | partial: key to frame 10.7 ms median and 17.9 ms at the 95th percentile and 19.9 ms at worst, one stall of 25 ms while moving; memory is 472 MB against the 350 MB goal, of which 325 MB is the app at start in headless sway (software GL), so the growth is about 150 MB | `scripts/manual/perf.sh` (headless sway, 1280x800, 2026-12-18) |
| `PERF-8` | Opening the home screen asks for everything at once: `GET /UserItems/Resume`, `GET /UserViews`, `GET /Shows/NextUp`, `GET /Items/Latest` and the session check `GET /Users/Me` are in flight together, and the screen opens before any of them answers (`ACCT-2`, `ACCT-12`). Next Up and Latest failing, or the server not having them, only leaves those rows out. | done: five requests in flight together (`scripts/manual/perf.sh`, 40 ms on every answer: a refresh with a cached home is in after 45 ms); the first home after start takes 196 ms with the new look | `scripts/manual/perf.sh`, `scripts/manual/browse.sh` (rows and the session check in the log) |
| `PERF-9` | The home rows are kept in `glib::user_cache_dir()/jellybean/home-<server id>.json` after each refresh that changed them. Opening home with that file on disk shows its rows before the server has answered; the refresh then replaces them only if the answer differs, and keeps the focus on the same place in the same row. Signing out, or a session that ended, deletes the file. Reading and writing it never blocks the main loop. | done: a second visit shows the cached rows after 3 ms | `homecache::tests`, `scripts/manual/perf.sh` |
| `PERF-10` | The home screen has a row `Next Up` (`GET /Shows/NextUp?userId=&limit=20`) and a row `Recently Added` (`GET /Items/Latest?userId=&limit=20`), between `Continue Watching` and `Libraries`, each left out when empty. They are plain rows of cards (`BRW-3`) that open the item's page (`BRW-4`); how they look is for the style work. | partial: both requests are unit-tested; the rows show on home in the new look (landscape cards for Next Up, poster cards for Recently Added, screenshot looked at); opening an item from them was not driven by hand | `jellyfin::tests::next_up_and_latest_are_read`, `scripts/manual/browse.sh` |
| `PERF-11` | No file or network call blocks the main loop: the longest time the main loop does not run while the app is up, after the first frame, stays under 50 ms in the `perf.sh` run (start-up work before the first frame is counted by `PERF-1`'s cold-start number, not here). | partial: one stall of 25 ms while moving focus, but one of 157 ms in the run after the first sample (not traced; it is near start-up), and start-up before the first frame stalls the loop | `scripts/manual/perf.sh` (`stall_max_ms_after_start`) |
| `PERF-12` | A picture is decoded off the main loop: a worker thread makes the `GdkTexture` (`Texture::from_bytes`, which GDK documents as thread-safe and immutable) and the main loop only gets the finished texture. The decode no longer waits for a frame. | planned | `scripts/manual/perf.sh` (the stall while moving focus, `stall_max_ms_after_start`) |
| `PERF-13` | The memory of a library of 5,000 items stays small: a poster is asked for at the width it is shown at (the card's width at the window's scale, rounded up to a multiple of 100, at least 200 and at most 400; the width is in the cache file name, `PERF-2`), a landscape card's backdrop likewise (at least 300 and at most 640), at most 32 decoded posters stay in memory (`PERF-4`), and a screen keeps at most 3 decoded backdrops. The card of a cell the grid has let go holds no texture. | planned | `scripts/manual/perf.sh` (`rss_max_mb`, before and after), `imagecache::tests` |
| `PERF-14` | Showing the home rows does not stall the main loop: the rows are built a few cards at a time with a frame drawn between, the first row first, and the focus goes to the first card as soon as it exists. A refresh that changes the rows builds the new ones off screen and swaps them in, keeping the focus (`PERF-9`). | planned | `scripts/manual/perf.sh` (`stall_max_ms_after_start`), `scripts/manual/browse.sh` |
