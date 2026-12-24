//! Widgets shared by the screens that are not the home rows or the library grid.

pub mod textfield;

use crate::gfx::{Gfx, Rect};
use crate::text::Text;
use crate::theme::*;

/// A button: a rounded rectangle and a centred label. The ring is not drawn here; the screen
/// draws it last (`GL-10`).
pub fn button(g: &mut Gfx, t: &mut Text, s: f32, r: Rect, label: &str, primary: bool, on: bool) {
    let fill = match (primary, on) {
        (true, true) => MAUVE,
        (true, false) => alpha(MAUVE, 0.85),
        (false, true) => SURFACE1,
        (false, false) => SURFACE0,
    };
    g.rrect(r, 16.0 * s, fill, None);
    let sh = t.shape(label, BODY * s, 700, Some(r.w - 24.0 * s), 1);
    t.draw(
        g,
        &sh,
        r.cx() - sh.width / 2.0,
        r.cy() - sh.height / 2.0,
        if primary { BASE } else { TEXT },
    );
}

/// The glow behind a focused element, drawn before it.
pub fn focus_glow(g: &mut Gfx, s: f32, r: Rect, radius: f32) {
    g.glow(
        r.inflate(OUTLINE_GAP * s),
        radius * s,
        GLOW * s,
        alpha(MAUVE, 0.45),
    );
}

/// The focus outline of `r` (physical px, corner `radius` in design px). A screen calls this
/// after everything else it draws, so nothing can cover it (`GL-10`, `LOOK-25`).
pub fn focus_ring(g: &mut Gfx, s: f32, r: Rect, radius: f32) {
    g.rrect(
        r.inflate((OUTLINE_GAP + OUTLINE) * s),
        (radius + OUTLINE_GAP + OUTLINE) * s,
        [0.0; 4],
        Some((OUTLINE * s, MAUVE)),
    );
}
