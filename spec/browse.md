# Browsing

A first, shallow cut of browsing, enough to judge how the app feels on a TV: a home screen with libraries and Continue Watching, a library as a grid of posters, and a page for a title. Nothing plays yet; playback is its own feature (libmpv).

API reference: the [Jellyfin OpenAPI](https://api.jellyfin.org/) (12.4.0): `GET /UserViews`, `GET /UserItems/Resume`, `GET /Items`, `GET /Items/{id}/Images/Primary`.

## Requirements

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `BRW-1` | Opening a server with a good session (`ACCT-12`) shows its home screen: the server's name, a row `Continue Watching` (the items from `GET /UserItems/Resume?userId=`, left out when there are none), a row `Libraries` (from `GET /UserViews?userId=`), and `Sign out` and `Servers` buttons at the bottom. Each row is one line of cards that scrolls sideways with `left` and `right`; `up` and `down` move between rows. Focus starts on the first card. | planned | `jellyfin::tests` (the calls and their parsing), `scripts/manual/browse.sh` (screenshots) |
| `BRW-2` | A library opens as a grid of its items, sorted by name (`GET /Items?userId=&parentId=&recursive=true&includeItemTypes=Movie,Series,BoxSet&sortBy=SortName&limit=200`), as many columns as fit the width, scrolling down with focus. A library with more than 200 items shows the first 200 and says so. | planned | `jellyfin::tests`, `scripts/manual/browse.sh` |
| `BRW-3` | A card is a poster (2:3) over the title and, when known, the year. The poster is `GET /Items/{id}/Images/Primary?maxWidth=400` for an item that has a primary image tag; until it arrives, and for an item with none, the card shows the title's first letter on a plain tile. Posters load in the background, at most four at a time, and a failed one leaves the tile. | planned | `browse::tests` (the card's text, the placeholder, the four-at-a-time limit), `scripts/manual/browse.sh` |
| `BRW-4` | `accept` on an item opens its page: the poster, the title, the year and run time, the overview, and a `Play` button that says `Playback is not built yet` when selected. `accept` on a library opens it (`BRW-2`). `back` returns to the screen before. | planned | `scripts/manual/browse.sh` |
| `BRW-5` | A request that fails shows a line on the screen (`Can't reach <server>`, or `Your session ended. Sign in again.` after a 401, which also opens the sign-in screen) and a `Try again` button; nothing else on the screen is lost. | planned | `jellyfin::tests` (401, unreachable), `scripts/manual/browse.sh` |
| `BRW-6` | The hint bar on these screens names `Select` and `Back`. Leaving a screen with `back` cancels its pending requests. | planned | manual (screenshot); `jellyfin::tests::leaving_the_screen_stops_polling` for the cancel mechanism |

## Implementation notes

- Requests reuse the Jellyfin client and its `Authorization` header with the token (`ACCT-14`). Responses are read with `serde_json` into small structs; unknown fields are ignored.
- Posters are decoded with `gdk::Texture::from_bytes` (GTK's own PNG and JPEG loaders) and kept in memory for the session, not on disk.
- Not in this cut: paging past 200 items, search, filters, episodes and seasons, watched state, and the home screen's other rows (Next Up, Latest).
