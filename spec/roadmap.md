# Roadmap

The order of approved work: `planned` requirements, and `partial` ones with a known bug from `/bug`. Change it here when priorities change. `/implement` works through this file: the verification backlog first, then the requirements in the order listed.

1. `LOOK-3`: the four Catppuccin palette files.
2. `CONF-6`, `CONF-7`: `[appearance]` keys (`flavor`, `accent`, `opacity`).
3. `LOOK-2`, `LOOK-5`, `LOOK-6`: theme module and the generic scoped `style.css`; the window gets its binary-name class.
4. `LOOK-7`: the user's `style.css`.
5. `LOOK-4`: `flavor = gtk`.
6. `LOOK-8`: selection contrast test.
7. `KEY-5`, `WIN-5`: the `?` shortcut overlay.
8. `INT-42`, `INT-43`: symbolic icon, README shape and Catppuccin credit.
9. Packaging for the Steam Machine, in this order: (done: `PKG-3`, `PKG-4`, `PKG-5`, `PKG-6`; `PKG-1` and `PKG-2` wait for hardware, see the backlog) `PKG-12` (artwork and icon); `PKG-7` (release assets); `PKG-8`, `PKG-9`, `PKG-10`, `PKG-14`, `PKG-11` (the installer); `PKG-13` with `KEY-10` (the Steam Input layout). Browsing and playback (the rest of `PROD-6`) follow in their own `/feature` runs.

These bring the template in line with the [style guide](https://github.com/DisposableSoftware/style-guide). Apps copy the theme module, palette files and `style.css` from the template afterwards, so keep them generic.

## Verification backlog

Built requirements that are not fully verified. Clear these before starting new planned work.

- `KEY-7`: wait for the app menu and the first screen with options.
- `KEY-8`: wait for the player screen.
- `KEY-9`: try a CEC remote on a Steam Machine (`wev` for the key names).
- `ACCT-5`, `ACCT-6`: list servers from a real discovery reply on a LAN.
- `ACCT-10`: Quick Connect against a real Jellyfin server (also the code-expiry status).
- `ACCT-18`: the Steam+X keyboard chord in Game Mode on a Deck.
- `INT-44`: a successful https session.
- `PKG-1`, `PKG-2`: run the AppImage on a Steam Machine and a Steam Deck (GPU renderer, Game Mode, user namespaces).

