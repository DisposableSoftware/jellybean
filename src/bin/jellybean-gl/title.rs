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
use jellybean::jellyfin::{Item, Person, order_cast};
use jellybean::perf;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

const RED: Color = hex(0xf38ba8, 1.0);
const BACKDROP_H: f32 = 520.0;
const BUTTON_H: f32 = 56.0;
const RESUME_MIN_SECONDS: f64 = 10.0;
/// The cast row (`GL-101`), design px.
const PHOTO: f32 = 128.0;
const CAST_CARD_W: f32 = 144.0;
pub const CAST_W: f32 = CAST_CARD_W + 16.0;
const CAST_ROW_H: f32 = 44.0 + ROOM + PHOTO + 8.0 + 2.0 * LINE + ROOM;
const K_TITLE_Y: u32 = crate::app::K_LIST_Y + 6;
const K_CAST_X: u32 = crate::app::K_LIST_Y + 7;

use crate::gfx::Color;

#[derive(Default)]
pub struct Net {
    item: Option<Item>,
    seasons: Option<Vec<Item>>,
    people: Option<Vec<Person>>,
    played: Option<Result<bool, String>>,
}

struct Lay {
    poster_mode: bool,
    x0: f32,
    tw: f32,
    eb: String,
    y_eb: f32,
    head: std::rc::Rc<crate::text::Shaped>,
    y_head: f32,
    y_chips: f32,
    y_over: f32,
    over: Option<std::rc::Rc<crate::text::Shaped>>,
    y_body: f32,
    cast_y: f32,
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
    /// The cast row, in the order of `order_cast` (`GL-100`).
    pub people: Vec<Person>,
    /// `Some(card)` while the cast row has the focus (`GL-101`).
    pub cast: Option<usize>,
    /// The card the focus was last on, for coming back to the row.
    pub cast_at: usize,
    cast_scroll: f32,
    net: Rc<RefCell<Net>>,
    /// The page's requests, aborted when it is dropped (`GL-103`, `BRW-6`).
    tasks: Vec<glib::JoinHandle<()>>,
}

impl Drop for Title {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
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
            people: Vec::new(),
            cast: None,
            cast_at: 0,
            cast_scroll: 0.0,
            net: Rc::default(),
            tasks: Vec::new(),
        }
    }

    pub fn is_series(&self) -> bool {
        self.item.kind == "Series"
    }
}

