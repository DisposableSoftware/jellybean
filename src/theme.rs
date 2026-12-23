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
    let mut out = format!(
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
window.jellybean label.row-title {{ font-size: {t3}px; font-weight: 800; margin-left: {room}px; }}
window.jellybean scrolledwindow, window.jellybean viewport {{ background: transparent; }}
window.jellybean .focus-room {{ padding: {room}px; }}
window.jellybean .player-hints label {{ font-size: {small}px; color: @subtext0; }}

window.jellybean button {{
  min-height: {bh}px; padding: 0 {bp}px; border-radius: {br}px;
  background: @surface0; background-image: none; color: @text;
  border: none; box-shadow: none; text-shadow: none; outline: 0px solid transparent;
  font-size: {body}px; font-weight: 700;
}}
window.jellybean button:hover {{ background: @surface1; }}
window.jellybean button.tv-focus {{ background: @surface1; }}
window.jellybean .tv-focus {{ outline: {ow}px solid @mauve; outline-offset: {oo}px; }}
window.jellybean button.tv-focus {{ box-shadow: 0 0 {glow}px alpha(@mauve, 0.45); }}
window.jellybean button.primary {{ background: @mauve; color: @base; padding: 0 {pp}px; margin-top: {cp}px; }}
window.jellybean button.primary label {{ color: @base; }}
window.jellybean button.primary:hover, window.jellybean button.primary.tv-focus {{ background: @mauve; }}

window.jellybean button.card {{
  padding: 0; min-height: 0; background: transparent; border-radius: {pr}px;
  transition: transform 120ms ease-out;
}}
window.jellybean button.card:hover {{ background: transparent; }}
window.jellybean button.card.tv-focus {{
  background: transparent; outline: 0px solid transparent; box-shadow: none; transform: scale(1.04);
}}
window.jellybean .poster, window.jellybean .thumb {{ background: @mantle; border-radius: {pr}px; }}
window.jellybean .poster-img {{ border-radius: {pr}px; }}
window.jellybean .poster.no-art {{ background: @surface0; }}
window.jellybean .skeleton {{ background: alpha(@surface0, 0.55); border-radius: {pr}px; }}
window.jellybean .poster, window.jellybean .skeleton-poster {{ min-width: {pw}px; min-height: {ph}px; }}
window.jellybean .card-grid .poster, window.jellybean .grid-card .poster, window.jellybean .skeleton-poster {{ min-width: {gpw}px; min-height: {gph}px; }}
window.jellybean .card-grid button.card, window.jellybean button.card.grid-card {{ margin: {gmv}px {gmh}px; }}
window.jellybean .library-head button {{ min-height: {lbh}px; }}
window.jellybean gridview > child {{ padding: 0; }}
window.jellybean gridview.card-grid {{ padding: {gpv}px {room}px; }}
window.jellybean .thumb, window.jellybean .skeleton-thumb {{ min-width: {tw}px; min-height: {th}px; }}
window.jellybean .focus-ring {{
  border-radius: {pr}px; outline: {ow}px solid @mauve; outline-offset: {oo}px; box-shadow: 0 0 {glow}px alpha(@mauve, 0.5);
}}
window.jellybean .skeleton-line {{ background: alpha(@surface0, 0.55); border-radius: {pb}px; min-height: {pb2}px; min-width: {sl}px; }}
window.jellybean .letter-flash {{ font-size: {t1}px; font-weight: 800; background: alpha(@mantle, 0.85); color: @mauve; border-radius: {pr}px; padding: {cp}px {p40}px; }}
window.jellybean .poster-letter {{ font-size: {t1}px; font-weight: 800; color: @subtext0; }}
window.jellybean .poster-check {{ background: @mauve; color: @base; border-radius: {pr}px; padding: 0 {cp}px; margin: {cp}px; font-weight: 800; }}
window.jellybean progressbar.card-progress {{ margin: 0 {cp}px; }}
window.jellybean progressbar.thumb-progress {{ margin: 0 {cp}px {cp}px {cp}px; }}
window.jellybean progressbar.thumb-progress trough {{ background: alpha(@mantle, 0.8); min-height: {pb2}px; }}
window.jellybean progressbar.thumb-progress progress {{ min-height: {pb2}px; }}
window.jellybean .card-title {{ font-size: {small}px; font-weight: 700; margin-top: {cp}px; }}
window.jellybean .card-sub {{ font-size: {small}px; color: @subtext0; }}

window.jellybean .hero-art {{ opacity: 0; transition: opacity 150ms ease-out; }}
window.jellybean .hero-art.shown {{ opacity: 1; }}
window.jellybean .scrim {{
  background-image: linear-gradient(to right, alpha(@base, 0.92) 0%, alpha(@base, 0.55) 45%, alpha(@base, 0.1) 100%),
                    linear-gradient(to bottom, alpha(@base, 0.2) 0%, alpha(@base, 0.75) 40%, @base 62%);
}}
window.jellybean .scrim-title {{
  background-image: linear-gradient(to right, alpha(@base, 0.94) 0%, alpha(@base, 0.6) 50%, alpha(@base, 0.15) 100%),
                    linear-gradient(to bottom, alpha(@base, 0.1) 0%, alpha(@base, 0.5) 55%, @base 100%);
}}
window.jellybean .page-body {{ padding: {edge_v}px {pad}px; }}
window.jellybean .page-body > label.title-2 {{ margin-left: {room}px; }}
window.jellybean .page-x {{ padding: 0 {pad}px; }}
window.jellybean .hero-text {{ min-height: {hh}px; padding: {edge_v2}px {hm}px {br}px {hm}px; }}
window.jellybean .title-info {{ padding: {pad2b}px {hm}px; }}
window.jellybean .title-poster {{ padding-left: {hm}px; }}
window.jellybean label.hero-title {{ font-size: {t4}px; font-weight: 800; }}
window.jellybean label.hero-meta {{ color: @subtext0; font-weight: 700; }}
window.jellybean label.hero-overview {{ color: @text; }}
window.jellybean .chip {{ background: alpha(@surface0, 0.9); border-radius: {pr}px; padding: {cp2}px {chp}px; font-weight: 700; }}
window.jellybean .chip-rating {{ background: transparent; border: 2px solid @surface1; padding: {cp3}px {chp}px; }}
window.jellybean .chip-watched {{ background: @mauve; }}
window.jellybean .chip-watched label, window.jellybean label.chip-watched {{ color: @base; }}

window.jellybean .state-panel {{ background: @mantle; border-radius: {pbig}px; padding: {pbig}px {pbig2}px; }}
window.jellybean label.state-glyph {{
  background: @surface0; color: @mauve; border-radius: 999px; font-size: {t1}px; font-weight: 800;
  min-width: {gl}px; min-height: {gl}px;
}}
window.jellybean label.state-glyph.error {{ color: @red; }}
window.jellybean label.state-title {{ font-size: {t2}px; font-weight: 800; }}
window.jellybean label.state-detail {{ color: @subtext0; }}
window.jellybean .quit-scrim {{ background: alpha(@base, 0.8); }}
window.jellybean .quit-card {{ background: @mantle; border-radius: {pbig}px; padding: {pbig}px {pbig2}px; }}
window.jellybean .quit-card button.quit-button {{ min-width: {qw}px; margin-top: {cp}px; }}

window.jellybean entry {{
  min-height: {bh}px; padding: 0 {bp}px; border-radius: {br}px; font-size: {body}px;
  background: @surface0; color: @text; border: 2px solid @surface1; box-shadow: none;
}}
window.jellybean progressbar trough {{ background: @surface0; min-height: {pb}px; border-radius: {pb}px; }}
window.jellybean progressbar progress {{ background: @mauve; min-height: {pb}px; border-radius: {pb}px; }}
window.jellybean .player {{ background: #000000; }}
window.jellybean .player-overlay {{
  background-image: linear-gradient(to top, alpha(@mantle, 0.96) 0%, alpha(@mantle, 0.85) 60%, alpha(@mantle, 0) 100%);
  padding: {pad2}px {pad}px {pad}px {pad}px; transition: opacity 150ms ease-out;
}}
window.jellybean .player-overlay.player-note {{ background-image: none; background: alpha(@mantle, 0.92); border-radius: {br}px; padding: {cp}px {bp}px; }}
window.jellybean .player-overlay.faded {{ opacity: 0; }}
window.jellybean .player-overlay label.player-title {{ font-size: {t2}px; font-weight: 800; }}
window.jellybean .player-overlay progressbar trough, window.jellybean .player-overlay progressbar progress {{ min-height: {pb3}px; }}
window.jellybean .player-picker {{ background: alpha(@mantle, 0.96); padding: {cp}px; border-radius: {pbig}px; }}
window.jellybean .player-picker viewport > box {{ padding: {room}px; }}
window.jellybean .player-picker button {{ min-width: {pw2}px; }}
"#,
        body = p(20.0),
        small = p(20.0),
        t1 = p(56.0),
        t2 = p(32.0),
        t3 = p(26.0),
        t4 = p(40.0),
        bh = p(64.0),
        bp = p(28.0),
        pp = p(40.0),
        br = p(16.0),
        cp = p(8.0),
        cp2 = p(6.0),
        cp3 = p(4.0),
        chp = p(16.0),
        room = p(16.0),
        glow = p(16.0),
        ow = p(4.0),
        oo = p(2.0),
        pw = p(200.0),
        ph = p(300.0),
        gpw = p(156.0),
        gph = p(234.0),
        gmh = p(6.0),
        gmv = p(10.0),
        lbh = p(48.0),
        gpv = p(6.0),
        tw = p(288.0),
        th = p(162.0),
        pr = p(12.0),
        pb = p(10.0),
        pb2 = p(8.0),
        pb3 = p(6.0),
        hh = p(190.0),
        p40 = p(40.0),
        hm = p(32.0),
        gl = p(112.0),
        sl = p(160.0),
        pbig = p(24.0),
        pbig2 = p(64.0),
        pad = p(16.0),
        edge_v = p(8.0),
        edge_v2 = p(16.0),
        pad2b = p(24.0),
        pad2 = p(96.0),
        pw2 = p(520.0),
        qw = p(240.0),
    );
    out.push_str(&crate::settings::css(s));
    out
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
        assert!(!css(1.0).contains("animation"), "no keyframes (LOOK-19)");
    }

    #[test]
    fn the_quit_card_is_styled_and_scoped() {
        let css = css(1.0);
        for sel in [".quit-scrim", ".quit-card", "button.quit-button"] {
            assert!(
                css.contains(&format!("window.jellybean {sel}"))
                    || css.contains(&format!("window.jellybean .quit-card {sel}")),
                "{sel}"
            );
        }
        assert!(css.contains("min-width: 240px"));
    }

    /// `LOOK-5`: the only shadow is the mauve focus glow.
    #[test]
    fn the_only_shadow_is_the_focus_glow() {
        for line in css(1.0).lines().filter(|l| l.contains("box-shadow")) {
            assert!(
                line.contains("box-shadow: none") || line.contains("alpha(@mauve"),
                "{line}"
            );
        }
    }

    /// `LOOK-19`: every transition is 150 ms or less.
    #[test]
    fn no_transition_is_longer_than_150_ms() {
        let css = css(1.0);
        let mut seen = 0;
        for part in css.split("transition:").skip(1) {
            let ms: u32 = part
                .split("ms")
                .next()
                .and_then(|p| p.rsplit(' ').next())
                .and_then(|n| n.parse().ok())
                .expect("a duration in ms");
            assert!(ms <= 150, "{ms} ms");
            seen += 1;
        }
        assert!(seen >= 3, "card scale, backdrop and player overlay move");
    }

    /// `LOOK-12`: no text under 20 px at 720p. `LOOK-16`: the scrolled rows leave room for the
    /// outline, the glow and the scale.
    #[test]
    fn text_is_at_least_20_px_and_rows_leave_room_for_the_focus() {
        let css = css(1.0);
        for part in css.split("font-size:").skip(1) {
            let n: u32 = part
                .trim_start()
                .split("px")
                .next()
                .and_then(|n| n.parse().ok())
                .expect("px");
            assert!(n >= 20, "{n}");
        }
        assert!(css.contains(".focus-room { padding: 16px; }"));
        assert!(css.contains("transform: scale(1.04)"));
        assert!(
            css.contains(".focus-ring {\n  border-radius: 12px; outline: 4px solid @mauve;"),
            "LOOK-25: the outline is on the ring layer"
        );
        assert!(
            !css.contains("tv-focus .poster"),
            "LOOK-25: a card's own tile carries no outline, a neighbour would paint over it"
        );
        assert!(css.contains(".page-x { padding: 0 16px; }"));
        assert!(css.contains(".page-body { padding: 8px 16px; }"));
        assert!(!css.contains("hint-bar"), "LOOK-24: no bar under the page");
    }

    /// `BRW-3`: a grid poster is 156×234 with 6 px at the sides and 10 px above and below its
    /// card, a row's poster stays 200×300, and a missing poster has its own tile colour.
    #[test]
    fn a_grid_card_is_smaller_than_a_row_card() {
        let css = css(1.0);
        assert!(css.contains("min-width: 156px; min-height: 234px"));
        assert!(css.contains("min-width: 200px; min-height: 300px"));
        assert!(css.contains("margin: 10px 6px"));
        assert!(css.contains(".poster.no-art { background: @surface0; }"));
        assert!(css.contains("gridview > child { padding: 0; }"));
        let css2 = super::css(2.0);
        assert!(css2.contains("min-width: 312px; min-height: 468px"));
    }
}
