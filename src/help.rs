//! The help screen (`KEY-5`, `WIN-5`): every binding with its keys now, in groups.

use crate::keys;
use crate::screens::{self, Nav};
use gtk::{glib, prelude::*};
use std::cell::RefCell;
use std::rc::Rc;

/// The groups and the bindings in each, in the order shown. Every name in `keys::BINDINGS`
/// is in exactly one (`help::tests`).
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

type Group = (&'static str, Vec<(String, String)>);

/// The rows of each group: the binding's description and its keys, or `unbound`.
pub fn rows(
    live: &[(&'static str, &'static str, Vec<String>)],
    label: &dyn Fn(&str) -> String,
) -> Vec<Group> {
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

thread_local! {
    static SCROLLER: RefCell<Option<glib::WeakRef<gtk::ScrolledWindow>>> = const { RefCell::new(None) };
}

/// `up` and `down` on the help screen scroll it (`WIN-5`). False when it is not open.
pub fn scroll(dir: i32) -> bool {
    let Some(sw) = SCROLLER
        .with(|s| s.borrow().as_ref().and_then(|w| w.upgrade()))
        .filter(|sw| sw.is_mapped())
    else {
        return false;
    };
    let adj = sw.vadjustment();
    let step = (adj.page_size() / 3.0).max(40.0);
    adj.set_value(
        (adj.value() + step * f64::from(dir)).clamp(0.0, (adj.upper() - adj.page_size()).max(0.0)),
    );
    true
}

pub fn is_open(nav: &Rc<Nav>) -> bool {
    nav.top_name().is_some_and(|n| n == "help")
}

/// The help screen on top of the others. Not twice, and not over the player (`KEY-5`).
pub fn open(nav: &Rc<Nav>) {
    if nav.quit_open() || is_open(nav) || crate::player::is_open() {
        return;
    }
    let list = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .halign(gtk::Align::Center)
        .css_classes(["focus-room", "settings-list"])
        .build();
    for (group, rows) in rows(&keys::live(), &keys::accel_label) {
        let section = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["help-group"])
            .build();
        section.append(
            &gtk::Label::builder()
                .label(group)
                .halign(gtk::Align::Start)
                .css_classes(["settings-heading"])
                .build(),
        );
        for (description, keys) in rows {
            let row = gtk::Box::builder()
                .spacing(24)
                .css_classes(["help-row"])
                .build();
            row.append(
                &gtk::Label::builder()
                    .label(description)
                    .halign(gtk::Align::Start)
                    .hexpand(true)
                    .css_classes(["heading"])
                    .build(),
            );
            row.append(
                &gtk::Label::builder()
                    .label(keys)
                    .halign(gtk::Align::End)
                    .css_classes(["help-keys"])
                    .build(),
            );
            section.append(&row);
        }
        list.append(&section);
    }
    let scroller = gtk::ScrolledWindow::builder()
        .child(&list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    SCROLLER.with(|s| *s.borrow_mut() = Some(scroller.downgrade()));
    let page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .css_classes(["page-body"])
        .name("help")
        .build();
    page.append(
        &gtk::Label::builder()
            .label("Keyboard shortcuts")
            .halign(gtk::Align::Start)
            .css_classes(["title-2"])
            .build(),
    );
    page.append(&scroller);
    nav.push(
        &page,
        vec![("Scroll", "down"), ("Back", "back")],
        Vec::new(),
        None,
    );
    glib::idle_add_local_once(glib::clone!(
        #[weak]
        scroller,
        move || screens::focus_visibly(scroller.upcast_ref())
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_binding_is_in_exactly_one_group() {
        for (name, _, _, _) in keys::BINDINGS {
            let n = GROUPS.iter().filter(|(_, g)| g.contains(name)).count();
            assert_eq!(n, 1, "{name} is in {n} groups");
        }
        let listed: usize = GROUPS.iter().map(|(_, g)| g.len()).sum();
        assert_eq!(
            listed,
            keys::BINDINGS.len(),
            "a group names a binding that does not exist"
        );
    }

    #[test]
    fn the_rows_show_the_live_keys_and_unbound() {
        let live: Vec<_> = keys::BINDINGS
            .iter()
            .map(|(n, _, d, k)| {
                let keys = match *n {
                    "quit" => vec![],
                    "back" => vec!["x".to_owned(), "y".to_owned()],
                    _ => k.iter().map(|s| (*s).to_owned()).collect(),
                };
                (*n, *d, keys)
            })
            .collect();
        let rows = rows(&live, &|a: &str| a.to_uppercase());
        let all: Vec<_> = rows.iter().flat_map(|(_, r)| r.iter()).collect();
        assert_eq!(all.len(), keys::BINDINGS.len());
        assert!(
            all.contains(&&("Back".to_owned(), "X   Y".to_owned())),
            "a remap shows"
        );
        assert!(all.contains(&&("Quit".to_owned(), "unbound".to_owned())));
        assert_eq!(
            rows.iter().map(|(g, _)| *g).collect::<Vec<_>>(),
            ["Navigate", "Playback", "App"]
        );
    }
}
