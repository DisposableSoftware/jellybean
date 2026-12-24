//! The title page and the series page (`GL-40` to `GL-42`): state, keys and drawing. A movie
//! or an episode has `Play` (or `Resume from ...`); a series has a row of seasons.

use crate::app::{App, CELL_W, Kind, SIDE, Screen, fmt_time};
use crate::gfx::{Gfx, Rect};
use crate::images::Req;
use crate::input::Action;
use crate::listcard::{self, Row};
use crate::nav::Dir;
use crate::text::Text;
use crate::theme::*;
use gtk::glib;
use jellybean::imagecache;
use jellybean::jellyfin::Item;
use jellybean::perf;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

const RED: Color = hex(0xf38ba8, 1.0);
const BACKDROP_H: f32 = 520.0;
const BUTTON_H: f32 = 56.0;
const RESUME_MIN_SECONDS: f64 = 10.0;

use crate::gfx::Color;

#[derive(Default)]
pub struct Net {
    item: Option<Item>,
    seasons: Option<Vec<Item>>,
    played: Option<Result<bool, String>>,
}

pub struct Title {
    pub item: Item,
    pub seasons: Option<Vec<Item>>,
    /// The focused button, or the focused season.
    pub focus: usize,
    /// `Some(row)` while the options list is open (`GL-41`).
    pub menu: Option<usize>,
    pub error: Option<String>,
    scroll: f32,
    net: Rc<RefCell<Net>>,
}

impl Title {
    pub fn new(item: Item) -> Self {
        Self {
            item,
            seasons: None,
            focus: 0,
            menu: None,
            error: None,
            scroll: 0.0,
            net: Rc::default(),
        }
    }

    pub fn is_series(&self) -> bool {
        self.item.kind == "Series"
    }
}

/// Where `Resume` starts, in seconds: none when watched or within 10 s of the start (`PLAY-5`).
pub fn resume_seconds(item: &Item) -> f64 {
    let s = item.position_ticks as f64 / 1e7;
    if item.played || s < RESUME_MIN_SECONDS {
        0.0
    } else {
        s
    }
}

/// `Play`, or `Resume from 1:02:03` and `Play from the start` (`BRW-7`).
pub fn button_labels(item: &Item) -> Vec<String> {
    let r = resume_seconds(item);
    if r > 0.0 {
        vec![
            format!("Resume from {}", fmt_time(r)),
            "Play from the start".to_owned(),
        ]
    } else {
        vec!["Play".to_owned()]
    }
}

/// The item as the player is to start it: from the saved position, or from the start.
pub fn play_item(item: &Item, from_start: bool) -> Item {
    let mut it = item.clone();
    it.position_ticks = if from_start {
        0
    } else {
        (resume_seconds(item) * 1e7) as i64
    };
    it
}

