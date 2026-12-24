//! The title page and the series page (`GL-40` to `GL-42`): state, keys and drawing. A movie
//! or an episode has `Play` (or `Resume from ...`); a series has a row of seasons.

use crate::app::{App, CELL_W, Kind, SIDE, Screen, fmt_time};
use crate::episode_list;
use crate::gfx::{Gfx, Rect};
use crate::images::Req;
use crate::input::Action;
use crate::listcard::{self, Row};
use crate::nav::Dir;
use crate::person::Frame;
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
/// The extra scrim under the text column of a title page (`GL-110`): this much of `base`, flat
/// from the left edge to the end of the text column, then faded out over `TEXT_SCRIM_FADE`.
const TEXT_SCRIM: f32 = 0.75;
const TEXT_SCRIM_FADE: f32 = 120.0;

/// How dark the backdrop is at `x` (logical px) of a page `w` wide, with the text column ending
/// at `col_end`: the left-to-right gradient (0.94 down to 0.2) and the text scrim stacked.
#[cfg(test)]
fn backdrop_dark_at(x: f32, w: f32, col_end: f32) -> f32 {
    let base = 0.94 + (0.2 - 0.94) * (x / w).clamp(0.0, 1.0);
    let extra = if x <= col_end {
        TEXT_SCRIM
    } else {
        TEXT_SCRIM * (1.0 - ((x - col_end) / TEXT_SCRIM_FADE).clamp(0.0, 1.0))
    };
    1.0 - (1.0 - base) * (1.0 - extra)
}
const BUTTON_H: f32 = 56.0;
const RESUME_MIN_SECONDS: f64 = 10.0;
/// The cast row (`GL-101`), design px.
const PHOTO: f32 = 128.0;
const CAST_CARD_W: f32 = 144.0;
pub const CAST_W: f32 = CAST_CARD_W + 16.0;
const CAST_ROW_H: f32 = 44.0 + ROOM + PHOTO + 8.0 + 2.0 * LINE + ROOM;
const K_TITLE_Y: u32 = crate::app::K_LIST_Y + 6;
const K_CAST_X: u32 = crate::app::K_LIST_Y + 7;
const K_SIM_X: u32 = crate::app::K_LIST_Y + 9;
/// The `More Like This` row (`GL-107`), design px: heading, a card, the text under it, room for the focus scale.
const SIM_ROW_H: f32 = 44.0 + ROOM + GRID_POSTER.1 + 8.0 + 2.0 * LINE + ROOM;

use crate::gfx::Color;

#[derive(Default)]
pub struct Net {
    item: Option<Item>,
    seasons: Option<Vec<Item>>,
    episodes: Option<Vec<Item>>,
    people: Option<Vec<Person>>,
    similar: Option<Vec<Item>>,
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
    y_row: f32,
    row_h: f32,
    cast_y: f32,
    sim_y: f32,
}

