//! Colours and sizes (`GL-4`), the values of `src/theme.rs` and `spec/design.md`.
//! Sizes are design px (720p); the app multiplies by the UI scale.

use crate::gfx::Color;

pub const fn hex(v: u32, a: f32) -> Color {
    [
        ((v >> 16) & 0xff) as f32 / 255.0,
        ((v >> 8) & 0xff) as f32 / 255.0,
        (v & 0xff) as f32 / 255.0,
        a,
    ]
}

pub const BASE: Color = hex(0x1e1e2e, 1.0);
pub const MANTLE: Color = hex(0x181825, 1.0);
pub const SURFACE0: Color = hex(0x313244, 1.0);
pub const SURFACE1: Color = hex(0x45475a, 1.0);
pub const TEXT: Color = hex(0xcdd6f4, 1.0);
pub const SUBTEXT0: Color = hex(0xa6adc8, 1.0);
pub const MAUVE: Color = hex(0xcba6f7, 1.0);

pub const fn alpha(c: Color, a: f32) -> Color {
    [c[0], c[1], c[2], a]
}

pub const BODY: f32 = 20.0;
pub const HEADING: f32 = 32.0;
pub const ROW_TITLE: f32 = 26.0;
pub const HERO_TITLE: f32 = 40.0;
pub const LINE: f32 = 25.0;

pub const ROOM: f32 = 16.0;
pub const RADIUS: f32 = 12.0;
pub const OUTLINE: f32 = 4.0;
pub const OUTLINE_GAP: f32 = 2.0;
pub const GLOW: f32 = 16.0;
pub const FOCUS_SCALE: f32 = 1.04;

pub const POSTER: (f32, f32) = (200.0, 300.0);
pub const THUMB: (f32, f32) = (288.0, 162.0);
pub const GRID_POSTER: (f32, f32) = (156.0, 234.0);
pub const GRID_MARGIN: (f32, f32) = (6.0, 10.0);
pub const BAR_BUTTON_H: f32 = 48.0;

pub fn scale_for(height: i32) -> f32 {
    ((height as f32 / 720.0 * 4.0).floor() / 4.0).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_palette_and_sizes_are_those_of_the_gtk_theme() {
        let css = include_str!("../../theme.rs");
        for (name, c) in [
            ("base", BASE),
            ("mantle", MANTLE),
            ("surface0", SURFACE0),
            ("surface1", SURFACE1),
            ("text", TEXT),
            ("subtext0", SUBTEXT0),
            ("mauve", MAUVE),
        ] {
            let h = format!(
                "@define-color {name} #{:02x}{:02x}{:02x};",
                (c[0] * 255.0).round() as u8,
                (c[1] * 255.0).round() as u8,
                (c[2] * 255.0).round() as u8
            );
            assert!(css.contains(&h), "{h}");
        }
        for (key, v) in [
            ("gpw", GRID_POSTER.0),
            ("gph", GRID_POSTER.1),
            ("pw", POSTER.0),
            ("ph", POSTER.1),
            ("tw", THUMB.0),
            ("th", THUMB.1),
            ("pr", RADIUS),
            ("ow", OUTLINE),
            ("oo", OUTLINE_GAP),
            ("glow", GLOW),
            ("room", ROOM),
            ("lbh", BAR_BUTTON_H),
        ] {
            assert!(css.contains(&format!("{key} = p({v:.1})")), "{key} = {v}");
        }
    }

    #[test]
    fn the_scale_follows_the_height_like_the_gtk_app() {
        for (h, s) in [
            (600, 1.0),
            (720, 1.0),
            (900, 1.25),
            (1080, 1.5),
            (2160, 3.0),
        ] {
            assert_eq!(scale_for(h), s, "{h}");
        }
    }
}
