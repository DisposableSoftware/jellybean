# Servers and sign-in

Jellybean talks to Jellyfin servers. The user keeps a list of servers, signs in to each one, and picks one to use. Everything here works with a gamepad or a TV remote alone (`PROD-7`), except typing, which needs a keyboard (`ACCT-18`).

API reference: the [Jellyfin OpenAPI](https://api.jellyfin.org/) (checked against 12.4.0). Server 10.8 or newer.

## Requirements

### Server list

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `ACCT-1` | The first screen is the server list: one row per saved server (its name, its address, and the signed-in user or `Not signed in`), then `Add server`. Focus starts on the first server, or on `Add server` when the list is empty. | done | `scripts/manual/signin.sh` (headless sway; screenshots `1-empty-list` focus on `Add server`, `6-list-signed-out` the row with name, address and `Not signed in`) |
| `ACCT-2` | `accept` on a server that has a session opens its home screen at once (`ACCT-12`, `PERF-8`). `accept` on a server without one opens its sign-in screen (`ACCT-7`). | done | `scripts/manual/signin.sh` (a server without a session opens sign-in), `scripts/manual/perf.sh` (home opens with no request before it) |
| `ACCT-3` | `options` on a server offers `Sign out` (when it has a session) and `Remove`. `Remove` asks `Remove <name>?` with `Remove` and `Keep`, focus on `Keep`, and drops the server and its token. | done | `scripts/manual/signin.sh` (`options` offers Cancel, Sign out and Remove; Cancel keeps the server; Remove asks `Keep` or `Remove` and drops it from `accounts.ini`) |
| `ACCT-4` | One session per server. To sign in as another user, sign out first. | done | `accounts::tests::a_session_is_dropped_by_removing_it` (a server holds at most one session); `scripts/manual/signin.sh` (sign out, then sign in again) |

### Adding a server

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `ACCT-5` | `Add server` opens a screen that lists the Jellyfin servers found on the local network and are not saved yet (`ACCT-6`), then `Enter address`. `accept` on a found server saves it and opens its sign-in screen. | partial: the `Enter address` path and the screen are checked, but no server was ever listed from a discovery reply in the window, because a headless sway has no LAN to broadcast on | `scripts/manual/signin.sh` (screenshot `2-add-server`); `discovery::tests` for the replies |
| `ACCT-6` | Discovery sends the UDP broadcast `Who is JellyfinServer?` to port 7359 when the screen opens and every 5 seconds while it stays open, and lists each reply once, by its `Id`, with its `Name` and `Address`. A network error or no reply lists nothing and never stops `Enter address`. | partial: the probe is tested against a loopback responder, but the broadcast to `255.255.255.255:7359`, the 5-second repeat and a real server's reply have not been tried | `discovery::tests::probing_lists_each_server_once`, `discovery::tests::silence_and_bad_targets_list_nothing`, `discovery::tests::replies` |
| `ACCT-7` | `Enter address` shows a text field. The user may type `host`, `host:port`, or a full `http://` or `https://` URL, with an optional path. An address with no scheme and no port is tried as `http://host:8096`; with a port and no scheme, as `http://host:port`. `accept` asks `GET /System/Info/Public`. A Jellyfin answer saves the server and opens its sign-in screen. A failure shows `Can't reach <address>` or `That isn't a Jellyfin server`, and the field keeps its text. | done | `address::tests::forms`, `address::tests::rejects`, `jellyfin::tests::public_info` (success, not Jellyfin, refused), `scripts/manual/signin.sh` (typing `127.0.0.1:PORT` connects and opens sign-in) |
| `ACCT-8` | A server that is already saved (same `Id` from `/System/Info/Public`) is not added twice: adding it opens its existing entry. | done | `accounts::tests::adding_a_saved_server_updates_it`; found servers already saved are filtered out of the list |

### Signing in

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `ACCT-9` | The sign-in screen shows the server's name and, when `GET /QuickConnect/Enabled` says `true`, **Quick Connect**: a large six-digit code, a line saying where to enter it (another signed-in Jellyfin client: Settings, Quick Connect), and `Use password` below it. When Quick Connect is off or the check fails, the password form shows instead. | done | `jellyfin::tests::quick_connect_enabled_or_not` (on, off, a 500, unreachable), `scripts/manual/signin.sh` (screenshot `4-quick-connect`; with Quick Connect off no code is requested) |
| `ACCT-10` | Quick Connect: `POST /QuickConnect/Initiate` gives a code and a secret. The app asks `GET /QuickConnect/Connect?secret=` every 3 seconds. When it answers `Authenticated: true`, the app sends `POST /Users/AuthenticateWithQuickConnect` with the secret, saves the session and opens it (`ACCT-12`). When the code expires, the app starts a new one and shows it. Leaving the screen stops the polling. | partial: tested against a fake server only. The status code a real Jellyfin gives for an expired code is unconfirmed (an expired code is replaced on any failure of the check), and Quick Connect has not been tried against a real server | `jellyfin::tests::quick_connect_waits_for_approval_then_signs_in`, `jellyfin::tests::an_expired_code_is_replaced`, `jellyfin::tests::leaving_the_screen_stops_polling`, `scripts/manual/signin.sh` (approve from another device, token saved) |
| `ACCT-11` | The password form has `Username`, `Password` and `Sign in`. `POST /Users/AuthenticateByName` sends them once. A wrong name or password shows `Wrong username or password` and keeps the username. An empty password is allowed. The password is never stored, shown or written to stderr. | done | `jellyfin::tests::password_sign_in` (success, 401, empty password), `scripts/manual/signin.sh` (typed with letters, `o` and Backspace; no password in `accounts.ini`) |
| `ACCT-12` | Opening a server that has a session shows its home screen (`BRW-1`) at once and, together with the home rows, asks `GET /Users/Me` (`PERF-8`). A `401` from that or from any home request drops the token and opens the sign-in screen with `Your session ended. Sign in again.` A server that does not answer shows `Can't reach <name>` and `Try again` on the home screen (`BRW-5`), keeps the token and keeps any rows already shown. | done: a good session and a 401 are checked (`signin.sh`); with the server stopped after a first visit, home showed the cached rows under `Can't reach Fake Jelly` and a focused `Try again` (screenshot `unreachable-2-offline` looked at) | `jellyfin::tests::session_check_and_sign_out` (valid, 401, unreachable), `scripts/manual/signin.sh`, `scripts/manual/unreachable.sh` (headless sway, 1280x800, 2026-12-19) |
| `ACCT-13` | `Sign out` sends `POST /Sessions/Logout` (a failure is ignored), drops the token, keeps the server in the list, and returns to the list. | done | `scripts/manual/signin.sh` (logout sent, token dropped, server kept), `jellyfin::tests::session_check_and_sign_out` |

### Requests and storage

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `ACCT-14` | Every request carries `Authorization: MediaBrowser Client="Jellybean", Device="<hostname>", DeviceId="<id>", Version="<version>"`, and `Token="<token>"` once there is one. The `DeviceId` is a random UUID made on first run and kept. | done | `jellyfin::tests::every_request_carries_the_device_header`, `accounts::tests::round_trip_and_modes` (the id is stable), `scripts/manual/signin.sh` |
| `ACCT-15` | The device id and the servers (id, name, address, user name, user id, token) are kept in `$XDG_STATE_HOME/jellybean/accounts.ini` (GLib key-file). The folder is created with mode 0700 and the file with 0600, and writes are atomic. A file that cannot be read or parsed is warned about and treated as empty, and is never overwritten before the user adds a server. Tokens are never printed or shown. | done | `accounts::tests::round_trip_and_modes` (0700, 0600, round trip), `accounts::tests::a_bad_file_is_not_overwritten_by_loading_and_holds_no_password`, `scripts/manual/signin.sh` (`stat`) |
| `ACCT-16` | Requests run asynchronously on the main loop, time out after 15 seconds, and a pending request is cancelled when the user leaves its screen with `back`. The main loop never blocks on the network. | done | `jellyfin::tests::a_silent_server_times_out` (1 s client timeout), `jellyfin::tests::leaving_the_screen_stops_polling` (aborting the page's task stops the requests); every request is an async GIO call on the main loop |
| `ACCT-17` | A certificate that does not verify is an error (`Can't verify <name>'s certificate`) with no way to override it. Plain `http://` is allowed. | done | `jellyfin::tests::errors_read_well`, `scripts/manual/tls.sh` (a self-signed https server: `Can't verify … certificate`, no request reaches it, no override exists) |
| `ACCT-18` | When a text field takes focus and `SteamGameId` is set (the app runs as a Steam game), the hint bar adds `Steam+X  Keyboard`, because Game Mode opens its on-screen keyboard with that chord. | partial: the hint shows with `SteamGameId` set (screenshot `3-address` from `signin.sh`), but whether Game Mode opens its keyboard with Steam+X has not been tried on a Deck | `ui_tests::gtk` (`screens::steam_keyboard_hint`), `scripts/manual/signin.sh` |

## Implementation notes

- HTTP is libsoup 3 through the `soup3` crate, and JSON is `serde_json`. Both were approved for this feature. Discovery uses `gio::Socket` (UDP, broadcast), which needs no crate.
- Jellyfin clients send the `Authorization: MediaBrowser ...` header described in the [Jellyfin API clients notes](https://api.jellyfin.org/). The `Token` field is added after sign-in. `X-Emby-Authorization` is the old name for the same header; do not use it.
- Quick Connect needs it turned on in the server's dashboard. The server removes unused codes after a while: the status code the Connect call returns for an expired code is not confirmed, so treat any non-success from Connect as expired once, ask for a new code, and show an error if that fails too.
- `accounts.ini` is separate from `state.ini` (see [configuration.md](configuration.md)): it holds secrets, so it has its own mode and is never copied into logs or bug reports.
- Tests of the Jellyfin calls run against a small fake server on `127.0.0.1` built with `std::net`, since libsoup 3 has no server of its own.
- TLS needs `glib-networking` at run time (`INT-44`).
