# Servers and sign-in

Jellybean talks to Jellyfin servers. The user keeps a list of servers, signs in to each one, and picks one to use. Everything here works with a gamepad or a TV remote alone (`PROD-7`), except typing, which needs a keyboard (`ACCT-18`).

API reference: the [Jellyfin OpenAPI](https://api.jellyfin.org/) (checked against 12.4.0). Server 10.8 or newer.

## Requirements

### Server list

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `ACCT-1` | The first screen is the server list: one row per saved server (its name, its address, and the signed-in user or `Not signed in`), then `Add server`. Focus starts on the first server, or on `Add server` when the list is empty. | planned | manual (screenshot, headless, with and without servers) |
| `ACCT-2` | `accept` on a server that has a session opens it (`ACCT-12`), after checking the session (`ACCT-11`). `accept` on a server without one opens its sign-in screen (`ACCT-7`). | planned | `jellyfin::tests` (fake server), manual |
| `ACCT-3` | `options` on a server offers `Sign out` (when it has a session) and `Remove`. `Remove` asks `Remove <name>?` with `Remove` and `Keep`, focus on `Keep`, and drops the server and its token. | planned | manual (screenshot, headless) |
| `ACCT-4` | One session per server. To sign in as another user, sign out first. | planned | manual |

### Adding a server

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `ACCT-5` | `Add server` opens a screen that lists the Jellyfin servers found on the local network and are not saved yet (`ACCT-6`), then `Enter address`. `accept` on a found server saves it and opens its sign-in screen. | planned | manual (screenshot, headless, fake responder) |
| `ACCT-6` | Discovery sends the UDP broadcast `Who is JellyfinServer?` to port 7359 when the screen opens and every 5 seconds while it stays open, and lists each reply once, by its `Id`, with its `Name` and `Address`. A network error or no reply lists nothing and never stops `Enter address`. | planned | `discovery::tests` (loopback responder, duplicate reply, malformed reply) |
| `ACCT-7` | `Enter address` shows a text field. The user may type `host`, `host:port`, or a full `http://` or `https://` URL, with an optional path. An address with no scheme and no port is tried as `http://host:8096`; with a port and no scheme, as `http://host:port`. `accept` asks `GET /System/Info/Public`. A Jellyfin answer saves the server and opens its sign-in screen. A failure shows `Can't reach <address>` or `That isn't a Jellyfin server`, and the field keeps its text. | planned | `address::tests` (each form), `jellyfin::tests` (fake server: success, refused, not Jellyfin) |
| `ACCT-8` | A server that is already saved (same `Id` from `/System/Info/Public`) is not added twice: adding it opens its existing entry. | planned | `accounts::tests`, `jellyfin::tests` |

### Signing in

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `ACCT-9` | The sign-in screen shows the server's name and, when `GET /QuickConnect/Enabled` says `true`, **Quick Connect**: a large six-digit code, a line saying where to enter it (another signed-in Jellyfin client: Settings, Quick Connect), and `Use password` below it. When Quick Connect is off or the check fails, the password form shows instead. | planned | `jellyfin::tests` (enabled, disabled, failing), manual (screenshot, headless) |
| `ACCT-10` | Quick Connect: `POST /QuickConnect/Initiate` gives a code and a secret. The app asks `GET /QuickConnect/Connect?secret=` every 3 seconds. When it answers `Authenticated: true`, the app sends `POST /Users/AuthenticateWithQuickConnect` with the secret, saves the session and opens it (`ACCT-12`). When the code expires, the app starts a new one and shows it. Leaving the screen stops the polling. | planned | `jellyfin::tests` (fake server: pending, approved, expired, leaving), manual against a real server |
| `ACCT-11` | The password form has `Username`, `Password` and `Sign in`. `POST /Users/AuthenticateByName` sends them once. A wrong name or password shows `Wrong username or password` and keeps the username. An empty password is allowed. The password is never stored, shown or written to stderr. | planned | `jellyfin::tests` (success, 401, empty password), `accounts::tests` (nothing in the file) |
| `ACCT-12` | Opening a server that has a session first asks `GET /Users/Me`. A `401` drops the token and opens the sign-in screen with `Your session ended. Sign in again.` A server that does not answer shows `Can't reach <name>`, keeps the token, and stays on the list. A good answer opens the signed-in screen: the server's name, the user's name, `Sign out` and `Back to servers`. Browsing replaces this screen later (`PROD-6`). | planned | `jellyfin::tests` (valid, 401, unreachable), manual (screenshot, headless) |
| `ACCT-13` | `Sign out` sends `POST /Sessions/Logout` (a failure is ignored), drops the token, keeps the server in the list, and returns to the list. | planned | `jellyfin::tests`, `accounts::tests` |

### Requests and storage

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `ACCT-14` | Every request carries `Authorization: MediaBrowser Client="Jellybean", Device="<hostname>", DeviceId="<id>", Version="<version>"`, and `Token="<token>"` once there is one. The `DeviceId` is a random UUID made on first run and kept. | planned | `jellyfin::tests` (the header on each request), `accounts::tests` (the id is stable) |
| `ACCT-15` | The device id and the servers (id, name, address, user name, user id, token) are kept in `$XDG_STATE_HOME/jellybean/accounts.ini` (GLib key-file). The folder is created with mode 0700 and the file with 0600, and writes are atomic. A file that cannot be read or parsed is warned about and treated as empty, and is never overwritten before the user adds a server. Tokens are never printed or shown. | planned | `accounts::tests` (round trip, modes, bad file), manual (`ls -l`) |
| `ACCT-16` | Requests run asynchronously on the main loop, time out after 15 seconds, and a pending request is cancelled when the user leaves its screen with `back`. The main loop never blocks on the network. | planned | `jellyfin::tests` (timeout, cancel), manual |
| `ACCT-17` | A certificate that does not verify is an error (`Can't verify <name>'s certificate`) with no way to override it. Plain `http://` is allowed. | planned | manual against a server with a bad certificate; `jellyfin::tests` for the message |
| `ACCT-18` | When a text field takes focus and `SteamGameId` is set (the app runs as a Steam game), the hint bar adds `Steam+X  Keyboard`, because Game Mode opens its on-screen keyboard with that chord. | planned | `window::tests` (the hint appears with the variable set), manual on a Steam Deck |

## Implementation notes

- HTTP is libsoup 3 through the `soup3` crate, and JSON is `serde_json`. Both were approved for this feature. Discovery uses `gio::Socket` (UDP, broadcast), which needs no crate.
- Jellyfin clients send the `Authorization: MediaBrowser ...` header described in the [Jellyfin API clients notes](https://api.jellyfin.org/). The `Token` field is added after sign-in. `X-Emby-Authorization` is the old name for the same header; do not use it.
- Quick Connect needs it turned on in the server's dashboard. The server removes unused codes after a while: the status code the Connect call returns for an expired code is not confirmed, so treat any non-success from Connect as expired once, ask for a new code, and show an error if that fails too.
- `accounts.ini` is separate from `state.ini` (see [configuration.md](configuration.md)): it holds secrets, so it has its own mode and is never copied into logs or bug reports.
- Tests of the Jellyfin calls run against a small fake server on `127.0.0.1` built with `std::net`, since libsoup 3 has no server of its own.
- TLS needs `glib-networking` at run time (`INT-44`).
