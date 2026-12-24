#[cfg(test)]
mod art_tests;
mod browse;
mod cli;
mod focus_ring;
mod help;
mod keys;
#[cfg(test)]
mod layout_tests;
mod player;
mod screens;
mod screensaver;
pub(crate) use jellybean::self_update;
mod settings;
#[cfg(test)]
mod spec_tests;
#[cfg(test)]
mod test_support;
mod theme;

#[cfg(test)]
mod ui_tests;
mod window;

use gtk::{gio, glib, prelude::*};
use jellybean::{accounts, config, homecache, imagecache, jellyfin, mpv, perf, tracks};
pub(crate) use jellybean::{address, discovery};

pub const APP_ID: &str = "io.github.DisposableSoftware.Jellybean";

fn main() -> glib::ExitCode {
    if let Some(text) = cli::early(std::env::args_os()) {
        print!("{text}");
        return glib::ExitCode::SUCCESS;
    }
    perf::init();
    // Without this, windows other than ApplicationWindows get the binary name as their
    // Wayland app_id, so compositor window rules miss dialogs.
    glib::set_prgname(Some(APP_ID));
    let app = gtk::Application::builder().application_id(APP_ID).build();

    app.connect_startup(|app| {
        let quit = gio::ActionEntry::builder("quit")
            .activate(|app: &gtk::Application, _, _| app.quit())
            .build();
        app.add_action_entries([quit]);
    });
    app.connect_activate(window::open);

    app.run()
}
