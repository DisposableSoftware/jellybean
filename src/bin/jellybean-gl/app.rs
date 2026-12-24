//! The screens (`GL-8`, `GL-9`, `GL-10`, `GL-11`): state, focus, layout and the scene.
//! Layout is in design px (720p, `LOOK-10`); the draw code multiplies by the UI scale.

use crate::anim;
use crate::gfx::{Gfx, Rect};
use crate::hud::Hud;
use crate::images::{Images, Req};
use crate::input::Action;
use crate::nav::{self, Dir};
use crate::player::Player;
use crate::text::Text;
use crate::theme::*;
use gtk::glib;
use jellybean::imagecache;
use jellybean::jellyfin::{
    Client, Error, Filter, Item, LibraryQuery, PlaybackRequest, ReportKind, Sort,
};
use jellybean::perf;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub struct Srv {
    pub name: String,
    pub client: Rc<Client>,
    pub address: String,
    pub token: String,
    pub user_id: String,
}

/// What the network tasks leave for the main loop.
#[derive(Default)]
pub struct Data {
    pub views: Option<Vec<Item>>,
    pub resume: Option<Vec<Item>>,
    pub next_up: Option<Vec<Item>>,
    pub latest: Option<Vec<Item>>,
    /// The first thing that went wrong loading home, as a line to show (`GL-14`).
    pub home_error: Option<String>,
    pub lib_items: Vec<Option<Item>>,
    pub lib_total: Option<u64>,
    pub lib_requested: HashSet<u64>,
    pub lib_gen: u32,
    pub play: Option<Result<jellybean::jellyfin::PlayInfo, String>>,
    /// A `401`: the token is dropped and sign-in opens (`GL-55`).
    pub session_ended: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Landscape,
    Poster,
}

pub struct Row {
    pub title: &'static str,
    pub kind: Kind,
    pub items: Vec<Item>,
}

// Keys of the scrollers of `anim::follow`.
pub const K_HOME_Y: u32 = 1;
pub const K_HOME_X: u32 = 16;
pub const K_LIB_Y: u32 = 64;
pub const K_LIST_Y: u32 = 200;

// Design px of the home screen.
pub const SIDE: f32 = 32.0;
pub const HERO_H: f32 = 280.0;
const CARD_GAP: f32 = 16.0;
const ROW_HEAD: f32 = 44.0;
const TEXT_H: f32 = 58.0;
const ROW_GAP: f32 = 24.0;

pub fn card_size(kind: Kind) -> (f32, f32) {
    match kind {
        Kind::Landscape => THUMB,
        Kind::Poster => POSTER,
    }
}

pub fn row_height(kind: Kind) -> f32 {
    ROW_HEAD + card_size(kind).1 + TEXT_H + ROOM + ROW_GAP
}

// The library screen.
pub const HEAD_H: f32 = 72.0;
pub const CELL_W: f32 = GRID_POSTER.0 + 2.0 * GRID_MARGIN.0;
pub const CELL_H: f32 = GRID_POSTER.1 + TEXT_H + 2.0 * GRID_MARGIN.1;
pub const LIB_PAGE: u64 = jellybean::jellyfin::LIBRARY_PAGE;

pub fn grid_cols(width: f32) -> usize {
    (((width - 4.0 * ROOM) / CELL_W).floor() as usize).max(1)
}

pub fn grid_view_rows(height: f32) -> usize {
    (((height - HEAD_H - 8.0) / CELL_H).floor() as usize).max(1)
}

/// The top row of the view after focus moves to `row`: whole rows only (`BRW-17`).
pub fn snap_top(top: usize, row: usize, visible: usize) -> usize {
    if row < top {
        row
    } else if row >= top + visible {
        row + 1 - visible
    } else {
        top
    }
}

