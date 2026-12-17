//! GLib registers a GObject type the first time any thread uses it, and two threads
//! doing that for GIO and libsoup types at once can deadlock inside GLib (seen as a
//! hung `cargo test`, and a hung `nix build`). Every test that touches GIO or soup calls
//! `warm_up()` first, so the registration happens once, on one thread.

use gtk::{gio, glib, prelude::*};
use std::sync::Once;

pub fn warm_up() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = soup::Session::new();
        let _ = gio::Socket::new(
            gio::SocketFamily::Ipv4,
            gio::SocketType::Datagram,
            gio::SocketProtocol::Udp,
        );
        let _ = gio::InetSocketAddress::static_type();
        let _ = gio::InetAddress::from_string("127.0.0.1");
        let _ = gio::File::for_path("/");
        let _ = glib::MainContext::new();
    });
}
