//! GTK may only be initialised on one thread, so every test that needs GTK runs from
//! this one. The ones that open a window run only under `scripts/manual/unit.sh`
//! (a headless sway), so a plain `cargo test` never opens a window on the user's desktop.

#[test]
fn gtk() {
    let windows = std::env::var_os("JELLYBEAN_UI_TESTS").is_some();
    if windows {
        gtk::init().expect("JELLYBEAN_UI_TESTS is set but there is no display");
    } else if gtk::init().is_err() {
        eprintln!("skipping: no display");
        return;
    }
    crate::keys::tests::accelerators();
    crate::keys::tests::typing_keys();
    assert!(crate::screens::steam_keyboard_hint(true, true));
    assert!(!crate::screens::steam_keyboard_hint(true, false));
    assert!(!crate::screens::steam_keyboard_hint(false, true));
    if windows {
        crate::window::tests::focus_moves_with_the_navigation_actions();
        crate::screens::tests::up_reaches_the_update_row();
        crate::screens::tests::start_opens_the_server_in_use();
        crate::screens::tests::the_quit_card_asks_and_stays();
    } else {
        eprintln!("skipping the window tests: run scripts/manual/unit.sh");
    }
}
