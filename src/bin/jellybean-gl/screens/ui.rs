//! What the list screens share: the page frame, a row, the focus ring and the scroll rule.
//! Layout is in design px (720p); drawing multiplies by the UI scale (`GL-4`).

use crate::gfx::{Gfx, Rect};
use crate::text::Text;
use crate::theme::*;

pub const LIST_W: f32 = 760.0;
pub const TOP: f32 = 72.0;
pub const STATUS_H: f32 = 48.0;
pub const ROW_H: f32 = 64.0;
pub const GAP: f32 = 8.0;
pub const PAD: f32 = 28.0;
/// A ring is 6 px outside its row, so the view keeps this much room round the focused row.
pub const ROOM_PX: f32 = 8.0;

pub fn left(w: f32) -> f32 {
    (w - LIST_W) / 2.0
}

pub fn scaled(r: Rect, s: f32) -> Rect {
    Rect::new(r.x * s, r.y * s, r.w * s, r.h * s)
}

pub fn view_h(h: f32) -> f32 {
    h - TOP - STATUS_H
}

pub fn view(s: f32, w: f32, h: f32) -> Rect {
    Rect::new(0.0, TOP * s, w * s, view_h(h) * s)
}

pub fn title(g: &mut Gfx, t: &mut Text, s: f32, w: f32, text: &str) {
    let sh = t.shape(text, HEADING * s, 800, Some(LIST_W * s), 1);
    t.draw(g, &sh, left(w) * s, 16.0 * s, TEXT);
}

pub fn status(g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32, text: &str) {
    if text.is_empty() {
        return;
    }
    let sh = t.shape(text, BODY * s, 400, Some(LIST_W * s), 1);
    let fade = crate::anim::appear(crate::anim::hash(text));
    t.draw(
        g,
        &sh,
        left(w) * s,
        (h - STATUS_H + 10.0) * s,
        alpha(SUBTEXT0, fade),
    );
}

/// Scrolls `top` as little as it takes to show `y..y+hh` with room round it.
pub fn keep_visible(top: &mut f32, y: f32, hh: f32, view_h: f32) {
    if y - ROOM_PX < *top {
        *top = (y - ROOM_PX).max(0.0);
    }
    if y + hh + ROOM_PX > *top + view_h {
        *top = y + hh + ROOM_PX - view_h;
    }
}

/// A row: `name` at the left, `value` at the right. `r` is in design px, on screen.
pub fn row(g: &mut Gfx, t: &mut Text, s: f32, r: Rect, name: &str, value: &str, focused: bool) {
    let p = scaled(r, s);
    if focused {
        g.glow(
            p.inflate(OUTLINE_GAP * s),
            16.0 * s,
            GLOW * s,
            alpha(MAUVE, 0.5),
        );
    }
    g.rrect(p, 16.0 * s, if focused { SURFACE1 } else { SURFACE0 }, None);
    let vs = t.shape(value, BODY * s, 700, Some(r.w * 0.5 * s), 1);
    let ns = t.shape(
        name,
        BODY * s,
        700,
        Some((r.w - 2.0 * PAD - 16.0) * s - vs.width),
        1,
    );
    t.draw(g, &ns, p.x + PAD * s, p.cy() - ns.height / 2.0, TEXT);
    t.draw(
        g,
        &vs,
        p.right() - PAD * s - vs.width,
        p.cy() - vs.height / 2.0,
        if focused { TEXT } else { SUBTEXT0 },
    );
}

/// The focus outline round `r` (design px), drawn after every row of the screen (`GL-10`).
pub fn ring(g: &mut Gfx, s: f32, r: Rect, key: u64) {
    let r = crate::anim::ring(key, r);
    g.rrect(
        scaled(r, s).inflate((OUTLINE_GAP + OUTLINE) * s),
        (16.0 + OUTLINE_GAP + OUTLINE) * s,
        [0.0; 4],
        Some((OUTLINE * s, MAUVE)),
    );
}

/// A dimmed screen with a card of rows to pick from, as the home `options` list.
pub fn menu_card(
    g: &mut Gfx,
    t: &mut Text,
    s: f32,
    (w, h): (f32, f32),
    title: &str,
    entries: &[&str],
    focus: usize,
) {
    g.rrect(
        Rect::new(0.0, 0.0, w * s, h * s),
        0.0,
        alpha(BASE, 0.85),
        None,
    );
    let (cw, pad) = (560.0, 32.0);
    let ch = pad + HEADING * 1.25 + 16.0 + entries.len() as f32 * (ROW_H + GAP) + pad - GAP;
    let card = Rect::new((w - cw) / 2.0, (h - ch) / 2.0, cw, ch);
    g.rrect(scaled(card, s), 24.0 * s, MANTLE, None);
    let head = t.shape(title, HEADING * s, 800, Some((cw - 2.0 * pad) * s), 1);
    t.draw(g, &head, (card.x + pad) * s, (card.y + pad) * s, TEXT);
    let mut y = card.y + pad + HEADING * 1.25 + 16.0;
    let mut ringed = None;
    for (i, e) in entries.iter().enumerate() {
        let r = Rect::new(card.x + pad, y, cw - 2.0 * pad, ROW_H);
        row(g, t, s, r, e, "", i == focus);
        if i == focus {
            ringed = Some(r);
        }
        y += ROW_H + GAP;
    }
    if let Some(r) = ringed {
        ring(
            g,
            s,
            r,
            0x4_0000 + focus as u64 + u64::from(crate::anim::hash(title)) * 64,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_follows_the_focused_row_with_room_for_the_ring() {
        let mut top = 0.0;
        keep_visible(&mut top, 480.0, 64.0, 500.0);
        assert_eq!(top, 480.0 + 64.0 + ROOM_PX - 500.0);
        keep_visible(&mut top, 0.0, 64.0, 500.0);
        assert_eq!(top, 0.0, "back to the start");
        let mut top = 100.0;
        keep_visible(&mut top, 150.0, 64.0, 500.0);
        assert_eq!(top, 100.0, "a row in view does not scroll");
    }
}
