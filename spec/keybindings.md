# Keybindings

## Requirements

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `KEY-1` | Every user-facing action has a binding name, and its defaults are listed in the table below. | done | `spec_tests::keybindings_match_spec` |
| `KEY-2` | Users override a binding in the `[keybindings]` group of `$XDG_CONFIG_HOME/jellybean/keybindings.ini`, writing `name = accel;accel`. An empty value unbinds it. A binding that isn't listed keeps its defaults. | done | `config::tests::reads_settings_and_keybindings_from_their_files`, `ui_tests::gtk` (`keys::tests::accelerators`) |
| `KEY-3` | Unknown binding names and accelerators that can't be parsed are warned about on stderr and skipped. They never crash the app. | done | `ui_tests::gtk` (`keys::tests::accelerators`) (a bad accelerator is dropped) |
| `KEY-4` | Accelerator syntax is GTK's (`gtk_accelerator_parse`): `<Ctrl>`, `<Shift>`, `<Alt>`, `<Super>` plus a GDK key name. A key GDK has no name for (a CEC remote's Select, Exit and Options keys) is written as a hexadecimal keyval, such as `0x10081160`, with no modifiers. | done | `ui_tests::gtk` (`keys::tests::accelerators`) (every default, names and hex keyvals, parses; run with a display) |
| `KEY-5` | A `show-help` binding, default `?` (written `question`), shows the help screen (`WIN-5`) from every screen except the player and while a text field has focus (where `?` types). A gamepad reaches it from the settings screen and the home screen's `options` list (`SET-9`). Style guide: interaction.md, "Keybindings". | partial: not tried on the player, where it is ignored by code only | `spec_tests::keybindings_match_spec`; `scripts/manual/settings.sh` |
| `KEY-6` | Every screen can be used with six navigation bindings: `up`, `down`, `left` and `right` move focus to the nearest item in that direction, `accept` activates the focused item, and `back` returns to the previous screen. On the first screen `back` opens the quit card (`LOOK-23`): `Quit Jellybean?` with `Stay` and `Quit`, focus on `Stay`. While the card is open `back` is `Stay`, `accept` presses the focused button, `left` and `right` move between the buttons, and `menu`, `show-help` and `options` do nothing. | done | `ui_tests::gtk` (`window::tests::focus_moves_with_the_navigation_actions`, run by `scripts/manual/unit.sh`) (the four directions move to the nearest button, `accept` is registered), `screens::tests::the_quit_card_asks_and_stays` (card open, focus on `Stay`, `left`/`right`, `back` is `Stay`), `scripts/manual/input.sh` (headless sway: `back` opens the card, focus on `Stay`, `accept` and `back` stay, right then `accept` quits) |
| `KEY-7` | Two more bindings serve every screen: `menu` opens the settings screen (`SET-1`), and `options` opens the options for the focused item (on a title page: mark watched or unwatched, `BRW-9`; on the player: audio and subtitles, `PLAY-6`). A screen without options ignores `options`. | partial: `menu` opens settings (`SET-1`); `options` works on the server list, the title page and the player, and on home once `SET-9` is done | `spec_tests::keybindings_match_spec` |
| `KEY-8` | Five playback bindings act on the player screen and do nothing elsewhere: `play-pause`, `seek-back`, `seek-forward`, `next` and `previous`. `next` and `previous` play the next or previous episode of the series (`PLAY-8`). In a library sorted by name they jump to the next or previous letter (`BRW-12`); on other screens they do nothing. | partial: every binding works on the player screen (`PLAY-4`, `PLAY-8`); the default chords `Shift+N` and `Shift+P`, and the remote's `AudioNext` and `AudioPrev`, were not sent by a real keyboard or remote (headless wtype sends a shifted letter without the modifier), so those defaults are unconfirmed | `spec_tests::keybindings_match_spec`; `scripts/manual/player.sh` and `series.sh`; manual: `Shift+N` and `Shift+P` on a keyboard, the next and previous keys on a CEC remote |
| `KEY-9` | The default keys cover a CEC remote and a keyboard with the same bindings. A CEC remote reaches the app as ordinary key events from the kernel, so no binding is CEC-specific: Select is `accept`, the remote's arrows are `up`, `down`, `left` and `right`, Exit is `back`, the remote's Contents Menu key is `menu`, and the play, pause, stop, rewind, fast-forward, next and previous keys are the playback bindings. | partial: the defaults follow the kernel CEC keymap, but no CEC remote has been tried | `spec_tests::keybindings_match_spec`; manual on a Steam Machine with a TV remote (`wev` for the key names) |
| `KEY-10` | Jellybean sees a gamepad as keys: a Steam Input layout (`data/steam-input/`, one file for the Steam Deck and one each for Xbox and generic gamepads, installed with the app, `PKG-13`) maps the D-pad and left stick to the arrow keys, A to `accept`, B to `back`, X to `play-pause`, Y to `options`, Start to `menu`, the shoulder buttons to `previous` and `next`, and the triggers to `seek-back` and `seek-forward`. The app reads no gamepad itself. Both Steam OS Game Mode and a desktop session with Steam running then work with the controller alone. | partial: the layout files exist and are tested key by key, but none has been loaded in Steam or tried on a Deck | `PKG-13`, `layout_tests`; manual on a Deck (the layout imports, each button reaches its binding)|
| `KEY-11` | Keyboard focus is always visible on every screen, also after a click or a touch, so a user with a remote or controller always sees the focused item. | done | `ui_tests::gtk` (`window::tests::focus_moves_with_the_navigation_actions`, run by `scripts/manual/unit.sh`) (focus-visible is forced back on); not tried with a real click |
| `KEY-12` | While a text field has focus, a key that the field types or edits with (a printable character with or without Shift, `left`, `right`, BackSpace, Delete) goes to the field, even when a binding uses it. Every other binding (`up`, `down`, `accept`, Escape, media keys, Ctrl combinations) still acts. | done | `ui_tests::gtk` (`keys::tests::typing_keys`: which keys a field keeps), `scripts/manual/signin.sh` (a username with letters and `o`, a password edited with Backspace) |

