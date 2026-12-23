//! Focus movement (`GL-7`): the nearest element in a direction by real layout.

use crate::gfx::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// The index in `rects` that `dir` moves to from `from`, or `from` when nothing lies that
/// way (focus is never lost). Up and down choose the nearest row first and then the
/// nearest column, so a short last row is reached from any column above it. Left and right
/// stay in the row.
pub fn step(rects: &[Rect], from: usize, dir: Dir) -> usize {
    let Some(cur) = rects.get(from) else {
        return 0;
    };
    let (cx, cy) = (cur.cx(), cur.cy());
    let tol = cur.h * 0.4;
    let mut best: Option<(f32, f32, usize)> = None;
    for (i, r) in rects.iter().enumerate() {
        if i == from {
            continue;
        }
        let (dx, dy) = (r.cx() - cx, r.cy() - cy);
        let (primary, secondary) = match dir {
            Dir::Down if dy > tol => (dy, dx.abs()),
            Dir::Up if dy < -tol => (-dy, dx.abs()),
            Dir::Right if dx > 0.0 && dy.abs() <= tol => (dx, dy.abs()),
            Dir::Left if dx < 0.0 && dy.abs() <= tol => (-dx, dy.abs()),
            _ => continue,
        };
        let better = match best {
            None => true,
            Some((bp, bs, _)) => match dir {
                Dir::Up | Dir::Down => {
                    let row_gap = 0.5 * cur.h;
                    if (primary - bp).abs() > row_gap {
                        primary < bp
                    } else {
                        secondary < bs
                    }
                }
                _ => primary < bp,
            },
        };
        if better {
            best = Some((primary, secondary, i));
        }
    }
    best.map_or(from, |b| b.2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(cols: usize, n: usize) -> Vec<Rect> {
        (0..n)
            .map(|i| {
                Rect::new(
                    (i % cols) as f32 * 100.0,
                    (i / cols) as f32 * 150.0,
                    90.0,
                    140.0,
                )
            })
            .collect()
    }

    #[test]
    fn down_and_up_keep_the_column() {
        let g = grid(7, 20);
        assert_eq!(step(&g, 3, Dir::Down), 10);
        assert_eq!(step(&g, 10, Dir::Up), 3);
        assert_eq!(step(&g, 10, Dir::Down), 17);
    }

    #[test]
    fn a_short_last_row_is_reached_from_any_column() {
        let g = grid(7, 17);
        assert_eq!(
            step(&g, 6, Dir::Down),
            13,
            "column 6 of row 1 has no card below"
        );
        assert_eq!(
            step(&g, 13, Dir::Down),
            16,
            "the last card, the nearest in the short row"
        );
        assert_eq!(step(&g, 16, Dir::Down), 16, "nothing below: stay");
    }

    #[test]
    fn left_and_right_stay_in_the_row() {
        let g = grid(7, 20);
        assert_eq!(step(&g, 0, Dir::Left), 0);
        assert_eq!(step(&g, 6, Dir::Right), 6);
        assert_eq!(step(&g, 2, Dir::Right), 3);
        assert_eq!(step(&g, 3, Dir::Left), 2);
    }

    #[test]
    fn rows_of_different_widths_pick_the_nearest_card() {
        let mut r: Vec<Rect> = (0..4)
            .map(|i| Rect::new(i as f32 * 300.0, 0.0, 288.0, 162.0))
            .collect();
        r.extend((0..8).map(|i| Rect::new(i as f32 * 200.0, 300.0, 200.0, 300.0)));
        assert_eq!(
            step(&r, 3, Dir::Down),
            4 + 5,
            "centre 1044 is nearest the centre 1100 of the sixth poster"
        );
        assert_eq!(step(&r, 4 + 7, Dir::Up), 3);
    }

    #[test]
    fn a_move_with_nothing_there_keeps_the_focus() {
        let g = grid(1, 1);
        for d in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
            assert_eq!(step(&g, 0, d), 0);
        }
    }
}
