//! The episode list (`GL-48`): one wide row for each episode, with its picture, number and
//! full title, meta line and overview. A season page and a one-season series page draw it.

use crate::app::{App, Kind, SIDE};
use crate::gfx::Color;
use crate::gfx::{Gfx, Rect};
use crate::images::Req;
use crate::text::{Flow, Text};
use crate::theme::*;
use jellybean::jellyfin::Item;
use jellybean::perf;
use std::time::Instant;

pub const HERO_H: f32 = 280.0;
const TEXT_GAP: f32 = 24.0;

/// Sizes of a row: compact on a season page (the hero has the overview), full on a series page.
#[derive(Clone, Copy)]
pub struct Dims {
    pub thumb: (f32, f32),
    pub margin: f32,
    pub title_px: f32,
}

pub const COMPACT: Dims = Dims {
    thumb: (144.0, 81.0),
    margin: 6.0,
    title_px: 22.0,
};
pub const FULL: Dims = Dims {
    thumb: (280.0, 158.0),
    margin: 10.0,
    title_px: ROW_TITLE,
};

impl Dims {
    pub fn row_h(self) -> f32 {
        self.thumb.1 + 2.0 * self.margin
    }
    pub fn pitch(self) -> f32 {
        self.row_h() + if self.margin < 8.0 { 6.0 } else { 8.0 }
    }
}

/// Whole rows that fit under `head` design px in a window `h` tall (`BRW-17`).
pub fn view_rows(h: f32, head: f32, d: Dims) -> usize {
    (((h - head - 8.0) / d.pitch()).floor() as usize).max(1)
}

/// `6. Good Damage`: the number and the full title.
pub fn row_title(item: &Item) -> String {
    match item.episode {
        Some(n) => format!("{n}. {}", item.name),
        None => item.name.clone(),
    }
}

/// `Mar 3, 2020`, from `2020-03-03`.
pub fn air_date(d: &str) -> Option<String> {
    let mut it = d.split('-');
    let (y, m, day) = (it.next()?, it.next()?, it.next()?);
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = MONTHS.get(m.parse::<usize>().ok()?.checked_sub(1)?)?;
    Some(format!("{month} {}, {y}", day.parse::<u32>().ok()?))
}

/// Air date, run time and rating, each only when the server has it.
pub fn meta(item: &Item) -> String {
    let mut v = Vec::new();
    if let Some(d) = item.premiere.as_deref().and_then(air_date) {
        v.push(d);
    }
    if let Some(m) = item.minutes.filter(|m| *m > 0) {
        v.push(if m >= 60 {
            format!("{} h {} min", m / 60, m % 60)
        } else {
            format!("{m} min")
        });
    }
    if !item.rating.is_empty() {
        v.push(item.rating.clone());
    }
    v.join("  ·  ")
}

/// Lines of overview a full row has left under `title_lines` lines of title and a meta line.
pub fn overview_lines(title_lines: usize, has_meta: bool) -> usize {
    let used =
        title_lines as f32 * FULL.title_px * 1.25 + if has_meta { LINE + 4.0 } else { 0.0 } + 4.0;
    (((FULL.thumb.1 - used) / LINE).floor() as usize).clamp(1, 3)
}

fn fade(c: Color, k: f32) -> Color {
    [c[0], c[1], c[2], c[3] * k]
}

/// `S6 E2  ·  Mar 3, 2020  ·  25 min  ·  TV-MA  ·  Watched`.
pub fn hero_meta(item: &Item) -> String {
    let mut v = Vec::new();
    if let (Some(s), Some(e)) = (item.season, item.episode) {
        v.push(format!("S{s} E{e}"));
    }
    let m = meta(item);
    if !m.is_empty() {
        v.push(m);
    }
    if item.played {
        v.push("Watched".to_owned());
    }
    v.join("  ·  ")
}

/// What the season hero shows, and the fade from what it showed before (`GL-49`).
#[derive(Default)]
pub struct EpHero {
    cur: Option<Item>,
    prev: Option<Item>,
    since: Option<Instant>,
}

impl EpHero {
    /// Retargets to `item`. A change during a fade starts the next fade from what is on screen.
    pub fn show(&mut self, item: &Item) {
        if self.cur.as_ref().is_some_and(|c| c.id == item.id) {
            self.cur = Some(item.clone());
            return;
        }
        perf::mark("hero_episode", &item.id);
        self.prev = self.cur.take();
        self.cur = Some(item.clone());
        self.since = Some(Instant::now());
    }

    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// 0 to 1 over `anim::FADE` (instant with the animations off).
    pub fn progress(&self) -> f32 {
        match self.since {
            Some(t) if crate::anim::enabled() => {
                (crate::anim::scaled(t.elapsed().as_secs_f32()) / crate::anim::FADE).min(1.0)
            }
            _ => 1.0,
        }
    }

