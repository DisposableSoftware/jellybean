# Configuration

## Requirements

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `CONF-1` | Settings are read from `$XDG_CONFIG_HOME/jellybean/config.ini` (GLib key-file / INI syntax) when the app starts. A missing file is not an error. A file that can't be read or parsed is warned about, and the defaults are used. Every key is optional. Changes apply on restart. | done | `config::tests` |
| `CONF-2` | `data/config.example.ini` lists every setting with its default, and `data/keybindings.example.ini` every binding with its default keys. Both are installed to `share/doc/jellybean/`. | done | `spec_tests::example_config_matches_spec` |
| `CONF-3` | When the app starts and `config.ini` or `keybindings.ini` doesn't exist, it creates the missing file (and the folder) from the example (`CONF-2`), with every line commented out, so the file changes nothing until a line is uncommented. A file that exists is never written to, whether it is a regular file, a symlink (as with dotfiles or home-manager) or a dangling symlink. If a file can't be created, that is warned about and the app starts normally. | done | `config::tests` |
| `CONF-4` | `[window] width` and `height`: the size of new windows in logical px, clamped to 300–8192 and 200–8192. The defaults are 1280 and 720. | done | `config::tests`, `spec_tests` |
| `CONF-5` | `[view] greeting`: the text the window shows (`WIN-1`). | dropped | superseded by `ACCT-1`: the first screen is the server list, so there is no text to set |
| `CONF-6` | `[appearance] flavor`: `latte`, `frappe`, `macchiato`, `mocha` or `gtk`, default `mocha`. An unknown value falls back to `mocha` with a warning. Style guide: palette.md, "Config". | planned | `config::tests`, `spec_tests` |
| `CONF-7` | `[appearance] accent`: one of the 14 Catppuccin accent names, default `mauve`, with unknown values falling back to `mauve`; and `opacity`, 0.0 to 1.0 clamped, default `0.85`. Style guide: palette.md, "Config". | planned | `config::tests`, `spec_tests` |
| `CONF-8` | `[updates] check`: `true` or `false`, default `true`. When `false` the app does not look for a newer release at start (`UPD-2`); `Check again` still works. | done | `config::tests`, `spec_tests`, `self_update::tests` (`check = false` stops the request at start) |
| `CONF-9` | `[window] fullscreen`: `auto`, `true` or `false`, default `auto` (`WIN-7`). An unknown value falls back to `auto` with a warning. | done | `config::tests`, `spec_tests::config_defaults_match_spec`, `spec_tests::example_config_matches_spec`, `spec_tests::man_page_matches_spec` |
| `CONF-10` | `[playback] max_bitrate`: the most the stream may use, in Mbps, `0` (the default) for no limit (`STRM-6`). | planned | `config::tests`, `spec_tests` |

## Defaults

<!-- spec:config:begin -->
| Section | Key | Default |
|---------|-----|---------|
| `window` | `width` | `1280` |
| `window` | `height` | `720` |
| `window` | `fullscreen` | `auto` |
| `updates` | `check` | `true` |
| `playback` | `max_bitrate` | `0` |
<!-- spec:config:end -->

The defaults for `[keybindings]` are in [keybindings.md](keybindings.md).

## Implementation notes

- To add a key, edit the defaults table, `Config`, `spec_tests::default_value` and `CONFIG_KEY_COUNT`, `data/config.example.ini`, the man page `data/jellybean.1` (`INT-32`) and, if it needs an option, `nix/hm-module.nix`. The spec tests fail until they agree.
- Runtime state the app remembers between sessions (as opposed to settings) belongs in `$XDG_STATE_HOME/jellybean/state.ini`, written atomically, never in `config.ini`. Secrets are the exception: the session tokens live in their own mode-0600 file, `accounts.ini` (`ACCT-15`).
