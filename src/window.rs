use crate::config::Fullscreen;
use crate::player::{self, Action};
use crate::screens::{self, Nav};
use crate::{config, help, keys, settings, theme};
use gtk::{gio, glib, prelude::*};
use std::cell::RefCell;
use std::rc::Rc;

/// Opens a main window (`WIN-1`): the server in use (`ACCT-19`), once the saved servers
/// are read.
pub fn open(app: &gtk::Application) {
    let cfg = config::get();
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Jellybean")
        .default_width(cfg.width)
        .default_height(cfg.height)
        .build();

    let new_window = gio::ActionEntry::builder("new-window")
        .activate(glib::clone!(
            #[weak]
            app,
            move |_: &gtk::ApplicationWindow, _, _| open(&app)
        ))
        .build();
    window.add_action_entries([new_window]);

    let nav: Rc<RefCell<Option<Rc<Nav>>>> = Rc::default();
    let on_back: Rc<dyn Fn()> = Rc::new({
        let nav = nav.clone();
        move || {
            let current = nav.borrow().clone();
            if let Some(nav) = current {
                nav.back();
            }
        }
    });
    let on_options: Rc<dyn Fn()> = Rc::new({
        let nav = nav.clone();
        move || {
            let current = nav.borrow().clone();
            if let Some(nav) = current {
                nav.options();
            }
        }
    });
    theme::apply(&window);
    if should_fullscreen(cfg.fullscreen, &|k| std::env::var(k).ok()) {
        window.fullscreen();
    }
    let on_menu: Rc<dyn Fn()> = Rc::new({
        let nav = nav.clone();
        move || {
            let current = nav.borrow().clone();
            if let Some(nav) = current {
                settings::open(&nav);
            }
        }
    });
    let on_help: Rc<dyn Fn()> = Rc::new({
        let nav = nav.clone();
        move || {
            let current = nav.borrow().clone();
            if let Some(nav) = current {
                help::open(&nav);
            }
        }
    });
    add_input_actions(&window, on_back, on_options, on_menu, on_help);
    window.add_controller(keys::controller());
    window.present();
    crate::perf::attach(&window);

    glib::spawn_future_local(glib::clone!(
        #[weak]
        window,
        async move {
            let shared = screens::shared().await;
            let n = Nav::new(&window, shared);
            n.start();
            *nav.borrow_mut() = Some(n);
        }
    ));
}

/// `WIN-7`: fullscreen when asked to, or, by default, when Steam Game Mode started the app.
pub fn should_fullscreen(setting: Fullscreen, env: &dyn Fn(&str) -> Option<String>) -> bool {
    match setting {
        Fullscreen::Always => true,
        Fullscreen::Never => false,
        Fullscreen::Auto => {
            ["GAMESCOPE_WAYLAND_DISPLAY", "SteamGameId", "SteamAppId"]
                .iter()
                .any(|k| env(k).is_some_and(|v| !v.is_empty()))
                || env("XDG_CURRENT_DESKTOP")
                    .is_some_and(|v| v.split(':').any(|d| d == "gamescope"))
        }
    }
}

