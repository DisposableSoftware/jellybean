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
