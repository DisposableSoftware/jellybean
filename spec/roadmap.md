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
9. `KEY-10`: the Steam Input layout. Sign-in and the rest of `PROD-6` follow in their own `/feature` runs.

10. Servers and sign-in (`PROD-6`), in this order: drop the template greeting (`WIN-1`, `CONF-5`); `INT-44`; `ACCT-14`, `ACCT-15`, `ACCT-16` (requests and storage); `KEY-12` (text fields); `ACCT-6`, `ACCT-7`, `ACCT-8` (adding servers); `ACCT-1`, `ACCT-2`, `ACCT-3`, `ACCT-4`, `ACCT-5` (the list); `ACCT-9`, `ACCT-10`, `ACCT-11`, `ACCT-12`, `ACCT-13`, `ACCT-17`, `ACCT-18` (sign-in).

These bring the template in line with the [style guide](https://github.com/DisposableSoftware/style-guide). Apps copy the theme module, palette files and `style.css` from the template afterwards, so keep them generic.

## Verification backlog

Built requirements that are not fully verified. Clear these before starting new planned work.

- `KEY-7`: wait for the app menu and the first screen with options.
- `KEY-8`: wait for the player screen.
- `KEY-9`: try a CEC remote on a Steam Machine (`wev` for the key names).

