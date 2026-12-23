//! The key table: config name, GAction, description and default accelerators (`KEY-1`).

pub type Binding = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
);

/// Config name, GAction, description, default accelerators. The config name is the key
/// in the `[keybindings]` group of keybindings.ini.
pub const BINDINGS: &[Binding] = &[
    ("new-window", "win.new-window", "New window", &["<Ctrl>n"]),
    ("close-window", "window.close", "Close window", &["<Ctrl>w"]),
    ("up", "win.focus-up", "Move up", &["Up"]),
    ("down", "win.focus-down", "Move down", &["Down"]),
    ("left", "win.focus-left", "Move left", &["Left"]),
    ("right", "win.focus-right", "Move right", &["Right"]),
    (
        "accept",
        "win.accept",
        "Select",
        &["Return", "KP_Enter", "0x10081160"],
    ),
    (
        "back",
        "win.back",
        "Back",
        &["Escape", "BackSpace", "0x100810ae"],
    ),
    ("menu", "win.menu", "Menu", &["F10", "MenuKB"]),
    (
        "show-help",
        "win.show-help",
        "Keyboard shortcuts",
        &["question"],
    ),
    ("options", "win.options", "Options", &["o", "0x100811b6"]),
    (
        "play-pause",
        "win.play-pause",
        "Play or pause",
        &["space", "AudioPlay", "AudioPause"],
    ),
    (
        "seek-back",
        "win.seek-back",
        "Seek back",
        &["<Ctrl>Left", "AudioRewind"],
    ),
    (
        "seek-forward",
        "win.seek-forward",
        "Seek forward",
        &["<Ctrl>Right", "AudioForward"],
    ),
    ("next", "win.next", "Next item", &["<Shift>n", "AudioNext"]),
    (
        "previous",
        "win.previous",
        "Previous item",
        &["<Shift>p", "AudioPrev"],
    ),
    ("quit", "app.quit", "Quit", &["<Ctrl>q"]),
];
