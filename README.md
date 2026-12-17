<h1 align="center">Jellybean</h1>

<p align="center">A starting point for GTK 4 apps on Wayland.</p>

> [!WARNING]
> **Certified, artisanal, vibe-coded slop.**
>
> No human has read this code. An AI wrote all of it while a person said "yeah, looks
> good" and pressed Enter a lot.



## Install

```sh
nix run github:DisposableSoftware/jellybean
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

## Usage

```sh
jellybean            # open a window
jellybean --help
man jellybean        # every binding and setting
```

Settings live in `~/.config/jellybean/config.ini` and keybindings in
`~/.config/jellybean/keybindings.ini`. Both are created on first start with every
default commented out; remove the `# ` from a line to change it.

## Development

What the app does is written down in [`spec/`](spec/README.md); see
[`CLAUDE.md`](CLAUDE.md) for how changes are made.

```sh
nix develop                 # cargo, clippy, rustfmt, rust-analyzer, GTK 4
cargo run
cargo clippy --all-targets -- -D warnings
cargo test
nix build                   # ./result/bin/jellybean
scripts/manual/headless.sh scripts/manual/smoke.sh
```

## License

MIT, see [LICENSE](LICENSE).

