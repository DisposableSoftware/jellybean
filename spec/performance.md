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

## Requirements

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `PERF-1` | With `JELLYBEAN_PERF=<file>` set, the app appends timing lines to that file (`first_frame`, `server_list`, `home_open`, `home_content`, `library_open`, `library_content`, `poster`, `key_to_frame`, and a `sample` every 500 ms with the memory in use and the longest time the main loop did not run). With it unset the app does nothing extra. `scripts/manual/perf.sh` turns those lines into the measures in the table above. | done | `scripts/manual/perf.sh` (headless sway, 1280×800, 2026-12-18): the baseline above |
| `PERF-2` | A poster is kept on disk under `glib::user_cache_dir()/jellybean/posters/`, in a file named by the item id, the image tag the server gave and the width asked for (`<id>-<tag>-400`). A poster that is on disk is shown without a request to the server, so it shows at once on a second visit, also after a restart. A new image tag is a new file, so a changed poster is fetched. A cache file that cannot be decoded is deleted and fetched again. The request to the server carries the tag (`&tag=`). | planned | `imagecache::tests`, `scripts/manual/perf.sh` (second visit: no poster requests) |
| `PERF-3` | The poster cache is bounded: it is trimmed to 75% of 256 MiB when it is over 256 MiB, oldest written first, a few seconds after start-up and after every 100 posters written. Writing and trimming never block the main loop. | planned | `imagecache::tests` (the trim order and the bound) |
| `PERF-4` | At most four poster jobs (disk or server) run at a time (`BRW-3`); a job waits without polling. A job whose card was reused for another item or left with its screen is skipped. The last 64 decoded posters stay in memory, so a poster that comes back into view shows in the same frame. | planned | `imagecache::tests` (the memory list), `scripts/manual/perf.sh` |
| `PERF-5` | A library is read in pages of 100 (`startIndex`, `limit`), and the next page is asked for when a card within 40 places of the end is shown, one request at a time. A failed page shows `Couldn't load more` and is asked for again when a card near the end is shown again. | planned | `jellyfin::tests` (the page request), `scripts/manual/perf.sh` (5,000 items, the last card is reached) |
| `PERF-6` | A library is a virtual grid: the number of card widgets depends on the size of the window, not on the size of the library (fewer than 100 at 1280×800 for 5,000 items), and the focus moves between cards as it did, one card per key press, scrolling to keep the focused card in view. | planned | `scripts/manual/perf.sh` (cards created, focus moves), `scripts/manual/browse.sh` |
| `PERF-7` | With the 5,000-item library of `perf.sh` scrolled to the end: a key press reaches the screen within 33 ms at the 95th percentile, the main loop never stalls for more than 50 ms while the focus moves, and the app uses at most 350 MB. | planned | `scripts/manual/perf.sh` |