## Default bindings

<!-- spec:keybindings:begin -->
| Name | Action | Default keys |
|------|--------|--------------|
| `new-window` | `win.new-window` | `<Ctrl>n` |
| `close-window` | `window.close` | `<Ctrl>w` |
| `up` | `win.focus-up` | `Up` |
| `down` | `win.focus-down` | `Down` |
| `left` | `win.focus-left` | `Left` |
| `right` | `win.focus-right` | `Right` |
| `accept` | `win.accept` | `Return`, `KP_Enter`, `0x10081160` |
| `back` | `win.back` | `Escape`, `BackSpace`, `0x100810ae` |
| `menu` | `win.menu` | `F10`, `MenuKB` |
| `show-help` | `win.show-help` | `question` |
| `options` | `win.options` | `o`, `0x100811b6` |
| `play-pause` | `win.play-pause` | `space`, `AudioPlay`, `AudioPause` |
| `seek-back` | `win.seek-back` | `<Ctrl>Left`, `AudioRewind` |
| `seek-forward` | `win.seek-forward` | `<Ctrl>Right`, `AudioForward` |
| `next` | `win.next` | `<Shift>n`, `AudioNext` |
| `previous` | `win.previous` | `<Shift>p`, `AudioPrev` |
| `quit` | `app.quit` | `<Ctrl>q` |
<!-- spec:keybindings:end -->

## Implementation notes

- To add a binding, edit the table above, `keys::BINDINGS`, `data/keybindings.example.ini` and the man page's KEY BINDINGS section (`INT-32`). The spec tests fail until they agree.
- Every binding runs through one capture-phase `ShortcutController` on the window (`keys::controller`), not `set_accels_for_action`, so a key GTK can't name (`KEY-4`) works the same way. `KEY-12` makes it skip a key that an `Editable` with focus handles itself.
- **CEC keys.** The kernel's CEC keymap (`drivers/media/rc/keymaps/rc-cec.c`) turns Select into `KEY_OK`, Exit into `KEY_EXIT`, Contents Menu into `KEY_MENU`, Pause-Play into `KEY_PLAYPAUSE` and Play, Pause and Stop into `KEY_PLAYCD`, `KEY_PAUSECD` and `KEY_STOPCD`. The remote's own Back button usually sends Exit; CEC's `KEY_BACK` is "Backward", not Back. GDK 4.24 has no name for `KEY_OK`, `KEY_EXIT` and `KEY_CONTEXT_MENU` (keysyms `XF86Ok` `0x10081160`, `XF86Exit` `0x100810ae`, `XF86ContextMenu` `0x100811b6`), and `gtk_accelerator_parse` rejects the name, so the defaults use keyvals (`KEY-4`). The other media keys are `AudioPlay`, `AudioNext` and so on: GDK drops the `XF86` prefix. Nothing here is confirmed on a Steam Machine: check with `wev` before `KEY-9` is `done`. Some TVs keep or rewrite remote keys (Anynet+, Bravia Sync), so a key that never arrives is a TV setting, not a bug.
- **Playback keys on text screens.** Unmodified letters and `space` fire while typing in a text field (see the note above). `play-pause` and `o` are safe only because the sign-in screen is the one screen with text fields: the capture-phase `ShortcutController` must let an `Editable` keep them.
- **Steam Input layout (`KEY-10`).** Steam's own controller config format (a `.vdf` template) is read from the user's Steam folder, so the app can ship it but cannot apply it. The README says how to pick it for the non-Steam shortcut. The layout is not yet checked on a Deck.