/// Grid focus moves by index: the same answers as `nav::step` over the real layout, without
/// walking every card of a long library. `None` is up out of the first row.
pub fn grid_step(i: usize, total: usize, cols: usize, dir: Dir) -> Option<usize> {
    let (row, col) = (i / cols, i % cols);
    Some(match dir {
        Dir::Left => {
            if col > 0 {
                i - 1
            } else {
                i
            }
        }
        Dir::Right => {
            if col + 1 < cols && i + 1 < total {
                i + 1
            } else {
                i
            }
        }
        Dir::Up => {
            if row == 0 {
                return None;
            }
            i - cols
        }
        Dir::Down => {
            if i + cols < total {
                i + cols
            } else if (row + 1) * cols < total {
                total - 1
            } else {
                i
            }
        }
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Screen {
    Home,
    Library,
    Player,
    Title,
    Person,
}

pub struct Lib {
    pub view: Item,
    pub q: LibraryQuery,
    /// `Some(button)` while the bar has the focus, else the card.
    pub bar: Option<usize>,
    pub card: usize,
    pub top: usize,
    /// A list that is fetched whole (a series' episodes): no paging, no sort bar.
    pub fixed: bool,
    /// The screen this one was opened from, for `back`.
    pub parent: Option<Box<Lib>>,
    /// The series page this list was opened from, for `back` (`GL-42`).
    pub back_to: Option<Box<crate::title::Title>>,
}

pub struct Home {
    pub rows: Vec<Row>,
    pub row: usize,
    pub col: usize,
    pub rscroll: Vec<f32>,
}

pub struct App {
    pub srv: Rc<Srv>,
    pub data: Rc<RefCell<Data>>,
    pub home: Option<Home>,
    pub lib: Option<Lib>,
    pub screen: Screen,
    pub player: Option<Player>,
    pub title: Option<crate::title::Title>,
    pub person: Option<crate::person::PersonPage>,
    /// The pages under the one on screen: a title or person page that `back` returns to (`GL-103`).
    pub trail: Vec<crate::person::Frame>,
    pub steps: crate::episodes::Steps,
    pub images: Images,
    pub focus_since: Instant,
    pub width: i32,
    pub height: i32,
    pub dirty: bool,
    pub quit: bool,
    pub home_content_marked: bool,
    pub hero_key: String,
    pub hero_since: Instant,
    pub hero_prev: Option<Req>,
    pub hero_cur: Option<Req>,
    pub ep_hero: crate::episode_list::EpHero,
    pub want_play: Option<Item>,
    pub bar_rects: Vec<Rect>,
    pub status: String,
    /// The quit card: `Some(0)` Stay, `Some(1)` Quit (`GL-15`).
    pub quit_card: Option<usize>,
    pub hud: Hud,
    /// A screen on top of home that takes text: search, add server, sign-in (`GL-50` to `GL-55`).
    pub page: Option<Box<dyn crate::screens::Page>>,
    pub shared: Option<Rc<crate::screens::Shared>>,
    pub pending_reports: Rc<std::cell::Cell<u32>>,
    pub upd: crate::update::Update,
    pub shell: crate::screens::Shell,
}

/// The quit card after `a` (`GL-15`): its new state, and whether the app quits.
pub fn quit_card_step(focus: usize, a: Action) -> (Option<usize>, bool) {
    match a {
        Action::Move(Dir::Left) => (Some(0), false),
        Action::Move(Dir::Right) => (Some(1), false),
        Action::Accept if focus == 1 => (None, true),
        Action::Accept | Action::Back => (None, false),
        Action::Quit => (None, true),
        _ => (Some(focus), false),
    }
}

/// The line shown when home cannot load (`GL-14`).
pub fn home_error_line(e: &jellybean::jellyfin::Error, who: &str) -> String {
    e.describe(who)
}

/// The first card of the Libraries row (`GL-52`).
fn search_card() -> Item {
    Item {
        id: "search".into(),
        name: "Search".into(),
        kind: "Search".into(),
        ..Item::default()
    }
}

fn q_labels(q: &LibraryQuery) -> [String; 3] {
    let order = match (q.sort, q.descending) {
        (Sort::Name, false) => "A to Z",
        (Sort::Name, true) => "Z to A",
        (_, true) => "Newest first",
        (_, false) => "Oldest first",
    };
    [
        format!("Sort: {}", q.sort.label()),
        format!("Order: {order}"),
        format!("Show: {}", q.filter.label()),
    ]
}

fn next_of<T: Copy + PartialEq>(all: &[T], cur: T) -> T {
    let at = all.iter().position(|v| *v == cur).unwrap_or(0);
    all[(at + 1) % all.len()]
}

pub fn meta_line(item: &Item) -> String {
    if item.is_folder && !matches!(item.kind.as_str(), "Movie" | "Series" | "BoxSet" | "Season")
        || (item.is_folder && item.year.is_none() && item.kind == "Movie")
    {
        return "Library".to_owned();
    }
    let mut parts = Vec::new();
    if item.kind == "Episode" {
        if !item.series_name.is_empty() {
            parts.push(item.series_name.clone());
        }
        if let (Some(s), Some(e)) = (item.season, item.episode) {
            parts.push(format!("S{s} E{e}"));
        }
    }
    if let Some(y) = item.year {
        parts.push(y.to_string());
    }
    if let Some(m) = item.minutes {
        parts.push(if m >= 60 {
            format!("{} h {} min", m / 60, m % 60)
        } else {
            format!("{m} min")
        });
    }
    if !item.rating.is_empty() {
        parts.push(item.rating.clone());
    }
    parts.join("  ·  ")
}

fn sub_line(item: &Item) -> String {
    if item.kind == "Episode" {
        return meta_line(item);
    }
    item.year.map(|y| y.to_string()).unwrap_or_default()
}

pub fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

impl App {
    pub fn new(srv: Srv, width: i32, height: i32, renderer: String) -> Self {
        let app = Self::new_without_fetch(srv, width, height, renderer);
        perf::mark("home_open", "");
        app.upd.start();
        app.fetch_home();
        app
    }

    fn new_without_fetch(srv: Srv, width: i32, height: i32, renderer: String) -> Self {
        let srv = Rc::new(srv);
        let images = Images::new(srv.client.clone(), &srv.address, &srv.token);

        Self {
            srv,
            data: Rc::default(),
            home: None,
            lib: None,
            screen: Screen::Home,
            player: None,
            title: None,
            person: None,
            trail: Vec::new(),
            steps: Default::default(),
            images,
            focus_since: Instant::now(),
            width,
            height,
            dirty: true,
            quit: false,
            home_content_marked: false,
            hero_key: String::new(),
            hero_since: Instant::now(),
            hero_prev: None,
            hero_cur: None,
            ep_hero: Default::default(),
            want_play: None,
            bar_rects: Vec::new(),
            status: String::new(),
            quit_card: None,
            hud: Hud::new(renderer),
            page: None,
            shared: None,
            pending_reports: Rc::default(),
            upd: crate::update::Update::new(),
            shell: crate::screens::Shell::default(),
        }
    }

    /// An app that starts on a page, with no home to load: add server or sign-in (`GL-55`).
    pub fn first_page(
        srv: Srv,
        page: Box<dyn crate::screens::Page>,
        width: i32,
        height: i32,
        renderer: String,
    ) -> Self {
        let mut app = Self::new_without_fetch(srv, width, height, renderer);
        perf::mark("page", &page.desc());
        app.page = Some(page);
        app
    }

    /// Home for a server that was just signed in to; the page and the old home are gone.
    pub fn restart(&mut self, srv: Srv) {
        let mut fresh = App::new(srv, self.width, self.height, String::new());
        std::mem::swap(&mut fresh.hud, &mut self.hud);
        fresh.shared = self.shared.take();
        *self = fresh;
    }

    pub fn scale(&self) -> f32 {
        scale_for(self.height)
    }

    pub fn design(&self) -> (f32, f32) {
        let s = self.scale();
        (self.width as f32 / s, self.height as f32 / s)
    }

    fn fetch_home(&self) {
        let ctx = glib::MainContext::default();
        macro_rules! job {
            ($field:ident, $call:ident) => {{
                let (srv, data) = (self.srv.clone(), self.data.clone());
                ctx.spawn_local(async move {
                    let r = srv
                        .client
                        .$call(&srv.address, &srv.token, &srv.user_id)
                        .await;
                    let mut d = data.borrow_mut();
                    match r {
                        Ok(v) => d.$field = Some(v),
                        Err(Error::Unauthorized) => {
                            d.$field = Some(Vec::new());
                            d.session_ended = true;
                        }
                        Err(e) => {
                            d.$field = Some(Vec::new());
                            perf::mark("home_error", &home_error_line(&e, &srv.name));
                            d.home_error.get_or_insert(home_error_line(&e, &srv.name));
                        }
                    }
                });
            }};
        }
        {
            let (srv, data) = (self.srv.clone(), self.data.clone());
            ctx.spawn_local(async move {
                match srv.client.check_session(&srv.address, &srv.token).await {
                    Ok(()) => {}
                    Err(Error::Unauthorized) => data.borrow_mut().session_ended = true,
                    Err(e) => {
                        let line = home_error_line(&e, &srv.name);
                        perf::mark("home_error", &line);
                        data.borrow_mut().home_error.get_or_insert(line);
                    }
                }
            });
        }
        job!(views, views);
        job!(resume, resume);
        job!(next_up, next_up);
        job!(latest, latest);
    }

    fn fetch_page(&self, view_id: &str, q: LibraryQuery, page: u64) {
        let (srv, data, id) = (self.srv.clone(), self.data.clone(), view_id.to_owned());
        let gen_ = data.borrow().lib_gen;
        data.borrow_mut().lib_requested.insert(page);
        glib::MainContext::default().spawn_local(async move {
            let r = srv
                .client
                .library(
                    &srv.address,
                    &srv.token,
                    &srv.user_id,
                    &id,
                    page * LIB_PAGE,
                    &q,
                )
                .await;
            let mut d = data.borrow_mut();
            if d.lib_gen != gen_ {
                return;
            }
            if let Ok((items, total)) = r {
                if d.lib_items.len() as u64 != total {
                    d.lib_items.resize(total as usize, None);
                }
                d.lib_total = Some(total);
                for (i, it) in items.into_iter().enumerate() {
                    let at = (page * LIB_PAGE) as usize + i;
                    if at < d.lib_items.len() {
                        d.lib_items[at] = Some(it);
                    }
                }
                if page == 0 {
                    perf::mark("library_content", &total.to_string());
                }
            } else {
                d.lib_requested.remove(&page);
            }
        });
    }

    /// Turns what the network brought into rows once, and keeps the library paged in.
    pub fn update(&mut self) {
        if std::mem::take(&mut self.data.borrow_mut().session_ended) {
            crate::screens::session_ended(self);
        }
        self.page_update();
        if self.upd.sync(self.screen == Screen::Player) {
            self.dirty = true;
        }
        self.quit |= self.upd.restart;
        self.update_title();
        self.update_person();
        self.shell_poll();
        if self.home.is_none() {
            let d = self.data.borrow();
            if let (Some(v), Some(r), Some(n), Some(l)) =
                (&d.views, &d.resume, &d.next_up, &d.latest)
            {
                let mut rows = Vec::new();
                let mut libs = v.clone();
                libs.insert(0, search_card());
                for (title, kind, items) in [
                    ("Continue Watching", Kind::Landscape, r),
                    ("Next Up", Kind::Landscape, n),
                    ("Recently Added", Kind::Poster, l),
                    ("Libraries", Kind::Poster, &libs),
                ] {
                    if !items.is_empty() {
                        rows.push(Row {
                            title,
                            kind,
                            items: items.clone(),
                        });
                    }
                }
                let n = rows.len();
                self.home = Some(Home {
                    rows,
                    row: 0,
                    col: 0,
                    rscroll: vec![0.0; n],
                });
                self.dirty = true;
                self.focus_since = Instant::now();
            }
        }
        if let Some(lib) = self.lib.as_ref().filter(|l| !l.fixed) {
            let (w, h) = self.design();
            let cols = grid_cols(w);
            let vis = grid_view_rows(h);
            let total = self.data.borrow().lib_total;
            let first = (lib.top * cols) as u64;
            let last = ((lib.top + vis + 2) * cols) as u64;
            let (first_p, last_p) = (
                first / LIB_PAGE,
                total.map_or(0, |t| (last.min(t.max(1)) - 1) / LIB_PAGE),
            );
            let (id, q) = (lib.view.id.clone(), lib.q);
            for p in first_p..=last_p.max(first_p) {
                let need = {
                    let d = self.data.borrow();
                    !d.lib_requested.contains(&p)
                };
                if need {
                    self.fetch_page(&id, q, p);
                }
            }
        }
        if let Some(item) = self.want_play.take() {
            let (srv, data) = (self.srv.clone(), self.data.clone());
            data.borrow_mut().play = None;
            glib::MainContext::default().spawn_local(async move {
                let req = PlaybackRequest {
                    start_ticks: item.position_ticks,
                    max_bitrate: crate::screens::settings::max_bitrate_bps(),
                    ..PlaybackRequest::default()
                };
                let r = crate::playinfo::ask(&srv, &item.id, req, false).await;
                data.borrow_mut().play = Some(r.map_err(|e| e.describe("the server")));
            });
        }
    }

    fn open_library(&mut self, view: Item) {
        self.open_list(view, false);
    }

    /// A grid of what is inside `view`: a library or collection (paged), or, with `fixed`, a
    /// series' or season's episodes fetched whole (`GL-16`).
    pub fn open_list(&mut self, view: Item, fixed: bool) {
        self.ep_hero.forget();
        let parent = self.lib.take().map(Box::new);
        let back_to = self.title.take().map(Box::new);
        self.reset_list();
        perf::mark("library_open", &view.name);
        if fixed {
            self.fetch_fixed(&view);
        }
        self.lib = Some(Lib {
            view,
            q: LibraryQuery::default(),
            bar: None,
            card: 0,
            top: 0,
            fixed,
            parent,
            back_to,
        });
        self.screen = Screen::Library;
        self.focus_since = Instant::now();
        self.dirty = true;
    }

    fn reset_list(&mut self) {
        let mut d = self.data.borrow_mut();
        d.lib_gen += 1;
        d.lib_items.clear();
        d.lib_total = None;
        d.lib_requested.clear();
    }

    fn fetch_fixed(&self, view: &Item) {
        let (srv, data) = (self.srv.clone(), self.data.clone());
        let (id, series, season) = if view.kind == "Season" {
            (
                view.id.clone(),
                view.series_id.clone().unwrap_or_default(),
                true,
            )
        } else {
            (view.id.clone(), view.id.clone(), false)
        };
        let gen_ = data.borrow().lib_gen;
        data.borrow_mut().lib_requested.insert(0);
        glib::MainContext::default().spawn_local(async move {
            let r = srv
                .client
                .episodes(
                    &srv.address,
                    &srv.token,
                    &srv.user_id,
                    &series,
                    season.then_some(id.as_str()),
                )
                .await;
            let mut d = data.borrow_mut();
            if d.lib_gen != gen_ {
                return;
            }
            let items = r.unwrap_or_default();
            d.lib_total = Some(items.len() as u64);
            d.lib_items = items.into_iter().map(Some).collect();
            perf::mark("library_content", &d.lib_items.len().to_string());
        });
    }

    /// What `accept` does to a title: a series or season opens its episodes, a collection its
    /// items, anything else plays (`GL-16`).
    pub(crate) fn open_item(&mut self, item: Item) {
        match item.kind.as_str() {
            "Season" => self.open_list(item, true),
            _ if item.is_folder && item.kind != "Series" => self.open_list(item, false),
            _ => self.open_title(item),
        }
    }

    fn reload_library(&mut self) {
        let mut d = self.data.borrow_mut();
        d.lib_gen += 1;
        d.lib_items.clear();
        d.lib_total = None;
        d.lib_requested.clear();
        drop(d);
        if let Some(l) = &mut self.lib {
            l.card = 0;
            l.top = 0;
        }
    }

    pub fn focused_item(&self) -> Option<Item> {
        match self.screen {
            Screen::Home => {
                let h = self.home.as_ref()?;
                h.rows.get(h.row)?.items.get(h.col).cloned()
            }
            Screen::Library => {
                let l = self.lib.as_ref()?;
                if l.bar.is_some() {
                    return None;
                }
                self.data.borrow().lib_items.get(l.card)?.clone()
            }
            Screen::Player | Screen::Title | Screen::Person => None,
        }
    }

    fn home_rects(&self) -> Vec<(usize, usize, Rect)> {
        let Some(h) = &self.home else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut y = 0.0;
        for (r, row) in h.rows.iter().enumerate() {
            let (cw, ch) = card_size(row.kind);
            for c in 0..row.items.len() {
                let x = SIDE + c as f32 * (cw + CARD_GAP) - h.rscroll[r];
                out.push((r, c, Rect::new(x, y + ROW_HEAD, cw, ch + TEXT_H)));
            }
            y += row_height(row.kind);
        }
        out
    }

    pub fn home_scroll_y(&self) -> f32 {
        let Some(h) = &self.home else { return 0.0 };
        h.rows.iter().take(h.row).map(|r| row_height(r.kind)).sum()
    }

    fn scroll_row_into_view(&mut self) {
        let (w, _) = self.design();
        let Some(h) = &mut self.home else { return };
        let Some(row) = h.rows.get(h.row) else { return };
        let (cw, _) = card_size(row.kind);
        let left = SIDE + h.col as f32 * (cw + CARD_GAP);
        let right = left + cw;
        let s = &mut h.rscroll[h.row];
        let margin = SIDE;
        if right - *s > w - margin {
            *s = right - (w - margin);
        }
        if left - *s < margin {
            *s = (left - margin).max(0.0);
        }
    }

    pub fn act(&mut self, a: Action) {
        self.dirty = true;
        if self.upd.open && self.quit_card.is_none() && self.upd.act(a, false) {
            return;
        }
        if !self.page_over_shell() && self.shell_act(a) {
            perf::mark("focus", &self.focus_desc());
            return;
        }
        if self.page_act(a) {
            perf::mark("focus", &self.focus_desc());
            return;
        }
        if self.screen == Screen::Home
            && !self.page_active()
            && self.quit_card.is_none()
            && self.data.borrow().home_error.is_none()
            && self
                .upd
                .act(a, self.home.as_ref().is_none_or(|h| h.row == 0))
        {
            return;
        }
        if self.screen == Screen::Home && self.act_overlay(a) {
            perf::mark("focus", &self.focus_desc());
            return;
        }
        match self.screen {
            Screen::Player => {
                if let Some(p) = &mut self.player
                    && p.act(a)
                {
                    self.close_player();
                }
            }
            Screen::Home => self.act_home(a),
            Screen::Library => self.act_library(a),
            Screen::Title => self.act_title(a),
            Screen::Person => self.act_person(a),
        }
        perf::mark("focus", &self.focus_desc());
    }

    /// The quit card and the error panel take the keys first (`GL-14`, `GL-15`). True when they did.
    fn act_overlay(&mut self, a: Action) -> bool {
        if let Some(i) = self.quit_card {
            let (card, quit) = quit_card_step(i, a);
            self.quit_card = card;
            self.quit |= quit;
            return true;
        }
        if self.data.borrow().home_error.is_some() {
            match a {
                Action::Accept => self.retry_home(),
                Action::Back | Action::Quit => self.quit = true,
                _ => {}
            }
            return true;
        }
        false
    }

    pub fn retry_home(&mut self) {
        {
            let mut d = self.data.borrow_mut();
            d.home_error = None;
            d.views = None;
            d.resume = None;
            d.next_up = None;
            d.latest = None;
        }
        self.home = None;
        self.fetch_home();
    }

    /// Where the focus is, for the perf log and the scripts that read it.
    fn focus_desc(&self) -> String {
        if !self.page_over_shell()
            && let Some(d) = self.shell.describe()
        {
            return d;
        }
        if self.page_active() && self.quit_card.is_none() {
            return self.page_desc();
        }
        if let Some(i) = self.quit_card {
            return format!("quit card {i}");
        }
        match self.screen {
            Screen::Home => self
                .home
                .as_ref()
                .map_or(String::new(), |h| format!("home {} {}", h.row, h.col)),
            Screen::Library => self.lib.as_ref().map_or(String::new(), |l| match l.bar {
                Some(b) => format!("library bar {b} top {}", l.top),
                None => format!("library card {} top {}", l.card, l.top),
            }),
            Screen::Player => "player".to_owned(),
            Screen::Title => self.title_focus_desc(),
            Screen::Person => self.person_focus_desc(),
        }
    }

    fn act_home(&mut self, a: Action) {
        match a {
            Action::Move(d) => {
                let rects = self.home_rects();
                let Some(h) = &self.home else { return };
                let Some(from) = rects
                    .iter()
                    .position(|(r, c, _)| *r == h.row && *c == h.col)
                else {
                    return;
                };
                let only: Vec<Rect> = rects.iter().map(|x| x.2).collect();
                let to = nav::step(&only, from, d);
                if to != from {
                    let (r, c, _) = rects[to];
                    let h = self.home.as_mut().unwrap();
                    h.row = r;
                    h.col = c;
                    self.focus_since = Instant::now();
                    self.scroll_row_into_view();
                }
            }
            Action::Accept => {
                let Some(item) = self.focused_item() else {
                    return;
                };
                let in_libs = self
                    .home
                    .as_ref()
                    .is_some_and(|h| h.rows[h.row].title == "Libraries");
                if item.kind == "Search" {
                    self.page = Some(Box::new(crate::screens::search::Search::new()));
                    self.focus_since = Instant::now();
                } else if in_libs {
                    self.open_library(item);
                } else {
                    self.open_item(item);
                }
            }
            Action::Back => self.quit_card = Some(0),
            Action::Quit => self.quit = true,
            _ => {}
        }
    }

    fn act_library(&mut self, a: Action) {
        let (w, h) = self.design();
        let list = self.is_episode_list();
        let (cols, vis) = if list {
            (
                1,
                crate::episode_list::view_rows(
                    h,
                    crate::episode_list::HERO_H,
                    crate::episode_list::COMPACT,
                ),
            )
        } else {
            (grid_cols(w), grid_view_rows(h))
        };
        let total = self.data.borrow().lib_total.unwrap_or(0) as usize;
        let Some(lib) = &mut self.lib else { return };
        match a {
            Action::Move(d) => {
                let old = (lib.bar, lib.card);
                match lib.bar {
                    Some(b) => match d {
                        Dir::Left => lib.bar = Some(b.saturating_sub(1)),
                        Dir::Right => lib.bar = Some((b + 1).min(2)),
                        Dir::Down if total > 0 => {
                            let x = self.bar_rects.get(b).map_or(0.0, |r| r.cx());
                            let row = lib.top;
                            let col = (((x - grid_x0(w, cols)) / CELL_W).floor().max(0.0) as usize)
                                .min(cols - 1);
                            lib.card = (row * cols + col).min(total - 1);
                            lib.bar = None;
                        }
                        _ => {}
                    },
                    None => match grid_step(lib.card, total, cols, d) {
                        Some(i) => {
                            lib.card = i;
                            lib.top = snap_top(lib.top, i / cols, vis);
                        }
                        None if lib.fixed => {}
                        None => {
                            let x =
                                grid_x0(w, cols) + (lib.card % cols) as f32 * CELL_W + CELL_W / 2.0;
                            let nearest = self
                                .bar_rects
                                .iter()
                                .enumerate()
                                .min_by(|a, b| {
                                    (a.1.cx() - x).abs().total_cmp(&(b.1.cx() - x).abs())
                                })
                                .map_or(0, |b| b.0);
                            lib.bar = Some(nearest);
                        }
                    },
                }
                if old != (lib.bar, lib.card) {
                    self.focus_since = Instant::now();
                }
            }
            Action::Accept => match lib.bar {
                Some(b) => {
                    match b {
                        0 => {
                            lib.q.sort = next_of(&Sort::ALL, lib.q.sort);
                            lib.q.descending = lib.q.sort != Sort::Name;
                        }
                        1 => lib.q.descending = !lib.q.descending,
                        _ => lib.q.filter = next_of(&Filter::ALL, lib.q.filter),
                    }
                    self.reload_library();
                }
                None => {
                    if let Some(item) = self.focused_item() {
                        self.open_item(item);
                    }
                }
            },
            Action::Back => {
                let parent = lib.parent.take();
                let back_to = lib.back_to.take();
                match parent {
                    Some(p) => {
                        self.lib = Some(*p);
                        self.reset_list();
                    }
                    None => {
                        self.screen = Screen::Home;
                        self.lib = None;
                    }
                }
                if let Some(t) = back_to {
                    self.title = Some(*t);
                    self.screen = Screen::Title;
                }
                self.focus_since = Instant::now();
            }
            Action::Next | Action::Previous => {
                let step = if a == Action::Next {
                    vis as isize
                } else {
                    -(vis as isize)
                };
                let row = ((lib.card / cols) as isize + step)
                    .clamp(0, (total.max(1).div_ceil(cols) - 1) as isize)
                    as usize;
                if lib.bar.is_none() && total > 0 {
                    lib.card = (row * cols + lib.card % cols).min(total - 1);
                    lib.top = snap_top(lib.top, row, vis);
                    self.focus_since = Instant::now();
                }
            }
            Action::Quit => self.quit = true,
            _ => {}
        }
    }

    pub fn start_play(&mut self, item: Item) {
        perf::mark("play_requested", &item.id);
        self.status = format!("Starting {}", item.name);
        self.player = Some(Player::pending(item.clone()));
        self.want_play = Some(item);
        self.screen = Screen::Player;
    }

    /// The play answer, once it is in, with the title it is for (`GL-11`).
    pub fn take_play(&mut self) -> Option<(Result<jellybean::jellyfin::PlayInfo, String>, Item)> {
        let item = self.player.as_ref()?.item.clone();
        let answer = self.data.borrow_mut().play.take()?;
        Some((answer, item))
    }

    pub fn set_player(&mut self, p: Result<Player, String>) {
        match p {
            Ok(mut np) => {
                if let Some(old) = &self.player {
                    np.item = old.item.clone();
                }
                np.attach(self.srv.clone(), self.steps.note.take());
                self.player = Some(np);
            }
            Err(e) => {
                if let Some(p) = &mut self.player {
                    p.error = Some(e);
                }
            }
        }
        self.dirty = true;
    }

    pub fn bench_open_library(&mut self) -> bool {
        let Some(h) = &mut self.home else {
            return false;
        };
        let Some(r) = h.rows.iter().position(|r| r.title == "Libraries") else {
            return false;
        };
        h.row = r;
        h.col = 0;
        let Some(item) = h.rows[r].items.iter().find(|i| i.kind != "Search").cloned() else {
            return false;
        };
        self.open_library(item);
        true
    }

    pub fn lib_state(&self) -> Option<(usize, usize)> {
        let l = self.lib.as_ref()?;
        Some((l.card, self.data.borrow().lib_total? as usize))
    }

    pub fn images_pump(&mut self, gfx: &Gfx) -> bool {
        self.images.pump(gfx)
    }

    pub fn close_player(&mut self) {
        if let Some(mut p) = self.player.take() {
            if let Some(r) = p.stopped_report() {
                self.spawn_report(ReportKind::Stopped, r);
            }
            p.close();
        }
        self.screen = if self.title.is_some() {
            self.refresh_title();
            Screen::Title
        } else if self.lib.is_some() {
            Screen::Library
        } else {
            Screen::Home
        };
        self.focus_since = Instant::now();
        self.dirty = true;
    }

    pub fn spawn_report(&self, kind: ReportKind, report: jellybean::jellyfin::Report) {
        let (srv, pending) = (self.srv.clone(), self.pending_reports.clone());
        pending.set(pending.get() + 1);
        glib::MainContext::default().spawn_local(async move {
            let _ = srv
                .client
                .report(&srv.address, &srv.token, kind, &report)
                .await;
            pending.set(pending.get() - 1);
        });
    }

    /// Tells the server how playback is going (`GL-17`).
    pub fn tick_player(&mut self) {
        self.tick_steps();
        let due = self
            .player
            .as_mut()
            .map(Player::due_reports)
            .unwrap_or_default();
        for (kind, r) in due {
            self.spawn_report(kind, r);
        }
    }

    pub fn reports_pending(&self) -> u32 {
        self.pending_reports.get()
    }

    pub fn animating(&self) -> bool {
        self.focus_since.elapsed() < Duration::from_millis(140)
            || self.hero_since.elapsed() < Duration::from_millis(170)
            || self.ep_hero.fading()
            || anim::active()
            || self.images.busy()
            || matches!(self.screen, Screen::Player)
            || self.page_animating()
    }

    pub fn focus_scale(&self) -> f32 {
        if !anim::enabled() {
            return FOCUS_SCALE;
        }
        let t = (anim::scaled(self.focus_since.elapsed().as_secs_f32()) / 0.12).min(1.0);
        let e = 1.0 - (1.0 - t) * (1.0 - t);
        1.0 + (FOCUS_SCALE - 1.0) * e
    }

    // ---- drawing ----

    pub fn draw(&mut self, gfx: &mut Gfx, text: &mut Text) {
        let s = self.scale();
        let (w, h) = self.design();
        anim::begin_frame();
        self.images.begin_frame();
        let video = matches!(self.screen, Screen::Player)
            && self.player.as_ref().is_some_and(|p| p.has_video());
        gfx.begin(
            self.width,
            self.height,
            if video { None } else { Some(BASE) },
        );
        let shell_drawn = !self.page_over_shell() && self.draw_shell(gfx, text, s, w, h);
        match self.screen {
            _ if shell_drawn => {}
            Screen::Home if self.page_active() => self.page_draw(gfx, text, s, w, h),
            Screen::Home => self.draw_home(gfx, text, s, w, h),
            Screen::Library => self.draw_library(gfx, text, s, w, h),
            Screen::Title => self.draw_title(gfx, text, s, w, h),
            Screen::Person => self.draw_person(gfx, text, s, w, h),
            Screen::Player => {
                if let Some(p) = &mut self.player {
                    p.draw(gfx, text, s, w, h, self.width, self.height);
                    self.hud.hwdec.clone_from(&p.hwdec);
                }
            }
        }
        if self.screen != Screen::Player {
            self.upd.draw_screen(gfx, text, s, w, h);
        }
        if self.screen != Screen::Player {
            let a = anim::appear(self.layer_key());
            if a < 1.0 {
                gfx.rrect(
                    Rect::new(0.0, 0.0, w * s, h * s),
                    0.0,
                    alpha(BASE, 1.0 - a),
                    None,
                );
            }
        }
        anim::end_frame();
        self.hud.draw(gfx, text, s, (self.width, self.height));
    }

    /// Names what fills the window, so a change of it fades in (`GL-93`).
    fn layer_key(&self) -> u32 {
        let mut depth = 0;
        let mut p = self.lib.as_ref().map(|l| &l.parent);
        while let Some(Some(l)) = p {
            depth += 1;
            p = Some(&l.parent);
        }
        (self.screen as u32)
            | (u32::from(self.page_active()) << 4)
            | (u32::from(self.shell.page_over) << 5)
            | (depth << 6)
            | (self.shell.layer_key() << 12)
    }

    pub fn poster_req(&self, item: &Item, base: f32, kind: Kind) -> Option<Req> {
        let s = self.scale();
        match kind {
            Kind::Poster => item.poster_tag.as_ref().map(|t| Req {
                backdrop: false,
                id: item.id.clone(),
                tag: t.clone(),
                width: imagecache::width_for(f64::from(base), f64::from(s), 200, 600),
            }),
            Kind::Landscape => match (&item.backdrop_id, &item.backdrop_tag) {
                (Some(id), Some(tag)) => Some(Req {
                    backdrop: true,
                    id: id.clone(),
                    tag: tag.clone(),
                    width: imagecache::width_for(f64::from(base), f64::from(s), 300, 800),
                }),
                _ => item.poster_tag.as_ref().map(|t| Req {
                    backdrop: false,
                    id: item.id.clone(),
                    tag: t.clone(),
                    width: imagecache::width_for(f64::from(base), f64::from(s), 300, 800),
                }),
            },
        }
    }

    /// One card: the picture, a progress bar, the title and the line under it. `x`, `y` are
    /// the top-left in design px; `pic` is the picture's size.
    #[allow(clippy::too_many_arguments)]
    pub fn card(
        &mut self,
        g: &mut Gfx,
        t: &mut Text,
        s: f32,
        item: &Item,
        kind: Kind,
        x: f32,
        y: f32,
        pic: (f32, f32),
    ) {
        let p = Rect::new(x * s, y * s, pic.0 * s, pic.1 * s);
        let r = RADIUS * s;
        let req = self.poster_req(item, pic.0, kind);
        let got = req.as_ref().and_then(|q| self.images.get(q));
        match got {
            Some(got) => {
                if got.fade < 1.0 {
                    g.rrect(p, r, MANTLE, None);
                }
                g.image(p, r, got.tex, got.size, got.fade);
            }
            None => {
                g.rrect(p, r, MANTLE, None);
                if req.is_none() || req.as_ref().is_some_and(|q| self.images.failed(q)) {
                    g.rrect(p, r, SURFACE0, None);
                    let letter = item
                        .name
                        .chars()
                        .next()
                        .unwrap_or('?')
                        .to_uppercase()
                        .to_string();
                    let sh = t.shape(&letter, 56.0 * s, 800, None, 1);
                    t.draw(
                        g,
                        &sh,
                        p.cx() - sh.width / 2.0,
                        p.cy() - sh.height / 2.0,
                        SUBTEXT0,
                    );
                } else {
                    g.rrect(p, r, alpha(SURFACE0, 0.55), None);
                }
            }
        }
        if kind == Kind::Landscape
            && item.position_ticks > 0
            && let Some(m) = item.minutes.filter(|m| *m > 0)
        {
            let frac = (item.position_ticks as f32 / (m as f32 * 600_000_000.0)).clamp(0.0, 1.0);
            let bar = Rect::new(
                p.x + 8.0 * s,
                p.bottom() - 16.0 * s,
                p.w - 16.0 * s,
                8.0 * s,
            );
            g.rrect(bar, 4.0 * s, alpha(MANTLE, 0.8), None);
            g.rrect(
                Rect::new(bar.x, bar.y, bar.w * frac, bar.h),
                4.0 * s,
                MAUVE,
                None,
            );
        }
        let title = t.shape(&item.name, BODY * s, 700, Some(pic.0 * s), 1);
        t.draw(g, &title, p.x, p.bottom() + 8.0 * s, TEXT);
        let sub = sub_line(item);
        if !sub.is_empty() {
            let sh = t.shape(&sub, BODY * s, 400, Some(pic.0 * s), 1);
            t.draw(g, &sh, p.x, p.bottom() + 8.0 * s + LINE * s, SUBTEXT0);
        }
    }

    /// The focus outline around `p`, drawn after the card (`LOOK-16`).
    pub fn ring(g: &mut Gfx, s: f32, p: Rect, radius: f32) {
        let ring = p.inflate((OUTLINE_GAP + OUTLINE) * s);
        g.rrect(
            ring,
            (radius + OUTLINE_GAP + OUTLINE) * s,
            [0.0; 4],
            Some((OUTLINE * s, MAUVE)),
        );
    }

    fn hero(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32) {
        let area = Rect::new(0.0, 0.0, w * s, HERO_H * s);
        let item = self.focused_item();
        if let Some(it) = &item
            && let (Some(id), Some(tag)) = (&it.backdrop_id, &it.backdrop_tag)
        {
            let req = Req {
                backdrop: true,
                id: id.clone(),
                tag: tag.clone(),
                width: imagecache::width_for(1280.0, f64::from(s), 800, 1920),
            };
            let key = req.key();
            if let Some(got) = self.images.get(&req) {
                if self.hero_key != key {
                    self.hero_key = key;
                    self.hero_since = Instant::now();
                    self.hero_prev = self.hero_cur.take();
                }
                self.hero_cur = Some(req);
                let a = if anim::enabled() {
                    (anim::scaled(self.hero_since.elapsed().as_secs_f32()) / anim::FADE).min(1.0)
                } else {
                    1.0
                };
                if a < 1.0
                    && let Some(prev) = self.hero_prev.clone()
                    && let Some(old) = self.images.get(&prev)
                {
                    g.image(area, 0.0, old.tex, old.size, 1.0);
                }
                g.image(area, 0.0, got.tex, got.size, a);
            } else if let Some(cur) = self.hero_cur.clone()
                && let Some(old) = self.images.get(&cur)
            {
                g.image(area, 0.0, old.tex, old.size, 1.0);
            }
        }
        g.gradient(area, 0.0, false, alpha(BASE, 0.92), alpha(BASE, 0.1));
        g.gradient(
            Rect::new(0.0, area.h * 0.3, area.w, area.h * 0.7 + 1.0),
            0.0,
            true,
            alpha(BASE, 0.0),
            BASE,
        );
        if let Some(it) = item {
            let x = SIDE * s;
            let title = t.shape(&it.name, HERO_TITLE * s, 800, Some(w * 0.6 * s), 1);
            t.draw(g, &title, x, 36.0 * s, TEXT);
            let meta = meta_line(&it);
            if !meta.is_empty() {
                let m = t.shape(&meta, BODY * s, 700, Some(w * 0.6 * s), 1);
                t.draw(
                    g,
                    &m,
                    x,
                    36.0 * s + HERO_TITLE * 1.25 * s + 4.0 * s,
                    SUBTEXT0,
                );
            }
            if !it.overview.is_empty() {
                let o = t.shape_block(
                    &it.overview,
                    BODY * s,
                    400,
                    Some(w * 0.55 * s),
                    2,
                    crate::text::Flow::Flat,
                );
                t.draw(
                    g,
                    &o,
                    x,
                    36.0 * s + HERO_TITLE * 1.25 * s + 4.0 * s + LINE * s + 12.0 * s,
                    TEXT,
                );
            }
        }
    }

    fn draw_home(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32) {
        let error = self.data.borrow().home_error.clone();
        if let Some(e) = error {
            let detail = format!("{e}\n\nBack quits.");
            let buttons = crate::screens::error_buttons();
            let title = "Can't load home";
            Self::panel(g, t, s, w, h, title, &detail, buttons, self.shell.err_focus);
            return;
        }
        self.draw_rows(g, t, s, w, h);
        self.upd.draw_button(g, t, s, w);
        if let Some(i) = self.quit_card {
            Self::panel(
                g,
                t,
                s,
                w,
                h,
                "Quit Jellybean?",
                "Back goes on, Select picks.",
                &["Stay", "Quit"],
                i,
            );
        }
    }

    /// A dimmed screen with a card: a title, a line, and buttons, one focused (`GL-14`, `GL-15`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn panel(
        g: &mut Gfx,
        t: &mut Text,
        s: f32,
        w: f32,
        h: f32,
        title: &str,
        detail: &str,
        buttons: &[&str],
        focus: usize,
    ) {
        let fade = anim::appear(anim::hash(title));
        let f = |c: crate::gfx::Color| alpha(c, c[3] * fade);
        g.rrect(
            Rect::new(0.0, 0.0, w * s, h * s),
            0.0,
            f(alpha(BASE, 0.85)),
            None,
        );
        let (cw, pad) = (700.0, 40.0);
        let head = t.shape(title, HEADING * s, 800, Some((cw - 2.0 * pad) * s), 1);
        let body = t.shape(detail, BODY * s, 400, Some((cw - 2.0 * pad) * s), 9);
        let btn_h = 64.0;
        let ch = pad + HEADING * 1.25 + 16.0 + body.height / s + 32.0 + btn_h + pad;
        let card = Rect::new((w - cw) / 2.0 * s, (h - ch) / 2.0 * s, cw * s, ch * s);
        g.rrect(card, 24.0 * s, f(MANTLE), None);
        let x = card.x + pad * s;
        let mut y = card.y + pad * s;
        t.draw(g, &head, x, y, f(TEXT));
        y += (HEADING * 1.25 + 16.0) * s;
        t.draw(g, &body, x, y, f(SUBTEXT0));
        y += body.height + 32.0 * s;
        let mut bx = x;
        for (i, label) in buttons.iter().enumerate() {
            let sh = t.shape(label, BODY * s, 700, None, 1);
            let r = Rect::new(bx, y, sh.width + 80.0 * s, btn_h * s);
            let primary = i == 0;
            let fill = if primary {
                MAUVE
            } else if i == focus {
                SURFACE1
            } else {
                SURFACE0
            };
            if i == focus {
                g.glow(
                    r.inflate(OUTLINE_GAP * s),
                    16.0 * s,
                    GLOW * s,
                    f(alpha(MAUVE, 0.5)),
                );
            }
            g.rrect(r, 16.0 * s, f(fill), None);
            t.draw(
                g,
                &sh,
                r.cx() - sh.width / 2.0,
                r.cy() - sh.height / 2.0,
                f(if primary { BASE } else { TEXT }),
            );
            if i == focus {
                g.rrect(
                    r.inflate((OUTLINE_GAP + OUTLINE) * s),
                    (16.0 + OUTLINE_GAP + OUTLINE) * s,
                    [0.0; 4],
                    Some((OUTLINE * s, f(MAUVE))),
                );
            }
            bx += r.w + 16.0 * s;
        }
    }

    fn draw_rows(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32) {
        self.hero(g, t, s, w);
        let Some(home) = &self.home else {
            let sh = t.shape("Loading", BODY * s, 700, None, 1);
            t.draw(g, &sh, SIDE * s, (HERO_H + 40.0) * s, SUBTEXT0);
            return;
        };
        if !self.home_content_marked {
            self.home_content_marked = true;
            perf::mark("home_content", &home.rows.len().to_string());
        }
        let rows: Vec<(usize, Kind, &'static str, Vec<Item>)> = home
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| (i, r.kind, r.title, r.items.clone()))
            .collect();
        let (frow, fcol) = (home.row, home.col);
        let rscroll = home.rscroll.clone();
        let vscroll = anim::follow(K_HOME_Y, self.home_scroll_y());
        let view = Rect::new(0.0, HERO_H * s, w * s, (h - HERO_H) * s);
        g.push_clip(view);
        let mut focused: Option<(Item, Kind, f32, f32)> = None;
        let mut y = HERO_H - vscroll;
        for (ri, kind, title, items) in rows {
            let rh = row_height(kind);
            if y + rh > HERO_H && y < h {
                let hd = t.shape(title, ROW_TITLE * s, 800, None, 1);
                t.draw(g, &hd, (SIDE + ROOM) * s, (y + 4.0) * s, TEXT);
                let (cw, ch) = card_size(kind);
                let rs = anim::follow(K_HOME_X + ri as u32, rscroll[ri]);
                for (ci, it) in items.iter().enumerate() {
                    let x = SIDE + ci as f32 * (cw + CARD_GAP) - rs;
                    if x > w || x + cw < 0.0 {
                        continue;
                    }
                    if ri == frow && ci == fcol && !self.upd.focus {
                        focused = Some((it.clone(), kind, x, y + ROW_HEAD));
                        continue;
                    }
                    self.card(g, t, s, it, kind, x, y + ROW_HEAD, (cw, ch));
                }
            }
            y += rh;
        }
        // Last, so nothing can cover it (`GL-10`).
        if let Some((it, kind, x, y)) = focused {
            let (cw, ch) = card_size(kind);
            let k = self.focus_scale();
            let c = ((x + cw / 2.0) * s, (y + (ch + TEXT_H) / 2.0) * s);
            g.push_scale_about(k, c.0, c.1);
            let p = Rect::new(x * s, y * s, cw * s, ch * s);
            let pr = anim::ring(0x1_0000 + (frow * 1000 + fcol) as u64, p);
            g.glow(
                pr.inflate(OUTLINE_GAP * s),
                RADIUS * s,
                GLOW * s,
                alpha(MAUVE, 0.5),
            );
            self.images.urgent = true;
            self.card(g, t, s, &it, kind, x, y, (cw, ch));
            self.images.urgent = false;
            Self::ring(g, s, pr, RADIUS);
            g.pop_xf();
        }
        g.pop_clip();
    }

    /// A season's or series' episodes: the list of `GL-48` under the hero of `GL-49`.
    pub fn is_episode_list(&self) -> bool {
        self.lib
            .as_ref()
            .is_some_and(|l| l.fixed && matches!(l.view.kind.as_str(), "Season" | "Series"))
    }

    fn draw_library(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32) {
        if self.is_episode_list() {
            return self.draw_season(g, t, s, w, h);
        }
        let cols = grid_cols(w);
        let vis = grid_view_rows(h);
        let x0 = grid_x0(w, cols);
        let (name, q, bar, card, top) = {
            let l = self.lib.as_ref().unwrap();
            (l.view.name.clone(), l.q, l.bar, l.card, l.top)
        };
        let mut depth = 0;
        let mut up = self.lib.as_ref().and_then(|l| l.parent.as_deref());
        while let Some(l) = up {
            depth += 1;
            up = l.parent.as_deref();
        }
        let ytop = anim::follow(K_LIB_Y + depth, top as f32 * CELL_H);
        let r0 = (ytop / CELL_H).floor().max(0.0) as usize;
        let head = t.shape(&name, HEADING * s, 800, Some((w * 0.4) * s), 1);
        t.draw(
            g,
            &head,
            (SIDE + ROOM) * s,
            (HEAD_H - HEADING * 1.25) / 2.0 * s + 2.0 * s,
            TEXT,
        );
        let labels = q_labels(&q);
        let fixed = self.lib.as_ref().is_some_and(|l| l.fixed);
        let mut widths = Vec::new();
        for l in labels.iter().filter(|_| !fixed) {
            widths.push(t.shape(l, BODY * s, 700, None, 1).width / s + 56.0);
        }
        let gap = 12.0;
        let total_w: f32 = widths.iter().sum::<f32>() + gap * 2.0;
        let mut x = w - SIDE - ROOM - total_w;
        self.bar_rects.clear();
        for ww in &widths {
            self.bar_rects.push(Rect::new(
                x,
                (HEAD_H - BAR_BUTTON_H) / 2.0,
                *ww,
                BAR_BUTTON_H,
            ));
            x += ww + gap;
        }
        let state = self.data.borrow();
        let total = state.lib_total.unwrap_or(0) as usize;
        let items: Vec<Option<Item>> = {
            let first = r0 * cols;
            let last = ((r0 + vis + 2) * cols).min(total);
            (first..last)
                .map(|i| state.lib_items.get(i).cloned().flatten())
                .collect()
        };
        let loading = state.lib_total.is_none();
        drop(state);
        let view = Rect::new(0.0, (HEAD_H - 8.0) * s, w * s, (h - HEAD_H + 8.0) * s);
        g.push_clip(view);
        let mut focused: Option<(Item, f32, f32)> = None;
        let first = r0 * cols;
        let n_cells = if loading { cols * vis } else { items.len() };
        for k in 0..n_cells {
            let i = first + k;
            let (row, col) = (i / cols, i % cols);
            let cx = x0 + col as f32 * CELL_W + GRID_MARGIN.0;
            let cy = HEAD_H + row as f32 * CELL_H - ytop + GRID_MARGIN.1;
            match items.get(k).cloned().flatten() {
                Some(it) => {
                    if bar.is_none() && i == card {
                        focused = Some((it, cx, cy));
                    } else {
                        self.card(g, t, s, &it, Kind::Poster, cx, cy, GRID_POSTER);
                    }
                }
                None => {
                    let p = Rect::new(cx * s, cy * s, GRID_POSTER.0 * s, GRID_POSTER.1 * s);
                    g.rrect(p, RADIUS * s, alpha(SURFACE0, 0.55), None);
                }
            }
        }
        if let Some((it, x, y)) = focused {
            let k = self.focus_scale();
            let (cw, ch) = GRID_POSTER;
            let c = ((x + cw / 2.0) * s, (y + (ch + TEXT_H) / 2.0) * s);
            g.push_scale_about(k, c.0, c.1);
            let p = Rect::new(x * s, y * s, cw * s, ch * s);
            if anim::logging() && perf::enabled() {
                let o = (OUTLINE_GAP + OUTLINE) * s;
                let (x0, y0) = g.to_screen(p.x - o, p.y - o);
                let (x1, y1) = g.to_screen(p.right() + o, p.bottom() + o);
                perf::mark("card_box", &format!("{x0:.1} {y0:.1} {x1:.1} {y1:.1}"));
            }
            let p = anim::ring(0x2_0000 + card as u64, p);
            g.glow(
                p.inflate(OUTLINE_GAP * s),
                RADIUS * s,
                GLOW * s,
                alpha(MAUVE, 0.5),
            );
            self.images.urgent = true;
            self.card(g, t, s, &it, Kind::Poster, x, y, GRID_POSTER);
            self.images.urgent = false;
            g.rrect(
                p.inflate((OUTLINE_GAP + OUTLINE) * s),
                (RADIUS + OUTLINE_GAP + OUTLINE) * s,
                [0.0; 4],
                Some((OUTLINE * s, MAUVE)),
            );
            g.pop_xf();
        }
        g.pop_clip();
        // The bar sits above the grid in the scene and the ring above it (`GL-10`).
        let mut ringed = None;
        if let Some(r) = bar.and_then(|i| self.bar_rects.get(i)) {
            let p = Rect::new(r.x * s, r.y * s, r.w * s, r.h * s);
            g.glow(
                p.inflate(OUTLINE_GAP * s),
                16.0 * s,
                GLOW * s,
                alpha(MAUVE, 0.45),
            );
        }
        for (i, r) in self.bar_rects.clone().iter().enumerate() {
            let p = Rect::new(r.x * s, r.y * s, r.w * s, r.h * s);
            let on = bar == Some(i);
            g.rrect(p, 16.0 * s, if on { SURFACE1 } else { SURFACE0 }, None);
            let l = t.shape(&labels[i], BODY * s, 700, None, 1);
            t.draw(g, &l, p.cx() - l.width / 2.0, p.cy() - l.height / 2.0, TEXT);
            if on {
                ringed = Some(p);
            }
        }
        if let Some(p) = ringed {
            let p = anim::ring(0x3_0000 + bar.unwrap_or(0) as u64, p);
            g.rrect(
                p.inflate((OUTLINE_GAP + OUTLINE) * s),
                (16.0 + OUTLINE_GAP + OUTLINE) * s,
                [0.0; 4],
                Some((OUTLINE * s, MAUVE)),
            );
        }
        if !loading && total == 0 {
            let sh = t.shape("Nothing here", HEADING * s, 800, None, 1);
            t.draw(g, &sh, w * s / 2.0 - sh.width / 2.0, h * s / 2.0, SUBTEXT0);
        }
    }
}

pub fn grid_x0(width: f32, cols: usize) -> f32 {
    (width - cols as f32 * CELL_W) / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid_rects(cols: usize, n: usize) -> Vec<Rect> {
        (0..n)
            .map(|i| {
                Rect::new(
                    (i % cols) as f32 * CELL_W,
                    (i / cols) as f32 * CELL_H,
                    CELL_W,
                    CELL_H,
                )
            })
            .collect()
    }

    #[test]
    fn seven_columns_and_two_whole_rows_at_1280_by_720() {
        assert_eq!(grid_cols(1280.0), 7);
        assert_eq!(grid_view_rows(720.0), 2);
        assert_eq!(grid_cols(960.0), 5);
    }

    #[test]
    fn the_grid_moves_like_the_geometry_says() {
        let (cols, n) = (7, 250);
        let rects = grid_rects(cols, n);
        for i in 0..n {
            for d in [Dir::Left, Dir::Right, Dir::Down, Dir::Up] {
                let by_layout = nav::step(&rects, i, d);
                match grid_step(i, n, cols, d) {
                    Some(j) => assert_eq!(j, by_layout, "{i} {d:?}"),
                    None => assert!(i < cols && d == Dir::Up && by_layout == i, "{i} {d:?}"),
                }
            }
        }
    }

    #[test]
    fn the_view_moves_in_whole_rows() {
        assert_eq!(snap_top(0, 1, 2), 0, "a visible row does not scroll");
        assert_eq!(
            snap_top(0, 2, 2),
            1,
            "down: the row becomes the last whole row"
        );
        assert_eq!(snap_top(1, 0, 2), 0, "up: the row becomes the first");
        assert_eq!(snap_top(5, 7, 2), 6);
        let mut top = 0;
        for row in 0..36 {
            top = snap_top(top, row, 2);
            assert!((top..top + 2).contains(&row));
        }
        assert_eq!(
            top, 34,
            "the last row (36 rows of 7 hold 250) is shown whole, with the row above it"
        );
    }

    #[test]
    fn the_quit_card_stays_quits_and_closes() {
        assert_eq!(
            quit_card_step(0, Action::Move(Dir::Right)),
            (Some(1), false)
        );
        assert_eq!(quit_card_step(1, Action::Move(Dir::Left)), (Some(0), false));
        assert_eq!(quit_card_step(0, Action::Accept), (None, false), "Stay");
        assert_eq!(quit_card_step(1, Action::Accept), (None, true), "Quit");
        assert_eq!(
            quit_card_step(1, Action::Back),
            (None, false),
            "back closes the card"
        );
        assert_eq!(quit_card_step(0, Action::Move(Dir::Down)), (Some(0), false));
    }

    #[test]
    fn home_errors_are_named_and_a_refused_token_is_the_ended_session() {
        use jellybean::jellyfin::Error;
        assert_eq!(
            home_error_line(&Error::Unauthorized, "Fake Jelly"),
            "Your session ended. Sign in again."
        );
        assert_eq!(
            home_error_line(&Error::Unreachable, "Fake Jelly"),
            "Can't reach Fake Jelly"
        );
    }

    #[test]
    fn rows_have_the_heights_of_the_design() {
        assert_eq!(
            row_height(Kind::Landscape),
            44.0 + 162.0 + 58.0 + 16.0 + 24.0
        );
        assert!(
            HERO_H + row_height(Kind::Poster) - ROW_GAP <= 720.0,
            "a poster row fits under the hero"
        );
    }

    #[test]
    fn the_focus_ring_is_drawn_after_the_cards() {
        // By construction: the focused card and its ring are recorded last in every screen
        // (draw_home, draw_library), after the loop over the other cards and inside the
        // same clip. This checks the source keeps that order.
        let src = include_str!("app.rs");
        for f in ["fn draw_rows", "fn draw_library"] {
            let body = &src[src.find(f).unwrap()..];
            let loop_end = body.find("if let Some((it,").unwrap();
            let last_card = body.rfind("self.card(g, t, s, &it").unwrap();
            assert!(
                last_card > loop_end,
                "{f}: the focused card is drawn after the loop"
            );
        }
    }
}
