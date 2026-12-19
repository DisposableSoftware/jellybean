# Product

A controller-first Jellyfin client for the Steam Deck and Steam Machine, built for Steam Game Mode and the couch. Display name **Jellybean**, binary `jellybean`, app ID `io.github.DisposableSoftware.Jellybean`.

## Requirements

| ID | Requirement | Status |
|----|-------------|--------|
| `PROD-1` | Lightweight and minimal: few dependencies, no libadwaita, fast startup. | done (ongoing constraint) |
| `PROD-2` | Follow a freedesktop/XDG spec wherever one exists for the behaviour (see [integration.md](integration.md)). | done (ongoing constraint) |
| `PROD-3` | Simple toolchain: `cargo` inside a Nix devshell, nothing else. | done |
| `PROD-4` | Easy NixOS integration. | done (see `INT-20`…`INT-24`) |
| `PROD-5` | Every action has a keybinding users can change (see [keybindings.md](keybindings.md)). | done (ongoing constraint) |
| `PROD-6` | Browse and play media from one Jellyfin server: sign in, libraries, search, continue watching, playback with audio and subtitle selection, and watched-state reporting. | partial: every part is built and checked against a fake Jellyfin server (`BRW`, `PLAY`); nothing has been played from a real server yet (`ACCT-10`, `INT-44`) |
| `PROD-7` | Every screen works with a gamepad alone (through Steam Input, as keys, `KEY-10`), and with a TV remote over HDMI-CEC (`KEY-9`). CEC remotes arrive as ordinary key events, so the app maps keys and has no CEC-specific code unless a spec row says otherwise. | planned |
| `PROD-8` | Video plays through libmpv with hardware decoding and direct play where the server allows it. | partial: libmpv plays with software decoding and direct play against the fake server; hardware decoding is on (`hwdec=vaapi,vaapi-copy`) but unconfirmed (`PLAY-3`) |
| `PROD-9` | Runs in Steam Game Mode as a non-Steam game, and in a desktop session. | planned |

## Style guide

The shared look, feel and wording of DisposableSoftware apps is described in the [DisposableSoftware style guide](https://github.com/DisposableSoftware/style-guide). It is a reference, not a requirement: where it and this spec disagree, this spec wins. Look rules that apps adopt from it are `LOOK-n` rows in [appearance.md](appearance.md), each naming the guide page it comes from. The palette is [Catppuccin](https://catppuccin.com), made by the Catppuccin community, and is credited to them wherever it is shown or shipped.

## Non-goals

- Not a Jellyfin admin tool: no library, user or server management.
- No downloads or offline playback, no Live TV or DVR, and no music playback in the first version.
- No pointer-first UI: a mouse works, but nothing needs one.
- No way to accept a certificate that does not verify, and no proxy settings beyond the system's.
- One session per server, no profile switching inside a server.
- No libadwaita. It fights custom theming and transparency.

## Stack constraints

- Rust and gtk4-rs (`gtk4` 0.11 with feature `gnome_49`).
- Use GIO/GLib for anything they provide (XDG dirs, MIME, files, D-Bus) rather than reimplementing it or adding a crate.
- HTTP is libsoup 3 through the `soup3` crate and JSON is `serde_json`; no other HTTP client or async runtime.
- Ask before adding a crate.
- File I/O is async through GIO. The main loop never blocks on I/O.