pub struct Title {
    pub item: Item,
    pub seasons: Option<Vec<Item>>,
    /// All the series' episodes, in order across seasons (`GL-46`).
    pub episodes: Option<Vec<Item>>,
    /// The focused button.
    pub focus: usize,
    /// `Some(i)` while the seasons or episodes row has the focus, `i` the season or episode.
    pub body: Option<usize>,
    pub body_at: usize,
    vwant: std::cell::Cell<f32>,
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
    /// The `More Like This` row, cleaned (`GL-106`).
    pub similar: Vec<Item>,
    /// `Some(card)` while that row has the focus (`GL-108`).
    pub sim: Option<usize>,
    pub sim_at: usize,
    sim_scroll: f32,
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
            episodes: None,
            focus: 0,
            body: None,
            body_at: 0,
            vwant: std::cell::Cell::new(0.0),
            menu: None,
            error: None,
            scroll: 0.0,
            people: Vec::new(),
            cast: None,
            cast_at: 0,
            cast_scroll: 0.0,
            similar: Vec::new(),
            sim: None,
            sim_at: 0,
            sim_scroll: 0.0,
            net: Rc::default(),
            tasks: Vec::new(),
        }
    }

    pub fn is_series(&self) -> bool {
        self.item.kind == "Series"
    }

    /// The first read of the episodes, tracked so the page drops it with itself.
    fn fetch_episodes(&mut self, srv: &Rc<crate::app::Srv>) {
        let (srv, net, id) = (srv.clone(), self.net.clone(), self.item.id.clone());
        self.tasks
            .push(glib::MainContext::default().spawn_local(async move {
                let r = srv
                    .client
                    .episodes(&srv.address, &srv.token, &srv.user_id, &id, None)
                    .await;
                net.borrow_mut().episodes = Some(r.unwrap_or_default());
            }));
    }

    /// A later read, after the reports of the player reached the server; a failure keeps the
    /// list on the page.
    fn fetch_episodes_untracked(
        &self,
        srv: &Rc<crate::app::Srv>,
        pending: Rc<std::cell::Cell<u32>>,
    ) {
        let (srv, net, id) = (srv.clone(), self.net.clone(), self.item.id.clone());
        glib::MainContext::default().spawn_local(async move {
            for _ in 0..40 {
                if pending.get() == 0 {
                    break;
                }
                glib::timeout_future(Duration::from_millis(50)).await;
            }
            if let Ok(list) = srv
                .client
                .episodes(&srv.address, &srv.token, &srv.user_id, &id, None)
                .await
            {
                net.borrow_mut().episodes = Some(list);
            }
        });
    }

    /// Both lists of a series are here.
    fn loaded(&self) -> bool {
        self.seasons.is_some() && self.episodes.is_some()
    }

    /// What the row under the buttons holds (`GL-46`).
    pub fn body_kind(&self) -> Body {
        if !self.is_series() {
            return Body::None;
        }
        let (Some(seasons), Some(eps)) = (&self.seasons, &self.episodes) else {
            return Body::Loading;
        };
        if seasons.len() > 1 {
            Body::Seasons(seasons.len())
        } else if !eps.is_empty() {
            Body::Episodes(eps.len())
        } else {
            Body::Empty
        }
    }

    pub fn body_len(&self) -> usize {
        match self.body_kind() {
            Body::Seasons(n) | Body::Episodes(n) => n,
            _ => 0,
        }
    }

    /// The episode the primary button plays, on a series page.
    pub fn next_up(&self) -> Option<&Item> {
        let eps = self.episodes.as_ref()?;
        next_up(eps).and_then(|i| eps.get(i))
    }

    /// The labels of the buttons: the item's own, or those of the next-up episode.
    pub fn buttons(&self) -> Vec<String> {
        if self.is_series() {
            self.next_up().map(series_labels).unwrap_or_default()
        } else {
            button_labels(&self.item)
        }
    }

    /// The item `accept` on a button plays.
    fn playable(&self) -> Option<Item> {
        let it = if self.is_series() {
            self.next_up()?
        } else {
            &self.item
        };
        Some(play_item(it, self.focus == 1))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Body {
    None,
    Loading,
    Seasons(usize),
    Episodes(usize),
    Empty,
}

/// Where a series goes on: the first episode in progress, else the one after the last
/// watched, else the first; specials only when there is nothing else (`GL-46`).
pub fn next_up(eps: &[Item]) -> Option<usize> {
    let regular: Vec<usize> = (0..eps.len())
        .filter(|i| eps[*i].season != Some(0))
        .collect();
    let pool: Vec<usize> = if regular.is_empty() {
        (0..eps.len()).collect()
    } else {
        regular
    };
    if let Some(i) = pool
        .iter()
        .find(|i| eps[**i].position_ticks > 0 && !eps[**i].played)
    {
        return Some(*i);
    }
    match pool.iter().rposition(|i| eps[*i].played) {
        Some(k) => Some(*pool.get(k + 1).unwrap_or(&pool[0])),
        None => pool.first().copied(),
    }
}

/// `Play S1 E2`, or `Resume S1 E2 from 0:12:03` and `Play from the start` (`GL-46`).
pub fn series_labels(ep: &Item) -> Vec<String> {
    let which = match (ep.season, ep.episode) {
        (Some(s), Some(e)) => format!(" S{s} E{e}"),
        _ => String::new(),
    };
    let r = resume_seconds(ep);
    if r > 0.0 {
        vec![
            format!("Resume{which} from {}", fmt_time(r)),
            "Play from the start".to_owned(),
        ]
    } else {
        vec![format!("Play{which}")]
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

#[derive(Clone, Copy, PartialEq, Debug)]
enum MenuAct {
    GoSeries,
    Played,
    Cancel,
}

/// The options of a page: an episode links up to its series (`GL-47`), then the watched
/// state (`GL-41`).
fn menu_acts(item: &Item) -> Vec<MenuAct> {
    let mut v = Vec::new();
    if item.kind == "Episode" && item.series_id.is_some() {
        v.push(MenuAct::GoSeries);
    }
    v.push(MenuAct::Played);
    v.push(MenuAct::Cancel);
    v
}

fn menu_rows(item: &Item) -> Vec<Row> {
    menu_acts(item)
        .into_iter()
        .map(|a| {
            Row::choice(
                match a {
                    MenuAct::GoSeries => "Go to series",
                    MenuAct::Played if item.played => "Mark as unwatched",
                    MenuAct::Played => "Mark as watched",
                    MenuAct::Cancel => "Cancel",
                },
                false,
            )
        })
        .collect()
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
                    Ok((item, people)) => {
                        let mut n = net.borrow_mut();
                        if item.kind == "Series" {
                            n.item = Some(item);
                        }
                        n.people = Some(order_cast(people));
                    }
                    Err(jellybean::jellyfin::Error::Unauthorized) => {
                        data.borrow_mut().session_ended = true;
                    }
                    Err(_) => net.borrow_mut().people = Some(Vec::new()),
                }
            }));
        if matches!(title.item.kind.as_str(), "Movie" | "Series") {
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
                        .similar(&srv.address, &srv.token, &srv.user_id, &id)
                        .await
                    {
                        Ok(list) => net.borrow_mut().similar = Some(list),
                        Err(jellybean::jellyfin::Error::Unauthorized) => {
                            data.borrow_mut().session_ended = true;
                        }
                        Err(e) => eprintln!(
                            "jellybean-gl: similar titles of {id}: {}",
                            e.describe(&srv.name)
                        ),
                    }
                }));
        }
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
            title.fetch_episodes(&self.srv);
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
        if title.is_series() {
            title.fetch_episodes_untracked(&self.srv, self.pending_reports.clone());
        }
    }

    /// Reads a series' episodes again: after the player, after a change of the watched state,
    /// and on coming back to the page (`GL-46`).
    pub fn refresh_episodes(&mut self) {
        if let Some(t) = &self.title
            && t.is_series()
        {
            t.fetch_episodes_untracked(&self.srv, self.pending_reports.clone());
        }
    }

    /// Takes what the network left for the page.
    pub fn update_title(&mut self) {
        let Some(title) = &mut self.title else { return };
        let mut net = title.net.borrow_mut();
        let was_loaded = title.loaded();
        if let Some(item) = net.item.take() {
            title.item = item;
            self.dirty = true;
        }
        let mut again = false;
        if let Some(r) = net.played.take() {
            match r {
                Ok(played) => {
                    title.item.played = played;
                    if played {
                        title.item.position_ticks = 0;
                    }
                    title.error = None;
                    again = title.is_series();
                }
                Err(e) => title.error = Some(e),
            }
            self.dirty = true;
        }
        if let Some(list) = net.seasons.take() {
            title.seasons = Some(list);
            self.dirty = true;
        }
        if let Some(list) = net.episodes.take() {
            title.episodes = Some(list);
            self.dirty = true;
        }
        if let Some(people) = net.people.take() {
            title.people = people;
            self.dirty = true;
        }
        if let Some(list) = net.similar.take() {
            title.similar = list;
            self.dirty = true;
        }
        drop(net);
        title.focus = title.focus.min(title.buttons().len().saturating_sub(1));
        let n_body = title.body_len();
        if title.body.is_some() {
            title.body = (n_body > 0).then(|| title.body.unwrap_or(0).min(n_body - 1));
        }
        if title.loaded() && !was_loaded && title.buttons().is_empty() && n_body > 0 {
            title.body = Some(0);
        }
        if again {
            self.refresh_episodes();
        }
    }

    pub fn title_focus_desc(&self) -> String {
        let Some(t) = &self.title else {
            return String::new();
        };
        match (t.menu, t.sim, t.cast, t.body) {
            (Some(m), ..) => format!("title menu {m}"),
            (None, Some(c), ..) => format!("title similar {c}"),
            (None, None, Some(c), _) => format!("title cast {c}"),
            (None, None, None, Some(i)) if matches!(t.body_kind(), Body::Seasons(_)) => {
                format!("title season {i}")
            }
            (None, None, None, Some(i)) => format!("title episode {i}"),
            _ => format!("title button {}", t.focus),
        }
    }

    /// The series page of the episode on screen, over it (`GL-47`); from the series page it
    /// came from, this is `back`.
    fn go_to_series(&mut self) {
        let Some(t) = &self.title else { return };
        let Some(id) = t.item.series_id.clone() else {
            return;
        };
        if matches!(self.trail.last(), Some(Frame::Title(p)) if p.item.id == id) {
            return self.act_title(Action::Back);
        }
        let stub = Item {
            id,
            name: t.item.series_name.clone(),
            kind: "Series".to_owned(),
            is_folder: true,
            ..Item::default()
        };
        self.open_over(stub);
    }

    /// Opens `item`'s page over this one, which `back` brings back.
    fn open_over(&mut self, item: Item) {
        if let Some(t) = self.title.take() {
            self.trail.push(Frame::Title(Box::new(t)));
        }
        self.open_title(item);
    }

    pub fn act_title(&mut self, a: Action) {
        let (w, _) = self.design();
        let Some(title) = &mut self.title else {
            self.screen = Screen::Home;
            return;
        };
        if let Some(m) = title.menu {
            let acts = menu_acts(&title.item);
            match a {
                Action::Move(d @ (Dir::Up | Dir::Down)) => {
                    title.menu = Some(listcard::step(&menu_rows(&title.item), m, d == Dir::Down));
                }
                Action::Accept => {
                    title.menu = None;
                    match acts.get(m) {
                        Some(MenuAct::Played) => {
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
                        Some(MenuAct::GoSeries) => self.go_to_series(),
                        _ => {}
                    }
                }
                Action::Back => title.menu = None,
                Action::Quit => self.quit = true,
                _ => {}
            }
            return;
        }
        let n_cast = title.people.len();
        let n_sim = title.similar.len();
        let n_btn = title.buttons().len();
        let kind = title.body_kind();
        let n_body = title.body_len();
        let series = title.is_series();
        let ready = !series || title.loaded();
        match a {
            Action::Move(Dir::Up) if title.sim.is_some() => {
                title.sim = None;
                if n_cast > 0 {
                    title.cast = Some(title.cast_at.min(n_cast - 1));
                } else if n_body > 0 {
                    title.body = Some(title.body_at.min(n_body - 1));
                }
            }
            Action::Move(d @ (Dir::Left | Dir::Right)) if title.sim.is_some() => {
                let cur = title.sim.unwrap_or(0);
                let next = if d == Dir::Left {
                    cur.saturating_sub(1)
                } else {
                    (cur + 1).min(n_sim - 1)
                };
                title.sim = Some(next);
                title.sim_at = next;
                let left = SIDE + ROOM + next as f32 * CELL_W;
                title.sim_scroll = reveal(title.sim_scroll, left, left + CELL_W, w);
            }
            Action::Move(Dir::Down) if title.sim.is_some() => {}
            Action::Move(Dir::Up) if title.cast.is_some() => {
                title.cast = None;
                if n_body > 0 {
                    title.body = Some(title.body_at.min(n_body - 1));
                }
            }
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
            Action::Move(Dir::Down) if title.cast.is_some() => {
                if n_sim > 0 {
                    title.cast = None;
                    title.sim = Some(title.sim_at.min(n_sim - 1));
                }
            }
            Action::Move(Dir::Up) if title.body.is_some() => {
                let i = title.body.unwrap_or(0);
                if matches!(kind, Body::Episodes(_)) && i > 0 {
                    title.body = Some(i - 1);
                    title.body_at = i - 1;
                } else if n_btn > 0 {
                    title.body = None;
                }
            }
            Action::Move(Dir::Down) if title.body.is_some() => {
                let i = title.body.unwrap_or(0);
                if matches!(kind, Body::Episodes(_)) && i + 1 < n_body {
                    title.body = Some(i + 1);
                    title.body_at = i + 1;
                } else if n_cast > 0 {
                    title.body = None;
                    title.cast = Some(title.cast_at.min(n_cast - 1));
                } else if n_sim > 0 {
                    title.body = None;
                    title.sim = Some(title.sim_at.min(n_sim - 1));
                }
            }
            Action::Move(d @ (Dir::Left | Dir::Right))
                if title.body.is_some() && matches!(kind, Body::Seasons(_)) =>
            {
                let cur = title.body.unwrap_or(0);
                let next = if d == Dir::Left {
                    cur.saturating_sub(1)
                } else {
                    (cur + 1).min(n_body - 1)
                };
                title.body = Some(next);
                title.body_at = next;
                let left = SIDE + ROOM + next as f32 * CELL_W;
                title.scroll = reveal(title.scroll, left, left + CELL_W, w);
            }
            Action::Move(Dir::Up) => title.focus = title.focus.saturating_sub(1),
            Action::Move(Dir::Down) if ready => {
                if title.focus + 1 < n_btn {
                    title.focus += 1;
                } else if n_body > 0 {
                    title.body = Some(title.body_at.min(n_body - 1));
                } else if n_cast > 0 {
                    title.cast = Some(title.cast_at.min(n_cast - 1));
                } else if n_sim > 0 {
                    title.sim = Some(title.sim_at.min(n_sim - 1));
                }
            }
            Action::Accept if title.sim.is_some() => {
                let it = title.similar[title.sim.unwrap_or(0)].clone();
                if let Some(t) = self.title.take() {
                    self.trail.push(Frame::Title(Box::new(t)));
                }
                self.open_item(it);
            }
            Action::Accept if title.cast.is_some() => {
                let who = title.people[title.cast.unwrap_or(0)].clone();
                self.open_person(who);
            }
            Action::Accept if title.body.is_some() => {
                let i = title.body.unwrap_or(0);
                match kind {
                    Body::Seasons(_) => {
                        if let Some(season) = title.seasons.as_ref().and_then(|l| l.get(i)) {
                            let season = season.clone();
                            self.open_list(season, true);
                        }
                    }
                    _ => {
                        if let Some(ep) = title.episodes.as_ref().and_then(|l| l.get(i)) {
                            let ep = ep.clone();
                            self.open_over(ep);
                        }
                    }
                }
            }
            Action::Accept => {
                if let Some(it) = title.playable() {
                    self.start_play(it);
                }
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
    fn title_layout(&self, t: &mut Text, s: f32, w: f32, title: &Title) -> Lay {
        let item = &title.item;
        let series = title.is_series();
        let n_btn = title.buttons().len();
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
        let y_body = y;
        let floor = if poster_mode {
            36.0 + POSTER.1 + 16.0
        } else {
            0.0
        };
        let btn_end = y_body + n_btn as f32 * (BUTTON_H + 12.0);
        let body_h = match title.body_kind() {
            Body::None => 0.0,
            Body::Seasons(_) => 44.0 + GRID_POSTER.1 + 58.0,
            Body::Episodes(n) => 44.0 + n as f32 * episode_list::FULL.pitch(),
            Body::Loading | Body::Empty => 44.0 + LINE + 8.0,
        };
        let y_row = if series {
            btn_end.max(floor) + 8.0
        } else {
            btn_end
        };
        let cast_y = (y_row + body_h + 8.0).max(if poster_mode {
            36.0 + POSTER.1 + 24.0
        } else {
            0.0
        });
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
            y_row,
            row_h: body_h,
            cast_y,
            sim_y: if title.people.is_empty() {
                cast_y
            } else {
                cast_y + CAST_ROW_H
            },
        }
    }

    pub fn draw_title(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32) {
        let Some(title) = &self.title else { return };
        let item = title.item.clone();
        let (focus, menu, error, scroll) =
            (title.focus, title.menu, title.error.clone(), title.scroll);
        let seasons = title.seasons.clone();
        let episodes = title.episodes.clone();
        let (people, cast, cast_scroll) = (title.people.clone(), title.cast, title.cast_scroll);
        let (similar, sim, sim_scroll) = (title.similar.clone(), title.sim, title.sim_scroll);
        let (body, kind) = (title.body, title.body_kind());
        let buttons = title.buttons();
        let lay = self.title_layout(t, s, w, title);
        let lead = SIDE + ROOM;
        let bottom = if people.is_empty() {
            lay.y_row + lay.row_h
        } else {
            lay.cast_y + CAST_ROW_H
        };
        let prev = title.vwant.get();
        let want = if sim.is_some() {
            (lay.sim_y + SIM_ROW_H + 8.0 - h).max(0.0)
        } else if cast.is_some() {
            (bottom + 8.0 - h).max(0.0)
        } else if let (Some(i), Body::Episodes(_)) = (body, kind) {
            let top = lay.y_row + 44.0 + i as f32 * episode_list::FULL.pitch();
            let bot = top + episode_list::FULL.row_h();
            if bot + 16.0 - prev > h {
                bot + 16.0 - h
            } else if top - 16.0 < prev {
                (top - 16.0).max(0.0)
            } else {
                prev
            }
        } else if body.is_some() {
            (lay.y_row + lay.row_h + 8.0 - h).max(0.0)
        } else {
            0.0
        };
        title.vwant.set(want);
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
            let col_end = (lay.x0 + lay.tw) * s;
            g.gradient(
                Rect::new(0.0, 0.0, col_end, area.h),
                0.0,
                false,
                alpha(BASE, TEXT_SCRIM),
                alpha(BASE, TEXT_SCRIM),
            );
            g.gradient(
                Rect::new(col_end, 0.0, TEXT_SCRIM_FADE * s, area.h),
                0.0,
                false,
                alpha(BASE, TEXT_SCRIM),
                alpha(BASE, 0.0),
            );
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
        let on_row = menu.is_none() && cast.is_none() && sim.is_none() && body.is_none();
        let body = body.filter(|_| menu.is_none() && cast.is_none() && sim.is_none());
        match kind {
            Body::Seasons(_) => self.draw_seasons(
                g,
                t,
                s,
                w,
                lay.y_row,
                seasons.as_deref(),
                body.unwrap_or(usize::MAX),
                scroll,
            ),
            Body::Episodes(_) => self.draw_episodes(
                g,
                t,
                s,
                (w, h, vs),
                lay.y_row,
                episodes.as_deref().unwrap_or(&[]),
                body,
            ),
            Body::Loading => self.draw_row_note(g, t, s, lay.y_row, "Episodes", "Loading"),
            Body::Empty => self.draw_row_note(g, t, s, lay.y_row, "Episodes", "No episodes"),
            Body::None => {}
        }
        let mut y = lay.y_body;
        for (i, label) in buttons.iter().enumerate() {
            let sh = t.shape(label, BODY * s, 700, None, 1);
            let bw = (sh.width / s + 80.0).max(260.0);
            let r = Rect::new(x0 * s, y * s, bw * s, BUTTON_H * s);
            Self::button(g, t, s, r, label, i == 0, on_row && focus == i);
            y += BUTTON_H + 12.0;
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
        if !similar.is_empty() {
            self.draw_similar(
                g,
                t,
                s,
                w,
                lay.sim_y,
                &similar,
                sim.filter(|_| menu.is_none()),
                sim_scroll,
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

    /// The `More Like This` row (`GL-107`): the cards of the library grid, scrolled sideways;
    /// the focused card and its outline are drawn last (`GL-10`, `LOOK-25`).
    #[allow(clippy::too_many_arguments)]
    fn draw_similar(
        &mut self,
        g: &mut Gfx,
        t: &mut Text,
        s: f32,
        w: f32,
        y: f32,
        items: &[Item],
        focus: Option<usize>,
        scroll: f32,
    ) {
        let hd = t.shape("More Like This", ROW_TITLE * s, 800, None, 1);
        t.draw(g, &hd, (SIDE + ROOM) * s, (y + 4.0) * s, TEXT);
        let cy = y + 44.0 + ROOM;
        let scroll_a = crate::anim::follow(K_SIM_X, scroll);
        g.push_clip(Rect::new(
            0.0,
            (cy - ROOM - 8.0) * s,
            w * s,
            (GRID_POSTER.1 + 8.0 + 2.0 * LINE + 2.0 * ROOM + 8.0) * s,
        ));
        let at = |i: usize| SIDE + ROOM + i as f32 * CELL_W - scroll + (scroll - scroll_a);
        for (i, it) in items.iter().enumerate() {
            let x = at(i);
            if x > w || x + CELL_W < 0.0 || focus == Some(i) {
                continue;
            }
            self.card(g, t, s, it, Kind::Poster, x, cy, GRID_POSTER);
        }
        if let Some(i) = focus
            && let Some(it) = items.get(i)
        {
            let x = at(i);
            let (cw, ch) = GRID_POSTER;
            let k = self.focus_scale();
            g.push_scale_about(
                k,
                (x + cw / 2.0) * s,
                (cy + (ch + 8.0 + 2.0 * LINE) / 2.0) * s,
            );
            let p = Rect::new(x * s, cy * s, cw * s, ch * s);
            let p = crate::anim::ring(0xa_0000 + i as u64, p);
            g.glow(
                p.inflate(OUTLINE_GAP * s),
                RADIUS * s,
                GLOW * s,
                alpha(MAUVE, 0.5),
            );
            self.images.urgent = true;
            self.card(g, t, s, it, Kind::Poster, x, cy, GRID_POSTER);
            self.images.urgent = false;
            Self::ring(g, s, p, RADIUS);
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

    fn draw_row_note(&mut self, g: &mut Gfx, t: &mut Text, s: f32, y: f32, head: &str, note: &str) {
        let hd = t.shape(head, ROW_TITLE * s, 800, None, 1);
        t.draw(g, &hd, (SIDE + ROOM) * s, (y + 4.0) * s, TEXT);
        let sh = t.shape(note, BODY * s, 700, None, 1);
        t.draw(
            g,
            &sh,
            (SIDE + ROOM) * s,
            (y + ROW_TITLE * 1.25 + 16.0) * s,
            SUBTEXT0,
        );
    }

    /// The `Episodes` rows of a one-season series page (`GL-46`, `GL-48`).
    #[allow(clippy::too_many_arguments)]
    fn draw_episodes(
        &mut self,
        g: &mut Gfx,
        t: &mut Text,
        s: f32,
        (w, h, vs): (f32, f32, f32),
        y: f32,
        eps: &[Item],
        focus: Option<usize>,
    ) {
        let hd = t.shape("Episodes", ROW_TITLE * s, 800, None, 1);
        t.draw(g, &hd, (SIDE + ROOM) * s, (y + 4.0) * s, TEXT);
        let (x, rw) = (SIDE + ROOM, w - 2.0 * (SIDE + ROOM));
        let pitch = episode_list::FULL.pitch();
        for (i, ep) in eps.iter().enumerate() {
            let ry = y + 44.0 + i as f32 * pitch;
            if ry + pitch < vs - 8.0 || ry > vs + h + 8.0 || focus == Some(i) {
                continue;
            }
            self.episode_row(g, t, s, (x, ry, rw), ep, true, None);
        }
        if let Some(i) = focus
            && let Some(ep) = eps.get(i)
        {
            let ry = y + 44.0 + i as f32 * pitch;
            self.episode_row(g, t, s, (x, ry, rw), ep, true, Some(0x9_0000 + i as u64));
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
    #[test]
    fn text_scrim_covers_the_text_column() {
        // GL-110: under the text, whatever the picture, the backdrop is at least 80 % dark.
        for (x0, tw) in [(48.0_f32, 700.0_f32), (48.0, 1100.0), (96.0, 560.0)] {
            let end = x0 + tw;
            for i in 0..=20 {
                let x = end * (i as f32) / 20.0;
                let d = backdrop_dark_at(x, 1280.0, end);
                assert!(d >= 0.8, "x {x} of {end}: {d}");
            }
        }
        // and it fades out past the column
        assert!(backdrop_dark_at(900.0, 1280.0, 700.0) < backdrop_dark_at(700.0, 1280.0, 700.0));
    }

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
        it.kind = "Episode".into();
        it.series_id = Some("s".into());
        assert_eq!(label(&menu_rows(&it)[0]), "Go to series");
    }

    fn ep(id: &str, season: i64, n: i64) -> Item {
        Item {
            id: id.into(),
            kind: "Episode".into(),
            season: Some(season),
            episode: Some(n),
            series_id: Some("s".into()),
            ..Item::default()
        }
    }

    #[test]
    fn the_next_up_episode_follows_the_rule() {
        let mut eps = vec![ep("a", 1, 1), ep("b", 1, 2), ep("c", 1, 3)];
        assert_eq!(next_up(&eps), Some(0), "nothing watched: the first");
        eps[0].played = true;
        assert_eq!(next_up(&eps), Some(1), "after the last watched");
        eps[2].position_ticks = 5;
        assert_eq!(next_up(&eps), Some(2), "one in progress wins");
        eps[2].position_ticks = 0;
        eps[1].played = true;
        eps[2].played = true;
        assert_eq!(next_up(&eps), Some(0), "all watched: the first");
        assert_eq!(next_up(&[]), None);
        let mut sp = vec![ep("sp", 0, 1), ep("a", 1, 1)];
        assert_eq!(next_up(&sp), Some(1), "specials are skipped");
        sp.remove(1);
        assert_eq!(next_up(&sp), Some(0), "unless they are all there is");
    }

    #[test]
    fn the_series_buttons_name_the_episode() {
        let mut e = ep("a", 1, 2);
        assert_eq!(series_labels(&e), ["Play S1 E2"]);
        e.position_ticks = 3723 * 10_000_000;
        assert_eq!(
            series_labels(&e),
            ["Resume S1 E2 from 1:02:03", "Play from the start"]
        );
    }

    #[test]
    fn the_row_under_the_buttons_follows_the_lists() {
        let mut t = Title::new(Item {
            kind: "Series".into(),
            ..Item::default()
        });
        assert_eq!(t.body_kind(), Body::Loading);
        t.seasons = Some(vec![ep("s1", 1, 0)]);
        t.episodes = Some(vec![ep("a", 1, 1), ep("b", 1, 2)]);
        assert_eq!(t.body_kind(), Body::Episodes(2), "one season: its episodes");
        t.seasons = Some(vec![ep("s0", 0, 0), ep("s1", 1, 0)]);
        assert_eq!(t.body_kind(), Body::Seasons(2));
        t.seasons = Some(Vec::new());
        t.episodes = Some(Vec::new());
        assert_eq!(t.body_kind(), Body::Empty);
        assert_eq!(
            (t.body_len(), t.buttons().len()),
            (0, 0),
            "no row, no button"
        );
        assert_eq!(Title::new(movie()).body_kind(), Body::None);
    }

    #[test]
    fn an_episode_links_up_to_its_series() {
        let e = ep("a", 1, 1);
        assert_eq!(
            menu_acts(&e),
            [MenuAct::GoSeries, MenuAct::Played, MenuAct::Cancel]
        );
        let mut orphan = e.clone();
        orphan.series_id = None;
        assert_eq!(menu_acts(&orphan), [MenuAct::Played, MenuAct::Cancel]);
        assert_eq!(menu_acts(&movie()), [MenuAct::Played, MenuAct::Cancel]);
    }

    #[test]
    fn dropping_a_page_aborts_its_similar_request() {
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| {
            let done = Rc::new(std::cell::Cell::new(false));
            let mut t = Title::new(movie());
            let d = done.clone();
            t.tasks.push(ctx.spawn_local(async move {
                glib::timeout_future(Duration::from_millis(50)).await;
                d.set(true);
            }));
            drop(t);
            let end = Instant::now() + Duration::from_millis(200);
            while Instant::now() < end {
                ctx.iteration(false);
            }
            assert!(!done.get(), "the aborted task never ran on");
        })
        .unwrap();
    }
}
