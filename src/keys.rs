use crate::config;
use gtk::{gdk, glib, prelude::*};
use std::collections::HashMap;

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

/// A GTK accelerator, or a hexadecimal keyval (`0x10081160`) for a key GDK has no name for (`KEY-4`).
fn trigger(accel: &str) -> Option<gtk::ShortcutTrigger> {
    if let Some(hex) = accel.strip_prefix("0x") {
        let keyval = u32::from_str_radix(hex, 16).ok()?;
        return Some(
            gtk::KeyvalTrigger::new(
                unsafe { glib::translate::from_glib(keyval) },
                gdk::ModifierType::empty(),
            )
            .upcast(),
        );
    }
    gtk::ShortcutTrigger::parse_string(accel)
}

fn resolve(overrides: &HashMap<String, Vec<String>>) -> Vec<(&'static Binding, Vec<String>)> {
    for name in overrides.keys() {
        if !BINDINGS.iter().any(|(n, _, _, _)| n == name) {
            glib::g_warning!("jellybean", "keybindings.ini: unknown keybinding '{name}'");
        }
    }
    BINDINGS
        .iter()
        .map(|binding| {
            let (name, _, _, defaults) = binding;
            let accels = match overrides.get(*name) {
                Some(custom) => custom
                    .iter()
                    .filter(|a| {
                        let ok = trigger(a).is_some();
                        if !ok {
                            glib::g_warning!(
                                "jellybean",
                                "keybindings.ini: bad accelerator '{a}' for {name}"
                            );
                        }
                        ok
                    })
                    .cloned()
                    .collect(),
                None => defaults.iter().map(|a| a.to_string()).collect(),
            };
            (binding, accels)
        })
        .collect()
}

/// The first key bound to `name` as a short label ("Enter"), from the live bindings.
pub fn label(name: &str) -> Option<String> {
    let first = resolve(&config::get().keybindings)
        .into_iter()
        .find(|((n, _, _, _), _)| *n == name)?
        .1
        .into_iter()
        .next()?;
    if first.starts_with("0x") {
        return None;
    }
    let (key, mods) = gtk::accelerator_parse(&first)?;
    Some(gtk::accelerator_get_label(key, mods).to_string())
}

/// One capture-phase controller for every binding (`KEY-1`), so keys GTK can't name work too.
pub fn controller() -> gtk::ShortcutController {
    let controller = gtk::ShortcutController::new();
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    for ((_, action, _, _), accels) in resolve(&config::get().keybindings) {
        for accel in accels {
            if let Some(t) = trigger(&accel) {
                controller.add_shortcut(gtk::Shortcut::new(
                    Some(t),
                    Some(gtk::NamedAction::new(action)),
                ));
            }
        }
    }
    controller
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test: GTK may only be initialised on one thread, and needs a display.
    #[test]
    fn accelerators() {
        if gtk::init().is_err() {
            eprintln!("skipping: no display");
            return;
        }
        for (name, _, _, accels) in BINDINGS {
            for a in *accels {
                assert!(trigger(a).is_some(), "{name}: {a}");
            }
        }
        let overrides = HashMap::from([
            (
                "quit".to_owned(),
                vec!["<Alt>F4".to_owned(), "nonsense<".to_owned()],
            ),
            ("new-window".to_owned(), vec![]),
        ]);
        let resolved = resolve(&overrides);
        let keys = |n: &str| {
            resolved
                .iter()
                .find(|((name, _, _, _), _)| *name == n)
                .map(|(_, k)| k.clone())
                .unwrap()
        };
        assert_eq!(keys("quit"), ["<Alt>F4"]);
        assert!(keys("new-window").is_empty());
        assert_eq!(keys("close-window"), ["<Ctrl>w"]);
    }
}