/// The scroll that keeps the span `left..right` inside the margins of a row `w` wide.
pub fn reveal(mut scroll: f32, left: f32, right: f32, w: f32) -> f32 {
    if right - scroll > w - SIDE {
        scroll = right - (w - SIDE);
    }
    if left - scroll < SIDE {
        scroll = (left - SIDE).max(0.0);
    }
    scroll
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
        if self.screen == Screen::Person
            && let Some(p) = self.person.take()
        {
            self.trail.push(crate::person::Frame::Person(Box::new(p)));
        }
        let mut title = Title::new(item);
        let (srv, data, net, id) = (
            self.srv.clone(),
            self.data.clone(),
            title.net.clone(),
            title.item.id.clone(),
        );
        title
            .tasks
            .push(glib::MainContext::default().spawn_local(async move {
                match srv
                    .client
                    .item_detail(&srv.address, &srv.token, &srv.user_id, &id)
                    .await
                {
                    Ok((_, people)) => net.borrow_mut().people = Some(order_cast(people)),
                    Err(jellybean::jellyfin::Error::Unauthorized) => {
                        data.borrow_mut().session_ended = true;
                    }
                    Err(_) => net.borrow_mut().people = Some(Vec::new()),
                }
            }));
        if title.is_series() {
            let (srv, net, id) = (self.srv.clone(), title.net.clone(), title.item.id.clone());
            title
                .tasks
                .push(glib::MainContext::default().spawn_local(async move {
                    let r = srv
                        .client
                        .seasons(&srv.address, &srv.token, &srv.user_id, &id)
                        .await;
                    let mut list = r.unwrap_or_default();
                    for it in &mut list {
                        it.series_id.get_or_insert_with(|| id.clone());
                    }
                    net.borrow_mut().seasons = Some(list);
                }));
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
        if let Some(people) = net.people.take() {
            title.people = people;
            self.dirty = true;
        }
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
            (None, _) if t.cast.is_some() => format!("title cast {}", t.cast.unwrap_or(0)),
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
        let (n_cast, n_btn) = (title.people.len(), button_labels(&title.item).len());
        let at_bottom = series || title.focus + 1 >= n_btn;
        match a {
            Action::Move(Dir::Up) if title.cast.is_some() => title.cast = None,
            Action::Move(d @ (Dir::Left | Dir::Right)) if title.cast.is_some() => {
                let cur = title.cast.unwrap_or(0);
                let next = if d == Dir::Left {
                    cur.saturating_sub(1)
                } else {
                    (cur + 1).min(n_cast - 1)
                };
                title.cast = Some(next);
                title.cast_at = next;
                let left = SIDE + ROOM + next as f32 * CAST_W;
                title.cast_scroll = reveal(title.cast_scroll, left, left + CAST_W, w);
            }
            Action::Move(Dir::Down) if title.cast.is_none() && n_cast > 0 && at_bottom => {
                if !series || title.seasons.is_some() {
                    title.cast = Some(title.cast_at.min(n_cast - 1));
                }
            }
            Action::Accept if title.cast.is_some() => {
                let who = title.people[title.cast.unwrap_or(0)].clone();
                self.open_person(who);
            }
            Action::Move(Dir::Up) if !series => title.focus = title.focus.saturating_sub(1),
            Action::Move(Dir::Down) if !series => {
                title.focus = (title.focus + 1).min(n_btn - 1);
            }
            Action::Move(d @ (Dir::Left | Dir::Right)) if series => {
                let n = title.seasons.as_ref().map_or(0, Vec::len);
                if n > 0 {
                    title.focus = if d == Dir::Left {
                        title.focus.saturating_sub(1)
                    } else {
                        (title.focus + 1).min(n - 1)
                    };
                    let left = SIDE + ROOM + title.focus as f32 * CELL_W;
                    title.scroll = reveal(title.scroll, left, left + CELL_W, w);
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
                match self.trail.pop() {
                    Some(f) => self.restore(f),
                    None => {
                        self.screen = if self.lib.is_some() {
                            Screen::Library
                        } else {
                            Screen::Home
                        };
                    }
                }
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

    /// Where each part of the page sits, in design px (`LOOK-15`, `GL-101`).
    fn title_layout(&self, t: &mut Text, s: f32, w: f32, item: &Item, series: bool) -> Lay {
        let has_backdrop = item.backdrop_id.is_some() && item.backdrop_tag.is_some();
        let poster_mode = !has_backdrop && item.poster_tag.is_some();
        let lead = SIDE + ROOM;
        let x0 = if poster_mode {
            lead + POSTER.0 + 32.0
        } else {
            lead
        };
        let tw = if poster_mode { w - x0 - 48.0 } else { w * 0.55 };
        let mut y = 36.0;
        let eb = eyebrow(item);
        let y_eb = y;
        if !eb.is_empty() {
            y += LINE + 4.0;
        }
        let head = t.shape(&item.name, 56.0 * s, 800, Some(tw * s), 2);
        let y_head = y;
        y += head.height / s + 8.0;
        let y_chips = y;
        y += 36.0 + 16.0;
        let y_over = y;
        let over = (!item.overview.is_empty()).then(|| {
            let lines = if series { 3 } else { 4 };
            t.shape_block(
                &item.overview,
                BODY * s,
                400,
                Some(tw * s),
                lines,
                crate::text::Flow::Paragraphs,
            )
        });
        if let Some(sh) = &over {
            y += sh.height / s + 24.0;
        }
        let (y_body, body_h) = if series {
            let y = y.max(if poster_mode {
                36.0 + POSTER.1 + 16.0
            } else {
                0.0
            });
            (y, 44.0 + GRID_POSTER.1 + 58.0)
        } else {
            (y, button_labels(item).len() as f32 * (BUTTON_H + 12.0))
        };
        Lay {
            poster_mode,
            x0,
            tw,
            eb,
            y_eb,
            head,
            y_head,
            y_chips,
            y_over,
            over,
            y_body,
            cast_y: (y_body + body_h + 8.0).max(if poster_mode {
                36.0 + POSTER.1 + 24.0
            } else {
                0.0
            }),
        }
    }

    pub fn draw_title(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32) {
        let Some(title) = &self.title else { return };
        let item = title.item.clone();
        let (focus, menu, error, scroll) =
            (title.focus, title.menu, title.error.clone(), title.scroll);
        let seasons = title.seasons.clone();
        let (people, cast, cast_scroll) = (title.people.clone(), title.cast, title.cast_scroll);
        let series = title.is_series();
        let lay = self.title_layout(t, s, w, &item, series);
        let lead = SIDE + ROOM;
        let page_h = if people.is_empty() {
            0.0
        } else {
            lay.cast_y + CAST_ROW_H
        };
        let want = if cast.is_some() {
            (page_h + 8.0 - h).max(0.0)
        } else {
            0.0
        };
        let vs = crate::anim::follow(K_TITLE_Y, want);
        g.push_xf(1.0, 0.0, -vs * s);
        let has_backdrop = item.backdrop_id.is_some() && item.backdrop_tag.is_some();
        let poster_mode = lay.poster_mode;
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
        let _ = has_backdrop;
        if poster_mode {
            let r = Rect::new(lead * s, 36.0 * s, POSTER.0 * s, POSTER.1 * s);
            let req = self.poster_req(&item, POSTER.0, Kind::Poster);
            match req.and_then(|q| self.images.get(&q)) {
                Some(got) => g.image(r, RADIUS * s, got.tex, got.size, 1.0),
                None => g.rrect(r, RADIUS * s, SURFACE0, None),
            }
        }
        let (x0, tw) = (lay.x0, lay.tw);
        if !lay.eb.is_empty() {
            let sh = t.shape(&lay.eb, BODY * s, 700, Some(tw * s), 1);
            t.draw(g, &sh, x0 * s, lay.y_eb * s, SUBTEXT0);
        }
        t.draw(g, &lay.head, x0 * s, lay.y_head * s, TEXT);
        let mut cx = x0;
        for c in chips(&item) {
            let sh = t.shape(&c, BODY * s, 700, None, 1);
            let cw = sh.width / s + 32.0;
            let r = Rect::new(cx * s, lay.y_chips * s, cw * s, 36.0 * s);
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
        if let Some(sh) = &lay.over {
            t.draw(g, sh, x0 * s, lay.y_over * s, TEXT);
        }
        let on_row = menu.is_none() && cast.is_none();
        if series {
            let seasons_focus = if cast.is_some() { usize::MAX } else { focus };
            self.draw_seasons(
                g,
                t,
                s,
                w,
                lay.y_body,
                seasons.as_deref(),
                seasons_focus,
                scroll,
            );
        } else {
            let mut y = lay.y_body;
            for (i, label) in button_labels(&item).iter().enumerate() {
                let sh = t.shape(label, BODY * s, 700, None, 1);
                let bw = (sh.width / s + 80.0).max(260.0);
                let r = Rect::new(x0 * s, y * s, bw * s, BUTTON_H * s);
                Self::button(g, t, s, r, label, i == 0, on_row && focus == i);
                y += BUTTON_H + 12.0;
            }
        }
        if !people.is_empty() {
            self.draw_cast(
                g,
                t,
                s,
                w,
                lay.cast_y,
                &people,
                cast.filter(|_| menu.is_none()),
                cast_scroll,
            );
        }
        g.pop_xf();
        if let Some(e) = error {
            let sh = t.shape(&e, BODY * s, 700, Some((w - 2.0 * lead) * s), 2);
            t.draw(g, &sh, lead * s, (h - 64.0) * s, RED);
        }
        if let Some(m) = menu {
            let rows = menu_rows(&item);
            listcard::draw(g, t, s, (w, h), "Options", &rows, m, false);
        }
    }

    /// The `Cast & Crew` row (`GL-101`): a round photo, the name and the role, scrolled sideways;
    /// the focused card and its outline are drawn last (`GL-10`).
    #[allow(clippy::too_many_arguments)]
    fn draw_cast(
        &mut self,
        g: &mut Gfx,
        t: &mut Text,
        s: f32,
        w: f32,
        y: f32,
        people: &[Person],
        focus: Option<usize>,
        scroll: f32,
    ) {
        let hd = t.shape("Cast & Crew", ROW_TITLE * s, 800, None, 1);
        t.draw(g, &hd, (SIDE + ROOM) * s, (y + 4.0) * s, TEXT);
        let cy = y + 44.0 + ROOM;
        let scroll_a = crate::anim::follow(K_CAST_X, scroll);
        g.push_clip(Rect::new(
            0.0,
            (cy - ROOM - 8.0) * s,
            w * s,
            (PHOTO + 2.0 * LINE + 8.0 + 2.0 * ROOM + 8.0) * s,
        ));
        for (i, p) in people.iter().enumerate() {
            let x = SIDE + ROOM + i as f32 * CAST_W - scroll + (scroll - scroll_a);
            if x > w || x + CAST_W < 0.0 || focus == Some(i) {
                continue;
            }
            self.cast_card(g, t, s, p, x, cy);
        }
        if let Some(i) = focus
            && let Some(p) = people.get(i)
        {
            let x = SIDE + ROOM + i as f32 * CAST_W - scroll + (scroll - scroll_a);
            let k = self.focus_scale();
            g.push_scale_about(
                k,
                (x + CAST_CARD_W / 2.0) * s,
                (cy + (PHOTO + 8.0 + 2.0 * LINE) / 2.0) * s,
            );
            let r = Rect::new(
                (x + (CAST_CARD_W - PHOTO) / 2.0) * s,
                cy * s,
                PHOTO * s,
                PHOTO * s,
            );
            let r = crate::anim::ring(0x8_0000 + i as u64, r);
            g.glow(
                r.inflate(OUTLINE_GAP * s),
                PHOTO / 2.0 * s,
                GLOW * s,
                alpha(MAUVE, 0.5),
            );
            self.cast_card(g, t, s, p, x, cy);
            Self::ring(g, s, r, PHOTO / 2.0);
            g.pop_xf();
        }
        g.pop_clip();
    }

    fn cast_card(&mut self, g: &mut Gfx, t: &mut Text, s: f32, p: &Person, x: f32, y: f32) {
        let r = Rect::new(
            (x + (CAST_CARD_W - PHOTO) / 2.0) * s,
            y * s,
            PHOTO * s,
            PHOTO * s,
        );
        let radius = PHOTO / 2.0 * s;
        self.person_photo(
            g,
            t,
            s,
            &p.name,
            &p.id,
            p.image_tag.as_deref(),
            r,
            radius,
            56.0,
        );
        let name = t.shape(&p.name, BODY * s, 700, Some(CAST_CARD_W * s), 1);
        let cx = (x + CAST_CARD_W / 2.0) * s;
        let ny = r.bottom() + 8.0 * s;
        t.draw(g, &name, cx - name.width / 2.0, ny, TEXT);
        let cap = p.caption();
        if !cap.is_empty() {
            let sh = t.shape(&cap, BODY * s, 400, Some(CAST_CARD_W * s), 1);
            t.draw(g, &sh, cx - sh.width / 2.0, ny + LINE * s, SUBTEXT0);
        }
    }

    /// A person's photo in `r`, or a `surface0` shape with the first letter of the name.
    #[allow(clippy::too_many_arguments)]
    pub fn person_photo(
        &mut self,
        g: &mut Gfx,
        t: &mut Text,
        s: f32,
        name: &str,
        id: &str,
        tag: Option<&str>,
        r: Rect,
        radius: f32,
        letter_px: f32,
    ) {
        let req = tag.map(|tag| Req {
            backdrop: false,
            id: id.to_owned(),
            tag: tag.to_owned(),
            width: imagecache::width_for(f64::from(r.w / s), f64::from(s), 200, 600),
        });
        let got = req.as_ref().and_then(|q| self.images.get(q));
        match got {
            Some(got) => {
                if got.fade < 1.0 {
                    g.rrect(r, radius, MANTLE, None);
                }
                g.image(r, radius, got.tex, got.size, got.fade);
            }
            None => {
                g.rrect(r, radius, MANTLE, None);
                if req.is_none() || req.as_ref().is_some_and(|q| self.images.failed(q)) {
                    g.rrect(r, radius, SURFACE0, None);
                    let letter = name
                        .chars()
                        .next()
                        .unwrap_or('?')
                        .to_uppercase()
                        .to_string();
                    let sh = t.shape(&letter, letter_px * s, 800, None, 1);
                    t.draw(
                        g,
                        &sh,
                        r.cx() - sh.width / 2.0,
                        r.cy() - sh.height / 2.0,
                        SUBTEXT0,
                    );
                } else {
                    g.rrect(r, radius, alpha(SURFACE0, 0.55), None);
                }
            }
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
