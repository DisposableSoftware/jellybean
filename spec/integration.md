# Integration

## XDG / freedesktop

| ID | Spec | Requirement | Status |
|----|------|-------------|--------|
| `INT-1` | Base Directory | Config, cache and state paths come from `glib::user_config_dir()` / `user_cache_dir()` / `user_state_dir()`. They are never hard-coded as `~/.config`. | done |
| `INT-2` | Desktop Entry | `io.github.DisposableSoftware.Jellybean.desktop`: `Name=Jellybean`, `Exec=jellybean`, `Icon=io.github.DisposableSoftware.Jellybean`, `StartupWMClass=io.github.DisposableSoftware.Jellybean`, and a New Window action. It passes `desktop-file-validate`. | done |

## Nix

| ID | Requirement | Status |
|----|-------------|--------|
| `INT-20` | The flake exports `packages.<system>.default`, `devShells.<system>.default`, `overlays.default` (attr `jellybean`), `nixosModules.default` and `homeManagerModules.default`, for x86_64-linux and aarch64-linux. | done |
| `INT-21` | The package installs `bin/jellybean` (wrapped by `wrapGAppsHook4`), the desktop entry, the app icon, the AppStream metainfo (`INT-41`), both example files (`CONF-2`) and the man page (`INT-32`). `nix build` runs the unit tests and the spec tests. | done |
| `INT-22` | NixOS module `programs.jellybean`: `enable`, `package`. | done |
| `INT-23` | Home-manager module `programs.jellybean`: `enable`, `package`, `settings` (generates `config.ini`), `keybindings` (binding name to a list of keys; generates `keybindings.ini`, lists joined with `;`). | done |
| `INT-24` | `nix flake check` passes, and it runs `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` as well as the tests. | done |
| `INT-44` | The package builds against libsoup 3 and the wrapped binary finds `glib-networking`, so `https://` servers connect; the devshell has both. | partial: it builds and the wrapped binary reaches the TLS handshake (`scripts/manual/tls.sh`: a certificate error, not a missing module), but a successful https session with a trusted certificate has not been made |

## Command line and manual

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `INT-30` | `jellybean --help` (or `-h`) prints a short help to stdout and exits with status 0, without opening a window or reaching a running instance: the usage line, the options, the paths of `config.ini` and `keybindings.ini`, and a pointer to `jellybean(1)`. | done | `cli::tests::help_and_version` |
| `INT-31` | `jellybean --version` (or `-V`) prints `jellybean <version>`, the version in `Cargo.toml`, and exits with status 0 in the same way. | done | `cli::tests::help_and_version` |
| `INT-32` | The man page `jellybean(1)` documents the synopsis and options, every binding in the default bindings table with its description and default keys, how to override one (`KEY-2`), where the config files live and how they are created (`CONF-3`), every key in the config defaults table with its allowed values and default, and files and environment variables. It renders with `man` without warnings. | done | `spec_tests::man_page_matches_spec`, manual (`man --warnings=all -l data/jellybean.1`) |
| `INT-41` | AppStream metainfo, `share/metainfo/io.github.DisposableSoftware.Jellybean.metainfo.xml`: ID, name, summary, a description that keeps the README's warning, the launchable desktop entry, licences, developer, homepage and the current release. It passes `appstreamcli validate --no-net`. | done | manual (`appstreamcli validate --no-net`) |
| `INT-42` | A symbolic app icon, `io.github.DisposableSoftware.Jellybean-symbolic.svg` (one colour), is installed beside the full-colour icon. The full-colour icon is flat Catppuccin mocha with no text. Style guide: layout.md, "Icons". | planned | manual (`nix build`; the file is in `share/icons`) |
| `INT-43` | The README follows the style guide's shape: centred icon and name, a one-line tagline, the vibe-coded warning, and a Credits section that credits [Catppuccin](https://catppuccin.com) and its community with links. Style guide: readme.md. | planned | manual |
