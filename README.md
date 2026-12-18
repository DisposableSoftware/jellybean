<p align="center"><img src="data/io.github.DisposableSoftware.Jellybean.svg" width="96" alt="Jellybean"></p>
<h1 align="center">Jellybean</h1>

<p align="center">A Jellyfin client for the couch: gamepad, TV remote, Steam Deck and Steam Machine.</p>

> [!WARNING]
> **Certified, artisanal, vibe-coded slop.**
>
> No human has read this code. An AI wrote all of it while a person said "yeah, looks
> good" and pressed Enter a lot.

## Features

- A list of Jellyfin servers: find them on the network, or type an address.
- Sign in with a Quick Connect code (approve it from another device) or a password.
- Every screen works with a gamepad or an HDMI-CEC TV remote alone.
- Updates itself from GitHub releases.
- Browse your libraries and Continue Watching as posters; open a title for its details.
- Playback is not built yet: this is a build for trying the look, the controls, Quick Connect
  and the SteamOS install on a Steam Machine or a Deck.

## Install

### SteamOS (Steam Deck, Steam Machine)

In Desktop Mode, leave Steam open (the controller only works as a mouse and keyboard while Steam runs), open
Konsole and run:

```sh
curl -fsSL https://github.com/DisposableSoftware/jellybean/releases/latest/download/install-steamos.sh | bash
```

It installs the latest AppImage as `~/Applications/Jellybean.AppImage` (checked against the
release's `SHA256SUMS`), adds a desktop entry, adds Jellybean to Steam with its artwork, and
puts the Steam Input layouts where Steam lists them. Steam closes for a few seconds while the
shortcut is added and starts again by itself (5 second countdown first, Ctrl+C cancels).
Read [the script](scripts/install-steamos.sh) before you run it. The on-screen keyboard
(Steam+X) types into the terminal, or paste the command from another device.

Then pick the layout once: in Steam, open Jellybean's Controller settings, choose Templates,
and select Jellybean. It maps the D-pad, A, B, X, Y, Start, the bumpers and the triggers to
the keys the app listens for. Steam keeps that choice itself, so the installer cannot make it
for you.

- Run the command again to update. `--version X.Y.Z` picks a version, `--dry-run` says what
  would change, `--no-steam-restart` stops with instructions instead of closing Steam, and
  `-s -- --uninstall` after `bash` removes what it added.
- Flatpak Steam needs `flatpak override --user --filesystem=~/Applications com.valvesoftware.Steam`.
- The AppImage needs unprivileged user namespaces and FUSE 2 (or
  `APPIMAGE_EXTRACT_AND_RUN=1`). It carries its own GTK and Mesa, so it needs nothing else.

### Nix

```sh
nix run github:DisposableSoftware/jellybean
nix build .#appimage        # Jellybean-X.Y.Z-x86_64.AppImage (x86_64-linux)
```

Or as a flake input:

```nix
{
  inputs.jellybean.url = "github:DisposableSoftware/jellybean";

  # NixOS
  imports = [ inputs.jellybean.nixosModules.default ];
  programs.jellybean.enable = true;

  # or home-manager, which can also write the settings
  imports = [ inputs.jellybean.homeManagerModules.default ];
  programs.jellybean = {
    enable = true;
    settings.window.width = 1000;
    keybindings.quit = [ "<Ctrl>q" "<Alt>F4" ];
  };
}
```

### By hand

Download `Jellybean-X.Y.Z-x86_64.AppImage` from a release, check it with
`sha256sum -c --ignore-missing SHA256SUMS`, make it executable and add it to Steam as a
non-Steam game. The `jellybean_*.vdf` files from the release go in Steam's
`controller_base/templates/` folder.

## Updating

Once installed from the AppImage, Jellybean checks GitHub when it starts (at most once an hour). When a
newer release exists the server list shows `Update to X.Y.Z` above the servers: press up to reach
it and select it. It downloads the new AppImage next to the old one, checks it, swaps it in and offers
`Restart now`. The old file stays as `Jellybean.AppImage.previous` for a few seconds. Set
`[updates] check = false` in `config.ini` to stop the check at start. Running the install command
again also updates, and keeps your Steam shortcut and artwork.

## Usage

```sh
jellybean            # open a window
jellybean --help
man jellybean        # every binding and setting
```

### Keyboard, remote and gamepad

Arrow keys move, Enter selects, Escape goes back, `O` opens options, F10 the menu. A TV remote
sends the same keys through the kernel's CEC input (Select, the arrows, Exit and the media
keys). The Steam Input layout turns a gamepad into those keys: D-pad and left stick move,
A selects, B goes back, X plays and pauses, Y opens options, Start opens the menu, the
bumpers go to the previous and next item and the triggers seek. Every binding can be changed
in `~/.config/jellybean/keybindings.ini`.

## Configuration

Settings live in `~/.config/jellybean/config.ini` and keybindings in
`~/.config/jellybean/keybindings.ini`. Both are created on first start with every default
commented out; remove the `# ` from a line to change it. Servers and sign-in tokens are kept
in `~/.local/state/jellybean/accounts.ini` (readable only by you; passwords are never
stored).

## Development

What the app does is written down in [`spec/`](spec/README.md); see
[`CLAUDE.md`](CLAUDE.md) for how changes are made.

```sh
nix develop                 # cargo, clippy, rustfmt, rust-analyzer, GTK 4, libsoup
cargo run
cargo clippy --all-targets -- -D warnings
cargo test
nix build                   # ./result/bin/jellybean
scripts/manual/headless.sh scripts/manual/smoke.sh
scripts/build-appimage.sh   # dist/Jellybean-X.Y.Z-x86_64.AppImage
scripts/manual/steam-install.sh   # the SteamOS installer, against fake Steam folders
```

## Credits

The palette is [Catppuccin](https://catppuccin.com), made by the Catppuccin community. The
artwork text is set in [Inter](https://github.com/rsms/inter) by The Inter Project Authors
(OFL 1.1).

## License

MIT, see [LICENSE](LICENSE).
