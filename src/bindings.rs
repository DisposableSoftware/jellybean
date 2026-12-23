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

/// The groups of the help screen and the bindings in each, in the order shown. Every name
/// in `BINDINGS` is in exactly one (`WIN-5`).
pub const GROUPS: &[(&str, &[&str])] = &[
    (
        "Navigate",
        &["up", "down", "left", "right", "accept", "back", "options"],
    ),
    (
        "Playback",
        &[
            "play-pause",
            "seek-back",
            "seek-forward",
            "next",
            "previous",
        ],
    ),
    (
        "App",
        &["menu", "show-help", "new-window", "close-window", "quit"],
    ),
];

pub type Live = (&'static str, &'static str, Vec<String>);
type Group = (&'static str, Vec<(String, String)>);

/// Every binding as (name, description, keys now): the overrides of `keybindings.ini` where
/// there are any, else the defaults.
pub fn live_with(overrides: &std::collections::HashMap<String, Vec<String>>) -> Vec<Live> {
    BINDINGS
        .iter()
        .map(|(name, _, description, defaults)| {
            let accels = match overrides.get(*name) {
                Some(custom) => custom.clone(),
                None => defaults.iter().map(|a| (*a).to_owned()).collect(),
            };
            (*name, *description, accels)
        })
        .collect()
}

/// The rows of each group: the binding's description and its keys, or `unbound` (`WIN-5`).
pub fn rows(live: &[Live], label: &dyn Fn(&str) -> String) -> Vec<Group> {
    GROUPS
        .iter()
        .map(|(group, names)| {
            let rows = names
                .iter()
                .filter_map(|n| live.iter().find(|(name, _, _)| name == n))
                .map(|(_, description, accels)| {
                    let keys = if accels.is_empty() {
                        "unbound".to_owned()
                    } else {
                        accels
                            .iter()
                            .map(|a| label(a))
                            .collect::<Vec<_>>()
                            .join("   ")
                    };
                    ((*description).to_owned(), keys)
                })
                .collect();
            (*group, rows)
        })
        .collect()
}

/// A key as a short label without GTK: "Enter", "Ctrl+N", "Remote Select" (`KEY-4`).
pub fn key_label(accel: &str) -> String {
    if let Some(hex) = accel.strip_prefix("0x") {
        return match hex {
            "10081160" => "Remote Select".into(),
            "100810ae" => "Remote Exit".into(),
            "100811b6" => "Remote Options".into(),
            other => format!("Key 0x{other}"),
        };
    }
    let mut rest = accel;
    let mut out = String::new();
    while let Some(r) = rest.strip_prefix('<') {
        let Some((m, tail)) = r.split_once('>') else {
            return accel.to_owned();
        };
        out.push_str(match m.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => "Ctrl+",
            "shift" => "Shift+",
            "alt" => "Alt+",
            _ => return accel.to_owned(),
        });
        rest = tail;
    }
    out.push_str(match rest {
        "Return" | "KP_Enter" => "Enter",
        "BackSpace" => "Backspace",
        "Escape" => "Esc",
        "space" => "Space",
        "question" => "?",
        "MenuKB" => "Menu",
        "AudioPlay" => "Play",
        "AudioPause" => "Pause",
        "AudioRewind" => "Rewind",
        "AudioForward" => "Fast forward",
        "AudioNext" => "Next track",
        "AudioPrev" => "Previous track",
        k if k.chars().count() == 1 => return out + &k.to_uppercase(),
        k => k,
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_binding_is_in_exactly_one_group() {
        for (name, _, _, _) in BINDINGS {
            let n = GROUPS.iter().filter(|(_, g)| g.contains(name)).count();
            assert_eq!(n, 1, "{name} is in {n} groups");
        }
        let listed: usize = GROUPS.iter().map(|(_, g)| g.len()).sum();
        assert_eq!(listed, BINDINGS.len());
    }

    #[test]
    fn overrides_show_and_empty_is_unbound() {
        let o = std::collections::HashMap::from([
            ("quit".to_owned(), vec![]),
            ("back".to_owned(), vec!["x".to_owned()]),
        ]);
        let rows = rows(&live_with(&o), &|a: &str| a.to_uppercase());
        let all: Vec<_> = rows.iter().flat_map(|(_, r)| r.iter()).collect();
        assert!(all.contains(&&("Back".to_owned(), "X".to_owned())));
        assert!(all.contains(&&("Quit".to_owned(), "unbound".to_owned())));
    }
}

#[cfg(test)]
mod label_tests {
    use super::key_label;

    #[test]
    fn keys_read_as_a_person_would() {
        assert_eq!(key_label("Return"), "Enter");
        assert_eq!(key_label("<Ctrl>Left"), "Ctrl+Left");
        assert_eq!(key_label("<Shift>n"), "Shift+N");
        assert_eq!(key_label("question"), "?");
        assert_eq!(key_label("0x10081160"), "Remote Select");
        assert_eq!(key_label("F10"), "F10");
    }
}
