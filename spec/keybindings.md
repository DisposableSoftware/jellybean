# Keybindings

## Requirements

| ID | Requirement | Status | Verified by |
|----|-------------|--------|-------------|
| `KEY-1` | Every user-facing action has a binding name, and its defaults are listed in the table below. | done | `spec_tests::keybindings_match_spec` |
| `KEY-2` | Users override a binding in the `[keybindings]` group of `$XDG_CONFIG_HOME/jellybean/keybindings.ini`, writing `name = accel;accel`. An empty value unbinds it. A binding that isn't listed keeps its defaults. | done | `config::tests::reads_settings_and_keybindings_from_their_files`, `keys::tests::accelerators` |
| `KEY-3` | Unknown binding names and accelerators that can't be parsed are warned about on stderr and skipped. They never crash the app. | done | `keys::tests::accelerators` (a bad accelerator is dropped) |
| `KEY-4` | Accelerator syntax is GTK's (`gtk_accelerator_parse`): `<Ctrl>`, `<Shift>`, `<Alt>`, `<Super>` plus a GDK key name. | done | `keys::tests::accelerators` |
| `KEY-5` | A `show-help` binding, default `?`, shows the shortcut overlay (`WIN-5`). Style guide: interaction.md, "Keybindings". | planned | `spec_tests::keybindings_match_spec`; manual |
| `KEY-6` | Every screen can be used with six navigation bindings: `up`, `down`, `left` and `right` move focus to the nearest item in that direction, `accept` activates the focused item, and `back` returns to the previous screen. On the first screen `back` asks `Quit Jellybean?` with `Quit` and `Stay`, focus on `Stay`. | planned | `keys::tests` (each action is bound, and `back` on the first screen asks); manual (screenshot, headless) |
| `KEY-7` | Two more bindings serve every screen: `menu` opens the app menu, and `options` opens the options for the focused item (for a title: audio, subtitles and mark watched). A screen without options ignores `options`. | planned | `spec_tests::keybindings_match_spec`; manual (screenshot, headless) |
| `KEY-8` | Five playback bindings act on the player screen and do nothing elsewhere: `play-pause`, `seek-back`, `seek-forward`, `next` and `previous`. `next` and `previous` change the item in a season or playlist. | planned | `spec_tests::keybindings_match_spec`; the player feature adds the behaviour tests |
| `KEY-9` | The default keys cover a CEC remote and a keyboard with the same bindings. A CEC remote reaches the app as ordinary key events from the kernel, so no binding is CEC-specific: Select is `accept`, the remote's arrows are `up`, `down`, `left` and `right`, Exit is `back`, the remote's Contents Menu key is `menu`, and the play, pause, stop, rewind, fast-forward, next and previous keys are the playback bindings. | planned | `spec_tests::keybindings_match_spec`; manual on a Steam Machine with a TV remote (`evtest` or `wev` for the key names) |
| `KEY-10` | Jellybean sees a gamepad as keys: a Steam Input layout that comes with the app maps the D-pad and left stick to the arrow keys, A to `accept`, B to `back`, Y to `options`, Start to `menu`, the shoulder buttons to `previous` and `next`, and the triggers to `seek-back` and `seek-forward`. The app reads no gamepad itself. Both Steam OS Game Mode and a desktop session with Steam running then work with the controller alone. | planned | manual on a Steam Deck (layout imports, each button reaches its binding); `data/steam-input/` exists and names only keys in the table below |
| `KEY-11` | Keyboard focus is always visible on every screen, also after a click or a touch, so a user with a remote or controller always sees the focused item. | planned | manual (screenshot, headless) |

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
| `accept` | `win.accept` | `Return`, `KP_Enter`, `XF86Ok` |
| `back` | `win.back` | `Escape`, `BackSpace`, `XF86Exit` |
| `menu` | `win.menu` | `F10`, `XF86MenuKB` |
| `options` | `win.options` | `o`, `XF86ContextMenu` |
| `play-pause` | `win.play-pause` | `space`, `XF86AudioPlay`, `XF86AudioPause` |
| `seek-back` | `win.seek-back` | `<Ctrl>Left`, `XF86AudioRewind` |
| `seek-forward` | `win.seek-forward` | `<Ctrl>Right`, `XF86AudioForward` |
| `next` | `win.next` | `<Shift>n`, `XF86AudioNext` |
| `previous` | `win.previous` | `<Shift>p`, `XF86AudioPrev` |
| `quit` | `app.quit` | `<Ctrl>q` |
<!-- spec:keybindings:end -->

## Implementation notes

- To add a binding, edit the table above, `keys::BINDINGS`, `data/keybindings.example.ini` and the man page's KEY BINDINGS section (`INT-32`). The spec tests fail until they agree.
- Bindings without Ctrl, Alt or Super (letters, Space, Delete) set with `set_accels_for_action` also fire while typing in a text field. Before adding one, attach those to the window with a capture-phase `ShortcutController` that passes keys through while an `Editable` has focus.
- **CEC key names are unconfirmed.** The kernel's CEC keymap (`drivers/media/rc/keymaps/rc-cec.c`) turns Select into `KEY_OK`, Exit into `KEY_EXIT`, Contents Menu into `KEY_MENU`, Pause-Play into `KEY_PLAYPAUSE` and Play, Pause and Stop into `KEY_PLAYCD`, `KEY_PAUSECD` and `KEY_STOPCD`. The remote's own Back button usually sends Exit; CEC's `KEY_BACK` is "Backward", not Back. The GDK names in the table (`XF86Ok`, `XF86Exit` and so on) come from the usual xkb evdev mapping and must be checked with `wev` on the Steam Machine before `KEY-9` is `done`. Some TVs also keep or rewrite remote keys (Anynet+, Bravia Sync), so a key that never arrives is a TV setting, not a bug.
- **Playback keys on text screens.** Unmodified letters and `space` fire while typing in a text field (see the note above). `play-pause` and `o` are safe only because the sign-in screen is the one screen with text fields: the capture-phase `ShortcutController` must let an `Editable` keep them.
- **Steam Input layout (`KEY-10`).** Steam's own controller config format (a `.vdf` template) is read from the user's Steam folder, so the app can ship it but cannot apply it. The README says how to pick it for the non-Steam shortcut. The layout is not yet checked on a Deck.