/// The navigation, options, menu and playback actions (`KEY-6` to `KEY-8`), and
/// keyboard focus that stays visible (`KEY-11`). `back` and `options` go to the
/// screens; the playback actions and `menu` do nothing until there is a player and an
/// app menu.
pub fn add_input_actions(
    window: &gtk::ApplicationWindow,
    on_back: Rc<dyn Fn()>,
    on_options: Rc<dyn Fn()>,
    on_menu: Rc<dyn Fn()>,
    on_help: Rc<dyn Fn()>,
) {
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
                    let dir = match direction {
                        gtk::DirectionType::Up | gtk::DirectionType::Left => -1,
                        _ => 1,
                    };
                    let horizontal = matches!(
                        direction,
                        gtk::DirectionType::Left | gtk::DirectionType::Right
                    );
                    let focus = gtk::prelude::GtkWindowExt::focus(w);
                    if horizontal && focus.as_ref().is_some_and(|f| settings::adjust(f, dir))
                        || !horizontal && help::scroll(dir)
                    {
                        return;
                    }
                    if !crate::browse::library_bar_focus(direction)
                        && !crate::browse::library_grid_step(direction)
                    {
                        w.child_focus(direction);
                    }
                })
                .build(),
        );
    }
    actions.push(
        gio::ActionEntry::builder("accept")
            .activate(|w: &gtk::ApplicationWindow, _, _| {
                if player::dispatch(Action::Accept) {
                    return;
                }
                if let Some(focus) = gtk::prelude::GtkWindowExt::focus(w) {
                    // A text field's focus is its inner GtkText: Return must reach the entry.
                    let entry = focus
                        .ancestor(gtk::Entry::static_type())
                        .or_else(|| focus.ancestor(gtk::PasswordEntry::static_type()));
                    match entry {
                        Some(entry) => entry.emit_by_name::<()>("activate", &[]),
                        None => {
                            focus.activate();
                        }
                    }
                }
            })
            .build(),
    );
    actions.push(
        gio::ActionEntry::builder("back")
            .activate(move |_: &gtk::ApplicationWindow, _, _| {
                if !player::dispatch(Action::Back) {
                    on_back();
                }
            })
            .build(),
    );
    actions.push(
        gio::ActionEntry::builder("options")
            .activate(move |_: &gtk::ApplicationWindow, _, _| {
                if !player::dispatch(Action::Options) {
                    on_options();
                }
            })
            .build(),
    );
    actions.push(
        gio::ActionEntry::builder("menu")
            .activate(move |_: &gtk::ApplicationWindow, _, _| {
                if !player::is_open() {
                    on_menu();
                }
            })
            .build(),
    );
    actions.push(
        gio::ActionEntry::builder("show-help")
            .activate(move |_: &gtk::ApplicationWindow, _, _| {
                if !player::is_open() {
                    on_help();
                }
            })
            .build(),
    );
    for (name, action) in [
        ("play-pause", Action::PlayPause),
        ("seek-back", Action::SeekBack),
        ("seek-forward", Action::SeekForward),
        ("next", Action::Next),
        ("previous", Action::Previous),
    ] {
        actions.push(
            gio::ActionEntry::builder(name)
                .activate(move |_: &gtk::ApplicationWindow, _, _| {
                    if !player::dispatch(action) {
                        crate::browse::shoulder(if name == "next" { 1 } else { -1 });
                    }
                })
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// `WIN-7`: the decision over fake environments.
    #[test]
    fn fullscreen_follows_game_mode_unless_told_otherwise() {
        let env = |pairs: &'static [(&str, &str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| (*v).to_owned())
            }
        };
        let none = env(&[]);
        assert!(
            !should_fullscreen(Fullscreen::Auto, &none),
            "a desktop session"
        );
        for var in ["GAMESCOPE_WAYLAND_DISPLAY", "SteamGameId", "SteamAppId"] {
            let pairs: &'static [(&str, &str)] = match var {
                "GAMESCOPE_WAYLAND_DISPLAY" => &[("GAMESCOPE_WAYLAND_DISPLAY", "gamescope-0")],
                "SteamGameId" => &[("SteamGameId", "123")],
                _ => &[("SteamAppId", "123")],
            };
            assert!(
                should_fullscreen(Fullscreen::Auto, &env(pairs)),
                "{var} alone"
            );
            assert!(
                !should_fullscreen(Fullscreen::Never, &env(pairs)),
                "false wins"
            );
        }
        assert!(should_fullscreen(
            Fullscreen::Auto,
            &env(&[("XDG_CURRENT_DESKTOP", "KDE:gamescope")])
        ));
        assert!(!should_fullscreen(
            Fullscreen::Auto,
            &env(&[("XDG_CURRENT_DESKTOP", "KDE")])
        ));
        assert!(
            !should_fullscreen(Fullscreen::Auto, &env(&[("SteamGameId", "")])),
            "an empty value does not count"
        );
        assert!(should_fullscreen(Fullscreen::Always, &none), "true wins");
    }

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
        let backed = Rc::new(std::cell::Cell::new(0));
        let counter = backed.clone();
        add_input_actions(
            &window,
            Rc::new(move || counter.set(counter.get() + 1)),
            Rc::new(|| {}),
            Rc::new(|| {}),
            Rc::new(|| {}),
        );
        window.present();
        let ctx = glib::MainContext::default();
        while !window.is_mapped() || buttons.iter().any(|b| b.width() == 0) {
            ctx.iteration(true);
        }
        buttons[0].grab_focus();
        let focused = |i: usize| {
            gtk::prelude::GtkWindowExt::focus(&window).as_ref() == Some(buttons[i].upcast_ref())
        };
        let run = |name: &str| gtk::prelude::ActionGroupExt::activate_action(&window, name, None);
        run("focus-right");
        assert!(focused(1), "right");
        run("focus-down");
        assert!(focused(3), "down");
        run("focus-left");
        assert!(focused(2), "left");
        run("focus-up");
        assert!(focused(0), "up");
        run("back");
        assert_eq!(backed.get(), 1, "back reaches the screens");
        for name in [
            "accept",
            "menu",
            "show-help",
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