    pub fn fading(&self) -> bool {
        self.prev.is_some() && self.progress() < 1.0
    }
}

impl App {
    /// One row at `x`, `y` (design px, `w` wide). The focused row is drawn last by the caller
    /// with `ring_key` set (`GL-10`).
    #[allow(clippy::too_many_arguments)]
    pub fn episode_row(
        &mut self,
        g: &mut Gfx,
        t: &mut Text,
        s: f32,
        (x, y, w): (f32, f32, f32),
        item: &Item,
        full: bool,
        ring_key: Option<u64>,
    ) {
        let d = if full { FULL } else { COMPACT };
        let (thumb, margin) = (d.thumb, d.margin);
        let row = Rect::new(x * s, y * s, w * s, d.row_h() * s);
        let on = ring_key.is_some();
        let pr = ring_key.map_or(row, |k| crate::anim::ring(k, row));
        if on {
            g.glow(
                pr.inflate(OUTLINE_GAP * s),
                RADIUS * s,
                GLOW * s,
                alpha(MAUVE, 0.5),
            );
        }
        g.rrect(
            row,
            RADIUS * s,
            alpha(if on { SURFACE1 } else { SURFACE0 }, 0.9),
            None,
        );
        let pic = Rect::new((x + margin) * s, (y + margin) * s, thumb.0 * s, thumb.1 * s);
        let req = self.poster_req(item, thumb.0, Kind::Poster);
        let got = req.as_ref().and_then(|q| self.images.get(q));
        match got {
            Some(got) => {
                if got.fade < 1.0 {
                    g.rrect(pic, RADIUS * s, MANTLE, None);
                }
                g.image(pic, RADIUS * s, got.tex, got.size, got.fade);
            }
            None => {
                let failed = req.is_none() || req.as_ref().is_some_and(|q| self.images.failed(q));
                g.rrect(
                    pic,
                    RADIUS * s,
                    if failed { MANTLE } else { alpha(MANTLE, 0.8) },
                    None,
                );
                if failed {
                    let label = item.episode.map_or("E".to_owned(), |n| format!("E{n}"));
                    let sh = t.shape(
                        &label,
                        22.0 * if full { 1.8 } else { 1.0 } * s,
                        800,
                        None,
                        1,
                    );
                    t.draw(
                        g,
                        &sh,
                        pic.cx() - sh.width / 2.0,
                        pic.cy() - sh.height / 2.0,
                        SUBTEXT0,
                    );
                }
            }
        }
        if item.position_ticks > 0
            && !item.played
            && let Some(m) = item.minutes.filter(|m| *m > 0)
        {
            let frac = (item.position_ticks as f32 / (m as f32 * 600_000_000.0)).clamp(0.0, 1.0);
            let bar = Rect::new(
                pic.x + 6.0 * s,
                pic.bottom() - 12.0 * s,
                pic.w - 12.0 * s,
                6.0 * s,
            );
            g.rrect(bar, 3.0 * s, alpha(MANTLE, 0.8), None);
            g.rrect(
                Rect::new(bar.x, bar.y, bar.w * frac, bar.h),
                3.0 * s,
                MAUVE,
                None,
            );
        }
        if item.played {
            let dd = if full { 32.0 } else { 24.0 } * s;
            let badge = Rect::new(pic.right() - dd - 6.0 * s, pic.y + 6.0 * s, dd, dd);
            g.rrect(badge, dd / 2.0, MAUVE, None);
            let sh = t.shape("✓", dd * 0.7, 800, None, 1);
            t.draw(
                g,
                &sh,
                badge.cx() - sh.width / 2.0,
                badge.cy() - sh.height / 2.0,
                BASE,
            );
        }
        let tx = x + margin + thumb.0 + TEXT_GAP;
        let tw = (w - (tx - x) - TEXT_GAP) * s;
        g.push_clip(Rect::new(tx * s, (y + margin) * s, tw, thumb.1 * s));
        let head = t.shape(&row_title(item), d.title_px * s, 800, Some(tw), 2);
        let title_lines = ((head.height / s) / (d.title_px * 1.25) + 0.25)
            .floor()
            .max(1.0) as usize;
        let mut ty = (y + margin) * s;
        t.draw(g, &head, tx * s, ty, TEXT);
        ty += head.height + 4.0 * s;
        let m = if full {
            meta(item)
        } else {
            item.minutes
                .filter(|m| *m > 0)
                .map_or(String::new(), |m| format!("{m} min"))
        };
        if !m.is_empty() {
            let sh = t.shape(&m, BODY * s, 700, Some(tw), 1);
            t.draw(g, &sh, tx * s, ty, SUBTEXT0);
            ty += (LINE + 4.0) * s;
        }
        if full && !item.overview.is_empty() {
            let lines = overview_lines(title_lines, !m.is_empty());
            let sh = t.shape_block(&item.overview, BODY * s, 400, Some(tw), lines, Flow::Flat);
            t.draw(g, &sh, tx * s, ty, SUBTEXT0);
        }
        g.pop_clip();
        if on {
            Self::ring(g, s, pr, RADIUS);
        }
    }

