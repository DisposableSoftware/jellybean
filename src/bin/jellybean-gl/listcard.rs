//! A card with a list in it (`GL-41`, `GL-43`, `GL-44`): a heading, rows the user moves
//! through, headings and plain lines between them. The title page's options and the
//! player's track lists draw through it.

use crate::gfx::{Gfx, Rect};
use crate::text::Text;
use crate::theme::*;

#[allow(dead_code)] // the player lists use the rest (`GL-43`)
pub enum Row {
    /// A heading over the rows that follow; the focus skips it.
    Head(String),
    /// A choice; `current` marks the one in use.
    Choice { label: String, current: bool },
    /// A line of text (a state, a note); the focus skips it.
    Line(String),
}

impl Row {
    pub fn choice(label: impl Into<String>, current: bool) -> Self {
        Row::Choice {
            label: label.into(),
            current,
        }
    }

    #[allow(dead_code)]
    pub fn selectable(&self) -> bool {
        matches!(self, Row::Choice { .. })
    }
}

/// The row that `up` or `down` moves to from `from`: the next choice that way, or `from`.
pub fn step(rows: &[Row], from: usize, down: bool) -> usize {
    let mut i = from;
    loop {
        let next = if down {
            i.checked_add(1).filter(|n| *n < rows.len())
        } else {
            i.checked_sub(1)
        };
        match next {
            Some(n) if rows[n].selectable() => return n,
            Some(n) => i = n,
            None => return from,
        }
    }
}

/// The first choice, for the focus when the list opens.
#[allow(dead_code)]
pub fn first_choice(rows: &[Row]) -> usize {
    rows.iter().position(Row::selectable).unwrap_or(0)
}

const CARD_W: f32 = 760.0;
const PAD: f32 = 32.0;
const CHOICE_H: f32 = 48.0;
const GAP: f32 = 8.0;

/// Draws the card over a dimmed screen. `over_video` dims less, so the picture stays in view.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    g: &mut Gfx,
    t: &mut Text,
    s: f32,
    (w, h): (f32, f32),
    title: &str,
    rows: &[Row],
    focus: usize,
    over_video: bool,
) {
    g.rrect(
        Rect::new(0.0, 0.0, w * s, h * s),
        0.0,
        alpha(BASE, if over_video { 0.55 } else { 0.85 }),
        None,
    );
    let inner = (CARD_W - 2.0 * PAD) * s;
    let head = t.shape(title, HEADING * s, 800, Some(inner), 1);
    let head_h = HEADING * 1.25 + 16.0;
    // Each row's top and height, in design px, measured from the top of the list.
    let mut spots = Vec::new();
    let mut y = 0.0;
    for r in rows {
        let hh = match r {
            Row::Choice { .. } => CHOICE_H,
            Row::Head(_) => ROW_TITLE * 1.25 + 8.0,
            Row::Line(l) => t.shape(l, BODY * s, 400, Some(inner), 6).height / s + 4.0,
        };
        spots.push((y, hh));
        y += hh + GAP;
    }
    let total = (y - GAP).max(0.0);
    let max_view = h - 2.0 * 40.0 - 2.0 * PAD - head_h;
    let view = total.min(max_view);
    let scroll = spots
        .get(focus)
        .map_or(0.0, |(fy, fh)| (fy + fh - view).max(0.0));
    let ch = 2.0 * PAD + head_h + view;
    let card = Rect::new(
        (w - CARD_W) / 2.0 * s,
        (h - ch) / 2.0 * s,
        CARD_W * s,
        ch * s,
    );
    g.rrect(card, 24.0 * s, MANTLE, None);
    let x = card.x + PAD * s;
    t.draw(g, &head, x, card.y + PAD * s, TEXT);
    let top = card.y + (PAD + head_h) * s;
    g.push_clip(Rect::new(
        card.x,
        top - 4.0 * s,
        card.w,
        view * s + 8.0 * s + 12.0 * s,
    ));
    let mut ringed = None;
    for (i, r) in rows.iter().enumerate() {
        let (ry, rh) = spots[i];
        let py = top + (ry - scroll) * s;
        if py + rh * s < top - 4.0 * s || py > top + (view + 4.0) * s {
            continue;
        }
        match r {
            Row::Head(l) => {
                let sh = t.shape(l, ROW_TITLE * s, 800, Some(inner), 1);
                t.draw(g, &sh, x, py, SUBTEXT0);
            }
            Row::Line(l) => {
                let sh = t.shape(l, BODY * s, 400, Some(inner), 6);
                t.draw(g, &sh, x, py, SUBTEXT0);
            }
            Row::Choice { label, current } => {
                let rect = Rect::new(x, py, inner, rh * s);
                let on = i == focus;
                if on {
                    g.glow(
                        rect.inflate(OUTLINE_GAP * s),
                        16.0 * s,
                        GLOW * s,
                        alpha(MAUVE, 0.45),
                    );
                }
                g.rrect(rect, 16.0 * s, if on { SURFACE1 } else { SURFACE0 }, None);
                let tx = rect.x + 20.0 * s;
                if *current {
                    let d = 10.0 * s;
                    g.rrect(
                        Rect::new(tx, rect.cy() - d / 2.0, d, d),
                        d / 2.0,
                        MAUVE,
                        None,
                    );
                }
                let sh = t.shape(label, BODY * s, 700, Some(inner - 56.0 * s), 1);
                t.draw(g, &sh, tx + 28.0 * s, rect.cy() - sh.height / 2.0, TEXT);
                if on {
                    ringed = Some(rect);
                }
            }
        }
    }
    if let Some(r) = ringed {
        g.rrect(
            r.inflate((OUTLINE_GAP + OUTLINE) * s),
            (16.0 + OUTLINE_GAP + OUTLINE) * s,
            [0.0; 4],
            Some((OUTLINE * s, MAUVE)),
        );
    }
    g.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<Row> {
        vec![
            Row::Head("Audio".into()),
            Row::choice("English", true),
            Row::choice("French", false),
            Row::Head("Subtitles".into()),
            Row::choice("Off", true),
            Row::Line("Searching".into()),
        ]
    }

    #[test]
    fn the_focus_skips_headings_and_lines() {
        let r = rows();
        assert_eq!(first_choice(&r), 1);
        assert_eq!(step(&r, 1, true), 2);
        assert_eq!(step(&r, 2, true), 4, "over the heading");
        assert_eq!(step(&r, 4, true), 4, "a line is not a stop");
        assert_eq!(step(&r, 4, false), 2);
        assert_eq!(step(&r, 1, false), 1, "nothing above the first choice");
    }
}
