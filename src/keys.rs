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

/// Every binding as (name, description, keys now), the live table with the user's
/// overrides applied (`WIN-5`).
pub fn live() -> Vec<(&'static str, &'static str, Vec<String>)> {
    resolve(&config::get().keybindings)
        .into_iter()
        .map(|((name, _, description, _), accels)| (*name, *description, accels))
        .collect()
}

/// A key as a short label: "Enter", "Ctrl+N". A remote's key with no GDK name (`KEY-4`)
/// gets the name of the remote button.
pub fn accel_label(accel: &str) -> String {
    if let Some(hex) = accel.strip_prefix("0x") {
        return match hex {
            "10081160" => "Remote Select".into(),
            "100810ae" => "Remote Exit".into(),
            "100811b6" => "Remote Options".into(),
            other => format!("Key 0x{other}"),
        };
    }
    match gtk::accelerator_parse(accel) {
        Some((key, mods)) => gtk::accelerator_get_label(key, mods).to_string(),
        None => accel.to_owned(),
    }
}

/// A key a text field types or edits with (`KEY-12`): a printable character with or
/// without Shift, `left`, `right`, BackSpace, Delete, Home or End.
fn is_typing_key(accel: &str) -> bool {
    let Some((key, mods)) = gtk::accelerator_parse(accel) else {
        return false;
    };
    if !(mods - gdk::ModifierType::SHIFT_MASK).is_empty() {
        return false;
    }
    key.to_unicode().is_some_and(|c| !c.is_control())
        || [
            gdk::Key::Left,
            gdk::Key::Right,
            gdk::Key::BackSpace,
            gdk::Key::Delete,
            gdk::Key::Home,
            gdk::Key::End,
        ]
        .contains(&key)
}

fn text_field_has_focus(widget: &gtk::Widget) -> bool {
    widget
        .downcast_ref::<gtk::Window>()
        .and_then(gtk::prelude::GtkWindowExt::focus)
        .is_some_and(|f| f.is::<gtk::Editable>())
}

/// One capture-phase controller for every binding (`KEY-1`), so keys GTK can't name work too.
pub fn controller() -> gtk::ShortcutController {
    let controller = gtk::ShortcutController::new();
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    for ((_, action, _, _), accels) in resolve(&config::get().keybindings) {
        for accel in accels {
            if let Some(t) = trigger(&accel) {
                let typing = is_typing_key(&accel);
                let name: &'static str = action;
                let act = gtk::CallbackAction::new(move |widget, _| {
                    if typing && text_field_has_focus(widget) {
                        return glib::Propagation::Proceed;
                    }
                    let _ = widget.activate_action(name, None);
                    glib::Propagation::Stop
                });
                controller.add_shortcut(gtk::Shortcut::new(Some(t), Some(act)));
            }
        }
    }
    controller
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Run by `ui_tests::gtk`, which initialises GTK.
    pub(crate) fn typing_keys() {
        for typing in [
            "o",
            "space",
            "<Shift>n",
            "Left",
            "Right",
            "BackSpace",
            "Delete",
        ] {
            assert!(is_typing_key(typing), "{typing} types");
        }
        for other in [
            "Return",
            "Escape",
            "Up",
            "Down",
            "F10",
            "<Ctrl>Left",
            "<Ctrl>q",
            "AudioPlay",
            "MenuKB",
            "0x10081160",
            "KP_Enter",
        ] {
            assert!(!is_typing_key(other), "{other} does not type");
        }
    }

    pub(crate) fn accelerators() {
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