    /// The season page (`GL-49`): the hero of the focused episode on top, the compact list
    /// scrolling under it.
    pub fn draw_season(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32) {
        let Some(lib) = self.lib.as_ref() else { return };
        let (card, top, name) = (lib.card, lib.top, lib.view.name.clone());
        let mut depth = 0;
        let mut up = lib.parent.as_deref();
        while let Some(l) = up {
            depth += 1;
            up = l.parent.as_deref();
        }
        let (total, focused, series, first_ep) = {
            let d = self.data.borrow();
            let f = d.lib_items.get(card).cloned().flatten();
            let first = d.lib_items.first().cloned().flatten();
            (
                d.lib_total,
                f,
                first.as_ref().map(|e| e.series_name.clone()),
                first,
            )
        };
        let _ = first_ep;
        let vis = view_rows(h, HERO_H, COMPACT);
        let pitch = COMPACT.pitch();
        let ytop = crate::anim::follow(crate::app::K_LIB_Y + depth, top as f32 * pitch);
        let r0 = (ytop / pitch).floor().max(0.0) as usize;
        let rows: Vec<Option<Item>> = {
            let d = self.data.borrow();
            let last = (r0 + vis + 2).min(total.unwrap_or(0) as usize);
            (r0..last)
                .map(|i| d.lib_items.get(i).cloned().flatten())
                .collect()
        };
        let (rx, rw) = (SIDE + ROOM, w - 2.0 * (SIDE + ROOM));
        let mut ring = None;
        g.push_clip(Rect::new(0.0, HERO_H * s, w * s, (h - HERO_H) * s));
        for (k, it) in rows.iter().enumerate() {
            let i = r0 + k;
            let y = HERO_H + 8.0 + i as f32 * pitch - ytop;
            let Some(it) = it else {
                let r = Rect::new(rx * s, y * s, rw * s, COMPACT.row_h() * s);
                g.rrect(r, RADIUS * s, alpha(SURFACE0, 0.55), None);
                continue;
            };
            if i == card {
                ring = Some((it.clone(), y));
            } else {
                self.episode_row(g, t, s, (rx, y, rw), it, false, None);
            }
        }
        if let Some((it, y)) = ring {
            self.episode_row(
                g,
                t,
                s,
                (rx, y, rw),
                &it,
                false,
                Some(0x4_0000 + card as u64),
            );
        }
        g.pop_clip();
        match &focused {
            Some(it) => self.ep_hero.show(it),
            None => self.ep_hero.forget(),
        }
        let line = match series.filter(|n| !n.is_empty()) {
            Some(n) => format!("{n}  ·  {name}"),
            None => name,
        };
        self.draw_ep_hero(g, t, s, w, &line);
        match total {
            Some(0) => {
                let sh = t.shape("No episodes", BODY * s, 700, None, 1);
                t.draw(g, &sh, rx * s, (HERO_H + 24.0) * s, SUBTEXT0);
            }
            None => {
                let sh = t.shape("Loading", BODY * s, 700, None, 1);
                t.draw(g, &sh, rx * s, (HERO_H + 24.0) * s, SUBTEXT0);
            }
            _ => {}
        }
    }

    fn draw_ep_hero(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, line: &str) {
        let a = self.ep_hero.progress();
        let area = Rect::new(0.0, 0.0, w * s, HERO_H * s);
        let (cur, prev) = (self.ep_hero.cur.clone(), self.ep_hero.prev.clone());
        if a >= 1.0 {
            self.ep_hero.prev = None;
        }
        if a < 1.0
            && let Some(p) = &prev
        {
            self.hero_picture(g, s, area, p, 1.0);
        }
        if let Some(c) = &cur {
            self.hero_picture(g, s, area, c, if prev.is_some() { a } else { 1.0 });
        }
        g.gradient(area, 0.0, false, alpha(BASE, 0.92), alpha(BASE, 0.1));
        g.gradient(
            Rect::new(0.0, area.h * 0.3, area.w, area.h * 0.7 + 1.0),
            0.0,
            true,
            alpha(BASE, 0.0),
            BASE,
        );
        let sh = t.shape(line, BODY * s, 700, Some(w * 0.8 * s), 1);
        t.draw(g, &sh, SIDE * s + ROOM * s, 14.0 * s, SUBTEXT0);
        if a < 1.0
            && let Some(p) = &prev
        {
            Self::hero_text(g, t, s, w, p, 1.0 - a);
        }
        if let Some(c) = &cur {
            Self::hero_text(g, t, s, w, c, if prev.is_some() { a } else { 1.0 });
        }
    }

