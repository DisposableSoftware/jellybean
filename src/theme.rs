//! The TV look (`LOOK-9` to `LOOK-11`): one dark Catppuccin mocha style, sized from the
//! window height so a 4K window shows the layout of a 720p one, not a smaller one.

use gtk::{gdk, prelude::*};
use std::cell::Cell;
use std::rc::Rc;

/// The window height over 720, in steps of a quarter, never below 1 (`LOOK-10`).
pub fn scale_for(height: i32) -> f64 {
    ((f64::from(height) / 720.0 * 4.0).floor() / 4.0).max(1.0)
}

fn px(n: f64, s: f64) -> i32 {
    (n * s).round() as i32
}

/// Every rule starts with `window.jellybean` (`LOOK-5`), so no other GTK widget is restyled.
pub fn css(s: f64) -> String {
    let p = |n: f64| px(n, s);
    format!(
        r#"
@define-color base #1e1e2e;
@define-color mantle #181825;
@define-color surface0 #313244;
@define-color surface1 #45475a;
@define-color text #cdd6f4;
@define-color subtext0 #a6adc8;
@define-color mauve #cba6f7;
@define-color red #f38ba8;

window.jellybean {{ background: @base; color: @text; font-size: {body}px; }}
window.jellybean label {{ color: @text; }}
window.jellybean label.dim-label {{ color: @subtext0; }}
window.jellybean label.title-1 {{ font-size: {t1}px; font-weight: 800; }}
window.jellybean label.title-2 {{ font-size: {t2}px; font-weight: 800; }}
window.jellybean label.heading {{ font-size: {body}px; font-weight: 700; }}
window.jellybean label.row-title {{ font-size: {t3}px; font-weight: 800; }}
window.jellybean scrolledwindow, window.jellybean viewport {{ background: transparent; }}
window.jellybean .focus-room {{ padding: {room}px; }}
window.jellybean .hint-bar label {{ font-size: {small}px; color: @subtext0; }}

window.jellybean button {{
  min-height: {bh}px; padding: 0 {bp}px; border-radius: {br}px;
  background: @surface0; background-image: none; color: @text;
  border: none; box-shadow: none; text-shadow: none; outline: 0px solid transparent;
  font-size: {body}px; font-weight: 700;
}}
window.jellybean button:hover {{ background: @surface1; }}
window.jellybean button.card {{ padding: {cp}px; min-height: 0; border-radius: {br}px; }}
window.jellybean button.tv-focus {{ background: @surface1; }}
window.jellybean .tv-focus {{ outline: {ow}px solid @mauve; outline-offset: {oo}px; }}
window.jellybean .poster {{ min-width: {pw}px; min-height: {ph}px; background: @mantle; border-radius: {pr}px; }}
window.jellybean .poster-letter {{ font-size: {t1}px; font-weight: 800; color: @surface1; }}
window.jellybean .poster-check {{ background: @mauve; color: @base; border-radius: {pr}px; padding: 0 {cp}px; margin: {cp}px; font-weight: 800; }}
window.jellybean progressbar.card-progress {{ margin: 0 {cp}px; }}
window.jellybean .card-title {{ font-size: {small}px; font-weight: 700; }}
window.jellybean .card-sub {{ font-size: {small}px; color: @subtext0; }}
window.jellybean entry {{
  min-height: {bh}px; padding: 0 {bp}px; border-radius: {br}px; font-size: {body}px;
  background: @surface0; color: @text; border: 2px solid @surface1; box-shadow: none;
}}
window.jellybean progressbar trough {{ background: @surface0; min-height: {pb}px; border-radius: {pb}px; }}
window.jellybean progressbar progress {{ background: @mauve; min-height: {pb}px; border-radius: {pb}px; }}
window.jellybean .player {{ background: #000000; }}
window.jellybean .player-overlay {{ background: rgba(24, 24, 37, 0.88); padding: {pad}px; }}
window.jellybean .player-overlay label.player-title {{ font-size: {t2}px; font-weight: 800; }}
window.jellybean .player-picker {{ background: rgba(24, 24, 37, 0.94); padding: {pad}px; border-radius: {br}px; }}
window.jellybean .player-picker button {{ min-width: {pw2}px; }}
"#,
        body = p(20.0),
        small = p(16.0),
        t1 = p(44.0),
        t2 = p(32.0),
        t3 = p(26.0),
        bh = p(64.0),
        bp = p(28.0),
        br = p(16.0),
        cp = p(8.0),
        room = p(8.0),
        ow = p(4.0),
        oo = p(2.0),
        pw = p(200.0),
        ph = p(300.0),
        pr = p(12.0),
        pb = p(10.0),
        pad = p(32.0),
        pw2 = p(520.0),
    )
}

/// Dark theme for every window, the app's CSS for the main one, rebuilt when the window's
/// height crosses a step of the scale.
pub fn apply(window: &gtk::ApplicationWindow) {
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_interface_color_scheme(gtk::InterfaceColorScheme::Dark);
    }
    window.add_css_class("jellybean");
    let provider = gtk::CssProvider::new();
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
    let scale = Rc::new(Cell::new(0.0));
    let load = {
        let (provider, scale) = (provider.clone(), scale.clone());
        move |height: i32| {
            let s = scale_for(height);
            if (s - scale.get()).abs() > f64::EPSILON {
                scale.set(s);
                provider.load_from_string(&css(s));
            }
        }
    };
    load(window.default_height());
    window.add_tick_callback(move |w, _| {
        let h = w.height();
        if h > 0 {
            load(h);
        }
        gtk::glib::ControlFlow::Continue
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_follows_the_height_in_quarter_steps() {
        for (h, s) in [
            (0, 1.0),
            (600, 1.0),
            (720, 1.0),
            (800, 1.0),
            (900, 1.25),
            (1080, 1.5),
            (1440, 2.0),
            (2160, 3.0),
        ] {
            assert_eq!(scale_for(h), s, "{h}");
        }
    }

    #[test]
    fn the_sizes_meet_the_floor_at_720p_and_grow() {
        let s1 = css(1.0);
        assert!(s1.contains("font-size: 20px"), "text of at least 20 px");
        assert!(s1.contains("min-height: 64px"), "buttons of at least 64 px");
        assert!(
            css(3.0).contains("font-size: 60px"),
            "a 4K window shows the same layout"
        );
        for line in css(1.0)
            .lines()
            .filter(|l| l.contains('{') && !l.starts_with('@'))
        {
            let selector = line.trim_start();
            assert!(
                selector.starts_with("window.jellybean"),
                "every rule is scoped: {line}"
            );
        }
        assert!(!css(1.0).contains("box-shadow: 0"), "no shadows (LOOK-5)");
        assert!(!css(1.0).contains("transition") && !css(1.0).contains("animation"));
    }
}
