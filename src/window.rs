use crate::{config, keys};
use gtk::{gio, glib, prelude::*};

/// Opens a main window (`WIN-1`).
pub fn open(app: &gtk::Application) {
    let cfg = config::get();
    let label = gtk::Label::builder()
        .label("Jellybean")
        .css_classes(["title-1"])
        .hexpand(true)
        .vexpand(true)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&label);
    content.append(&hint_bar(&[
        ("Select", "accept"),
        ("Back", "back"),
        ("Menu", "menu"),
    ]));
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Jellybean")
        .default_width(cfg.width)
        .default_height(cfg.height)
        .child(&content)
        .build();

    let new_window = gio::ActionEntry::builder("new-window")
        .activate(glib::clone!(
            #[weak]
            app,
            move |_: &gtk::ApplicationWindow, _, _| open(&app)
        ))
        .build();
    window.add_action_entries([new_window]);
    add_input_actions(&window);
    window.add_controller(keys::controller());
    window.present();
}

/// The hint bar (`WIN-6`): each action's label and its first live key.
fn hint_bar(hints: &[(&str, &str)]) -> gtk::Box {
    let bar = gtk::Box::builder()
        .spacing(24)
        .halign(gtk::Align::Center)
        .margin_top(12)
        .margin_bottom(12)
        .css_classes(["hint-bar"])
        .build();
    for (text, binding) in hints {
        let text = match keys::label(binding) {
            Some(key) => format!("{key}  {text}"),
            None => (*text).to_owned(),
        };
        bar.append(
            &gtk::Label::builder()
                .label(text)
                .css_classes(["dim-label"])
                .build(),
        );
    }
    bar
}

/// The navigation, options, menu and playback actions (`KEY-6` to `KEY-8`), and
/// keyboard focus that stays visible (`KEY-11`).
pub fn add_input_actions(window: &gtk::ApplicationWindow) {
    let mut actions = Vec::new();
    for (name, direction) in [
        ("focus-up", gtk::DirectionType::Up),
        ("focus-down", gtk::DirectionType::Down),
        ("focus-left", gtk::DirectionType::Left),
        ("focus-right", gtk::DirectionType::Right),
    ] {
        actions.push(
            gio::ActionEntry::builder(name)
                .activate(move |w: &gtk::ApplicationWindow, _, _| {
                    w.child_focus(direction);
                })
                .build(),
        );
    }
    actions.push(
        gio::ActionEntry::builder("accept")
            .activate(|w: &gtk::ApplicationWindow, _, _| {
                if let Some(focus) = GtkWindowExt::focus(w) {
                    focus.activate();
                }
            })
            .build(),
    );
    actions.push(
        gio::ActionEntry::builder("back")
            .activate(|w: &gtk::ApplicationWindow, _, _| confirm_quit(w))
            .build(),
    );
    // No screen has options, an app menu or a player yet: these do nothing until one does.
    for name in [
        "menu",
        "options",
        "play-pause",
        "seek-back",
        "seek-forward",
        "next",
        "previous",
    ] {
        actions.push(
            gio::ActionEntry::builder(name)
                .activate(|_, _, _| {})
                .build(),
        );
    }
    window.add_action_entries(actions);

    window.set_focus_visible(true);
    window.connect_focus_visible_notify(|w| {
        if !w.gets_focus_visible() {
            w.set_focus_visible(true);
        }
    });
}

/// `back` on the first screen: `Quit Jellybean?`, focus on `Stay`.
fn confirm_quit(window: &gtk::ApplicationWindow) {
    let dialog = gtk::AlertDialog::builder()
        .message("Quit Jellybean?")
        .buttons(["Stay", "Quit"])
        .default_button(0)
        .cancel_button(0)
        .modal(true)
        .build();
    dialog.choose(
        Some(window),
        gio::Cancellable::NONE,
        glib::clone!(
            #[weak]
            window,
            move |answer| {
                if answer == Ok(1)
                    && let Some(app) = window.application()
                {
                    app.quit();
                }
            }
        ),
    );
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Opens a window: run by `ui_tests::gtk` only under scripts/manual/unit.sh.
    pub(crate) fn focus_moves_with_the_navigation_actions() {
        let window = gtk::ApplicationWindow::new(&gtk::Application::new(
            None::<&str>,
            gio::ApplicationFlags::NON_UNIQUE,
        ));
        let grid = gtk::Grid::new();
        let buttons: Vec<_> = (0..4)
            .map(|i| gtk::Button::with_label(&i.to_string()))
            .collect();
        for (i, b) in buttons.iter().enumerate() {
            grid.attach(b, (i % 2) as i32, (i / 2) as i32, 1, 1);
        }
        window.set_child(Some(&grid));
        add_input_actions(&window);
        window.present();
        let ctx = glib::MainContext::default();
        while !window.is_mapped() || buttons.iter().any(|b| b.width() == 0) {
            ctx.iteration(true);
        }
        buttons[0].grab_focus();
        let focused =
            |i: usize| GtkWindowExt::focus(&window).as_ref() == Some(buttons[i].upcast_ref());
        let run = |name: &str| ActionGroupExt::activate_action(&window, name, None);
        run("focus-right");
        assert!(focused(1), "right");
        run("focus-down");
        assert!(focused(3), "down");
        run("focus-left");
        assert!(focused(2), "left");
        run("focus-up");
        assert!(focused(0), "up");
        for name in [
            "accept",
            "menu",
            "options",
            "play-pause",
            "seek-back",
            "seek-forward",
            "next",
            "previous",
        ] {
            assert!(window.has_action(name), "{name} is registered");
        }
        window.set_focus_visible(false);
        assert!(window.gets_focus_visible(), "focus stays visible");
    }
}