    fn hero_picture(&mut self, g: &mut Gfx, s: f32, area: Rect, item: &Item, k: f32) {
        let width = jellybean::imagecache::width_for(1280.0, f64::from(s), 400, 1280);
        let still = item.poster_tag.as_ref().map(|tag| Req {
            backdrop: false,
            id: item.id.clone(),
            tag: tag.clone(),
            width,
        });
        let back = match (&item.backdrop_id, &item.backdrop_tag) {
            (Some(id), Some(tag)) => Some(Req {
                backdrop: true,
                id: id.clone(),
                tag: tag.clone(),
                width,
            }),
            _ => None,
        };
        for req in [still, back].into_iter().flatten() {
            if let Some(got) = self.images.get(&req) {
                g.image(area, 0.0, got.tex, got.size, k);
                return;
            }
        }
    }

    fn hero_text(g: &mut Gfx, t: &mut Text, s: f32, w: f32, item: &Item, k: f32) {
        let x = (SIDE + ROOM) * s;
        let tw = Some(w * 0.62 * s);
        let head = t.shape(&item.name, HERO_TITLE * s, 800, tw, 2);
        let mut y = 46.0 * s;
        t.draw(g, &head, x, y, fade(TEXT, k));
        y += head.height + 4.0 * s;
        let m = hero_meta(item);
        if !m.is_empty() {
            let sh = t.shape(&m, BODY * s, 700, tw, 1);
            t.draw(g, &sh, x, y, fade(SUBTEXT0, k));
            y += (LINE + 8.0) * s;
        }
        if !item.overview.is_empty() {
            let sh = t.shape_block(&item.overview, BODY * s, 400, tw, 3, Flow::Flat);
            t.draw(g, &sh, x, y, fade(TEXT, k));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep() -> Item {
        Item {
            name: "Good Damage".into(),
            episode: Some(6),
            minutes: Some(25),
            rating: "TV-MA".into(),
            premiere: Some("2020-03-03".into()),
            ..Item::default()
        }
    }

    #[test]
    fn the_title_has_the_number_and_all_of_the_name() {
        let mut e = ep();
        assert_eq!(row_title(&e), "6. Good Damage");
        e.name = "A Very Long Title That Would Have Been Cut To Ten Characters".into();
        assert!(row_title(&e).ends_with("Ten Characters"));
        e.episode = None;
        assert_eq!(row_title(&e), e.name);
    }

    #[test]
    fn the_meta_line_has_what_the_server_knows() {
        let mut e = ep();
        assert_eq!(meta(&e), "Mar 3, 2020  ·  25 min  ·  TV-MA");
        e.premiere = None;
        e.rating.clear();
        e.minutes = Some(70);
        assert_eq!(meta(&e), "1 h 10 min");
        e.minutes = None;
        assert_eq!(meta(&e), "");
        assert_eq!(air_date("2020-13-03"), None);
    }

    #[test]
    fn rows_are_whole_and_the_overview_gets_what_is_left() {
        assert!(COMPACT.row_h() >= 64.0 && FULL.row_h() >= 64.0);
        assert_eq!(
            view_rows(720.0, HERO_H, COMPACT),
            4,
            "four compact rows under the hero"
        );
        assert_eq!(view_rows(100.0, HERO_H, COMPACT), 1);
        assert_eq!(overview_lines(1, true), 3);
        assert_eq!(overview_lines(2, true), 2);
        assert_eq!(overview_lines(2, false), 3);
    }

    #[test]
    fn the_hero_line_and_the_retarget() {
        let mut e = ep();
        e.season = Some(6);
        assert_eq!(hero_meta(&e), "S6 E6  ·  Mar 3, 2020  ·  25 min  ·  TV-MA");
        e.played = true;
        assert!(hero_meta(&e).ends_with("Watched"));
        let mut h = EpHero::default();
        let (mut a, mut b) = (ep(), ep());
        a.id = "a".into();
        b.id = "b".into();
        h.show(&a);
        assert!(h.prev.is_none(), "the first one does not fade");
        h.show(&b);
        h.show(&a);
        h.show(&b);
        assert_eq!(
            h.cur.as_ref().map(|i| i.id.as_str()),
            Some("b"),
            "the latest wins"
        );
        assert_eq!(
            h.prev.as_ref().map(|i| i.id.as_str()),
            Some("a"),
            "one fade, from what was on screen"
        );
    }
}