/// Year, run time, rating and `Watched` (`LOOK-15`).
pub fn chips(item: &Item) -> Vec<String> {
    let mut v = Vec::new();
    if let Some(y) = item.year {
        v.push(y.to_string());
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
    if item.played {
        v.push("Watched".to_owned());
    }
    v
}

fn eyebrow(item: &Item) -> String {
    if item.kind != "Episode" {
        return String::new();
    }
    let mut parts = Vec::new();
    if !item.series_name.is_empty() {
        parts.push(item.series_name.clone());
    }
    if let (Some(s), Some(e)) = (item.season, item.episode) {
        parts.push(format!("S{s} E{e}"));
    }
    parts.join("  ·  ")
}

fn menu_rows(item: &Item) -> Vec<Row> {
    vec![
        Row::choice(
            if item.played {
                "Mark as unwatched"
            } else {
                "Mark as watched"
            },
            false,
        ),
        Row::choice("Cancel", false),
    ]
}

impl App {
    /// A title or series page for `item` (`GL-40`, `GL-42`).
    pub fn open_title(&mut self, item: Item) {
        perf::mark("title_open", &item.name);
        let title = Title::new(item);
        if title.is_series() {
            let (srv, net, id) = (self.srv.clone(), title.net.clone(), title.item.id.clone());
            glib::MainContext::default().spawn_local(async move {
                let r = srv
                    .client
                    .seasons(&srv.address, &srv.token, &srv.user_id, &id)
                    .await;
                let mut list = r.unwrap_or_default();
                for it in &mut list {
                    it.series_id.get_or_insert_with(|| id.clone());
                }
                net.borrow_mut().seasons = Some(list);
            });
        }
        self.title = Some(title);
        self.screen = Screen::Title;
        self.focus_since = Instant::now();
        self.dirty = true;
    }

    /// Reads the item again once the reports of the player have reached the server (`GL-40`).
    pub fn refresh_title(&mut self) {
        let Some(title) = &self.title else { return };
        let (srv, net, id) = (self.srv.clone(), title.net.clone(), title.item.id.clone());
        let pending = self.pending_reports.clone();
        glib::MainContext::default().spawn_local(async move {
            for _ in 0..40 {
                if pending.get() == 0 {
                    break;
                }
                glib::timeout_future(Duration::from_millis(50)).await;
            }
            if let Ok(item) = srv
                .client
                .item(&srv.address, &srv.token, &srv.user_id, &id)
                .await
            {
                net.borrow_mut().item = Some(item);
            }
        });
    }

    /// Takes what the network left for the page.
    pub fn update_title(&mut self) {
        let Some(title) = &mut self.title else { return };
        let mut net = title.net.borrow_mut();
        if let Some(item) = net.item.take() {
            title.item = item;
            self.dirty = true;
        }
        if let Some(r) = net.played.take() {
            match r {
                Ok(played) => {
                    title.item.played = played;
                    if played {
                        title.item.position_ticks = 0;
                    }
                    title.error = None;
                    title.focus = title.focus.min(button_labels(&title.item).len() - 1);
                }
                Err(e) => title.error = Some(e),
            }
            self.dirty = true;
        }
        let seasons = net.seasons.take();
        drop(net);
        if let Some(list) = seasons {
            self.dirty = true;
            if let [only] = list.as_slice() {
                let season = only.clone();
                self.title = None;
                self.open_list(season, true);
                return;
            }
            if let Some(t) = &mut self.title {
                t.seasons = Some(list);
            }
        }
    }

    pub fn title_focus_desc(&self) -> String {
        let Some(t) = &self.title else {
            return String::new();
        };
        match (t.menu, t.is_series()) {
            (Some(m), _) => format!("title menu {m}"),
            (None, true) => format!("title season {}", t.focus),
            (None, false) => format!("title button {}", t.focus),
        }
    }

    pub fn act_title(&mut self, a: Action) {
        let (w, _) = self.design();
        let Some(title) = &mut self.title else {
            self.screen = Screen::Home;
            return;
        };
        if let Some(m) = title.menu {
            match a {
                Action::Move(d @ (Dir::Up | Dir::Down)) => {
                    title.menu = Some(listcard::step(&menu_rows(&title.item), m, d == Dir::Down));
                }
                Action::Accept => {
                    title.menu = None;
                    if m == 0 {
                        let want = !title.item.played;
                        let (srv, net, id) =
                            (self.srv.clone(), title.net.clone(), title.item.id.clone());
                        glib::MainContext::default().spawn_local(async move {
                            let r = srv
                                .client
                                .set_played(&srv.address, &srv.token, &srv.user_id, &id, want)
                                .await;
                            net.borrow_mut().played = Some(match r {
                                Ok(()) => Ok(want),
                                Err(e) => Err(format!(
                                    "Can't change the watched state: {}",
                                    e.describe(&srv.name)
                                )),
                            });
                        });
                    }
                }
                Action::Back => title.menu = None,
                Action::Quit => self.quit = true,
                _ => {}
            }
            return;
        }
        let series = title.is_series();
        match a {
            Action::Move(Dir::Up) if !series => title.focus = title.focus.saturating_sub(1),
            Action::Move(Dir::Down) if !series => {
                title.focus = (title.focus + 1).min(button_labels(&title.item).len() - 1);
            }
            Action::Move(d @ (Dir::Left | Dir::Right)) if series => {
                let n = title.seasons.as_ref().map_or(0, Vec::len);
                if n > 0 {
                    title.focus = if d == Dir::Left {
                        title.focus.saturating_sub(1)
                    } else {
                        (title.focus + 1).min(n - 1)
                    };
                    let left = SIDE + 16.0 + title.focus as f32 * CELL_W;
                    let right = left + CELL_W;
                    if right - title.scroll > w - SIDE {
                        title.scroll = right - (w - SIDE);
                    }
                    if left - title.scroll < SIDE {
                        title.scroll = (left - SIDE).max(0.0);
                    }
                }
                self.focus_since = Instant::now();
            }
            Action::Accept if series => {
                if let Some(season) = title.seasons.as_ref().and_then(|l| l.get(title.focus)) {
                    let season = season.clone();
                    self.open_list(season, true);
                }
            }
            Action::Accept => {
                let it = play_item(&title.item, title.focus == 1);
                self.start_play(it);
            }
            Action::Options => title.menu = Some(0),
            Action::Back => {
                self.title = None;
                self.screen = if self.lib.is_some() {
                    Screen::Library
                } else {
                    Screen::Home
                };
            }
            Action::Quit => self.quit = true,
            _ => {}
        }
        if matches!(a, Action::Move(_)) {
            self.focus_since = Instant::now();
        }
    }

    fn button(g: &mut Gfx, t: &mut Text, s: f32, r: Rect, label: &str, primary: bool, on: bool) {
        if on {
            g.glow(
                r.inflate(OUTLINE_GAP * s),
                16.0 * s,
                GLOW * s,
                alpha(MAUVE, 0.5),
            );
        }
        let fill = if primary {
            MAUVE
        } else if on {
            SURFACE1
        } else {
            SURFACE0
        };
        g.rrect(r, 16.0 * s, fill, None);
        let sh = t.shape(label, BODY * s, 700, Some(r.w), 1);
        t.draw(
            g,
            &sh,
            r.cx() - sh.width / 2.0,
            r.cy() - sh.height / 2.0,
            if primary { BASE } else { TEXT },
        );
        if on {
            g.rrect(
                r.inflate((OUTLINE_GAP + OUTLINE) * s),
                (16.0 + OUTLINE_GAP + OUTLINE) * s,
                [0.0; 4],
                Some((OUTLINE * s, MAUVE)),
            );
        }
    }

    pub fn draw_title(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32) {
        let Some(title) = &self.title else { return };
        let item = title.item.clone();
        let (focus, menu, error, scroll) =
            (title.focus, title.menu, title.error.clone(), title.scroll);
        let seasons = title.seasons.clone();
        let series = title.is_series();
        let has_backdrop = item.backdrop_id.is_some() && item.backdrop_tag.is_some();
        let poster_mode = !has_backdrop && item.poster_tag.is_some();
        if let (Some(id), Some(tag)) = (&item.backdrop_id, &item.backdrop_tag) {
            let req = Req {
                backdrop: true,
                id: id.clone(),
                tag: tag.clone(),
                width: imagecache::width_for(1280.0, f64::from(s), 800, 1920),
            };
            let area = Rect::new(0.0, 0.0, w * s, BACKDROP_H * s);
            if let Some(got) = self.images.get(&req) {
                g.image(area, 0.0, got.tex, got.size, 1.0);
            }
            g.gradient(area, 0.0, false, alpha(BASE, 0.94), alpha(BASE, 0.2));
            g.gradient(
                Rect::new(0.0, area.h * 0.35, area.w, area.h * 0.65 + 1.0),
                0.0,
                true,
                alpha(BASE, 0.0),
                BASE,
            );
        }
        let lead = SIDE + ROOM;
        if poster_mode {
            let r = Rect::new(lead * s, 36.0 * s, POSTER.0 * s, POSTER.1 * s);
            let req = self.poster_req(&item, POSTER.0, Kind::Poster);
            match req.and_then(|q| self.images.get(&q)) {
                Some(got) => g.image(r, RADIUS * s, got.tex, got.size, 1.0),
                None => g.rrect(r, RADIUS * s, SURFACE0, None),
            }
        }
        let x0 = if poster_mode {
            lead + POSTER.0 + 32.0
        } else {
            lead
        };
        let tw = if poster_mode { w - x0 - 48.0 } else { w * 0.55 };
        let mut y = 36.0;
        let eb = eyebrow(&item);
        if !eb.is_empty() {
            let sh = t.shape(&eb, BODY * s, 700, Some(tw * s), 1);
            t.draw(g, &sh, x0 * s, y * s, SUBTEXT0);
            y += LINE + 4.0;
        }
        let head = t.shape(&item.name, 56.0 * s, 800, Some(tw * s), 2);
        t.draw(g, &head, x0 * s, y * s, TEXT);
        y += head.height / s + 8.0;
        let mut cx = x0;
        for c in chips(&item) {
            let sh = t.shape(&c, BODY * s, 700, None, 1);
            let cw = sh.width / s + 32.0;
            let r = Rect::new(cx * s, y * s, cw * s, 36.0 * s);
            g.rrect(r, 18.0 * s, alpha(SURFACE0, 0.92), None);
            let col = if c == "Watched" { MAUVE } else { TEXT };
            t.draw(
                g,
                &sh,
                r.cx() - sh.width / 2.0,
                r.cy() - sh.height / 2.0,
                col,
            );
            cx += cw + 8.0;
        }
        y += 36.0 + 16.0;
        if !item.overview.is_empty() {
            let lines = if series { 3 } else { 4 };
            let sh = t.shape_block(
                &item.overview,
                BODY * s,
                400,
                Some(tw * s),
                lines,
                crate::text::Flow::Paragraphs,
            );
            t.draw(g, &sh, x0 * s, y * s, TEXT);
            y += sh.height / s + 24.0;
        }
        if series {
            y = y.max(if poster_mode {
                36.0 + POSTER.1 + 16.0
            } else {
                0.0
            });
            self.draw_seasons(g, t, s, w, y, seasons.as_deref(), focus, scroll);
        } else {
            for (i, label) in button_labels(&item).iter().enumerate() {
                let sh = t.shape(label, BODY * s, 700, None, 1);
                let bw = (sh.width / s + 80.0).max(260.0);
                let r = Rect::new(x0 * s, y * s, bw * s, BUTTON_H * s);
                Self::button(g, t, s, r, label, i == 0, menu.is_none() && focus == i);
                y += BUTTON_H + 12.0;
            }
        }
        if let Some(e) = error {
            let sh = t.shape(&e, BODY * s, 700, Some((w - 2.0 * lead) * s), 2);
            t.draw(g, &sh, lead * s, (h - 64.0) * s, RED);
        }
        if let Some(m) = menu {
            let rows = menu_rows(&item);
            listcard::draw(g, t, s, (w, h), "Options", &rows, m, false);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_seasons(
        &mut self,
        g: &mut Gfx,
        t: &mut Text,
        s: f32,
        w: f32,
        y: f32,
        seasons: Option<&[Item]>,
        focus: usize,
        scroll: f32,
    ) {
        let hd = t.shape("Seasons", ROW_TITLE * s, 800, None, 1);
        t.draw(g, &hd, (SIDE + ROOM) * s, (y + 4.0) * s, TEXT);
        let Some(list) = seasons else {
            let sh = t.shape("Loading", BODY * s, 700, None, 1);
            t.draw(
                g,
                &sh,
                (SIDE + ROOM) * s,
                (y + ROW_TITLE * 1.25 + 16.0) * s,
                SUBTEXT0,
            );
            return;
        };
        let cy = y + 44.0;
        let scroll_a = crate::anim::follow(crate::app::K_LIST_Y + 5, scroll);
        g.push_clip(Rect::new(0.0, cy * s - 24.0 * s, w * s, 420.0 * s));
        let mut focused = None;
        for (i, it) in list.iter().enumerate() {
            let x = SIDE + ROOM + i as f32 * CELL_W - scroll;
            let x = x + (scroll - scroll_a);
            if x > w || x + CELL_W < 0.0 {
                continue;
            }
            if i == focus {
                focused = Some((it.clone(), x));
            } else {
                self.card(g, t, s, it, Kind::Poster, x, cy, GRID_POSTER);
            }
        }
        if let Some((it, x)) = focused {
            let k = self.focus_scale();
            let (cw, ch) = GRID_POSTER;
            g.push_scale_about(k, (x + cw / 2.0) * s, (cy + (ch + 58.0) / 2.0) * s);
            let p = Rect::new(x * s, cy * s, cw * s, ch * s);
            let p = crate::anim::ring(0x7_0000 + focus as u64, p);
            g.glow(
                p.inflate(OUTLINE_GAP * s),
                RADIUS * s,
                GLOW * s,
                alpha(MAUVE, 0.5),
            );
            self.card(g, t, s, &it, Kind::Poster, x, cy, GRID_POSTER);
            Self::ring(g, s, p, RADIUS);
            g.pop_xf();
        }
        g.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn movie() -> Item {
        Item {
            id: "m".into(),
            name: "Movie".into(),
            year: Some(1999),
            minutes: Some(116),
            rating: "PG".into(),
            ..Item::default()
        }
    }

    #[test]
    fn a_saved_position_gives_resume_and_play_from_the_start() {
        let mut it = movie();
        assert_eq!(button_labels(&it), ["Play"]);
        it.position_ticks = 3723 * 10_000_000;
        assert_eq!(
            button_labels(&it),
            ["Resume from 1:02:03", "Play from the start"]
        );
        assert_eq!(play_item(&it, false).position_ticks, 3723 * 10_000_000);
        assert_eq!(play_item(&it, true).position_ticks, 0);
    }

    #[test]
    fn a_watched_title_or_one_near_the_start_has_no_resume() {
        let mut it = movie();
        it.position_ticks = 99_000_000;
        assert_eq!(button_labels(&it), ["Play"], "9.9 s is none");
        it.position_ticks = 100_000_000;
        assert_eq!(button_labels(&it).len(), 2, "10 s counts");
        it.played = true;
        assert_eq!(button_labels(&it), ["Play"]);
        assert_eq!(play_item(&it, false).position_ticks, 0);
    }

    #[test]
    fn the_chips_say_what_is_known() {
        let mut it = movie();
        assert_eq!(chips(&it), ["1999", "1 h 56 min", "PG"]);
        it.played = true;
        it.minutes = Some(45);
        it.rating.clear();
        assert_eq!(chips(&it), ["1999", "45 min", "Watched"]);
    }

    #[test]
    fn the_options_list_offers_the_other_state() {
        let mut it = movie();
        let label = |r: &Row| match r {
            Row::Choice { label, .. } => label.clone(),
            _ => String::new(),
        };
        assert_eq!(label(&menu_rows(&it)[0]), "Mark as watched");
        it.played = true;
        assert_eq!(label(&menu_rows(&it)[0]), "Mark as unwatched");
        assert_eq!(label(&menu_rows(&it)[1]), "Cancel");
    }
}
