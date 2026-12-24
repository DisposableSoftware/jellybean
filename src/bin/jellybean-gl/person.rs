//! A person's page (`GL-102`, `GL-103`): photo, name, brth line, biography and a grid of the
//! person's titles in the library, and the stack of pages that `back` walks.

use crate::anim;
use crate::app::{
    App, CELL_H, CELL_W, Kind, LIB_PAGE, SIDE, Screen, grid_cols, grid_step, grid_x0,
};
use crate::gfx::{Gfx, Rect};
use crate::input::Action;
use crate::text::{Flow, Text};
use crate::theme::*;
use crate::title::Title;
use gtk::glib;
use jellybean::jellyfin::{Error, Item, Person, PersonInfo};
use jellybean::perf;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Instant;

const PHOTO_W: f32 = 200.0;
const PHOTO_H: f32 = 300.0;
const TOP: f32 = 36.0;
/// Where the first row of the grid starts under the header, design px.
const ROWS_Y: f32 = 392.0;
/// With the header scrolled away, the first row of the view sits this far from the top.
const VIEW_PAD: f32 = 16.0;
const BIO_LINES: usize = 6;
const K_PERSON_Y: u32 = crate::app::K_LIST_Y + 8;
const RED: Color = hex(0xf38ba8, 1.0);

use crate::gfx::Color;

/// A page below the one on screen, kept for `back` (`GL-103`).
pub enum Frame {
    Title(Box<Title>),
    Person(Box<PersonPage>),
}

type Page = Result<(Vec<Item>, u64), String>;

#[derive(Default)]
struct Net {
    info: Option<PersonInfo>,
    pages: Vec<(u64, Page)>,
}

pub struct PersonPage {
    pub who: Person,
    pub info: Option<PersonInfo>,
    pub items: Vec<Option<Item>>,
    pub total: Option<u64>,
    requested: HashSet<u64>,
    pub error: Option<String>,
    pub card: usize,
    pub top: usize,
    net: Rc<RefCell<Net>>,
    tasks: Vec<glib::JoinHandle<()>>,
}

impl Drop for PersonPage {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

impl PersonPage {
    fn new(who: Person) -> Self {
        Self {
            who,
            info: None,
            items: Vec::new(),
            total: None,
            requested: HashSet::new(),
            error: None,
            card: 0,
            top: 0,
            net: Rc::default(),
            tasks: Vec::new(),
        }
    }
}

/// How many grid rows are whole in the view once the header is scrolled away.
pub fn view_rows(height: f32) -> usize {
    (((height - VIEW_PAD) / CELL_H).floor() as usize).max(1)
}

/// The top row of the view after focus moves to `row`: row 0 shows the header; any other
/// row scrolls the header away and keeps whole rows (`BRW-17`).
pub fn top_for(top: usize, row: usize, visible: usize) -> usize {
    if row == 0 {
        0
    } else {
        crate::app::snap_top(top, row, visible).max(1)
    }
}

/// The scroll of the page in design px for a view that starts at row `top`.
pub fn scroll_for(top: usize) -> f32 {
    if top == 0 {
        0.0
    } else {
        ROWS_Y + top as f32 * CELL_H - VIEW_PAD
    }
}

/// The pages of the person's titles to ask for, given the view and what is known: the rows in
/// view and two past them.
pub fn pages_needed(top: usize, visible: usize, cols: usize, total: Option<u64>) -> Vec<u64> {
    let first = (top * cols) as u64;
    let last = ((top + visible + 2) * cols) as u64;
    let last_p = total.map_or(0, |t| (last.min(t.max(1)) - 1) / LIB_PAGE);
    (first / LIB_PAGE..=last_p.max(first / LIB_PAGE)).collect()
}

impl App {
    /// The page of `who`, over the title page that is now put on the stack (`GL-102`).
    pub fn open_person(&mut self, who: Person) {
        perf::mark("person_open", &who.name);
        if let Some(t) = self.title.take() {
            self.trail.push(Frame::Title(Box::new(t)));
        }
        let mut page = PersonPage::new(who);
        let (srv, data, net, id) = (
            self.srv.clone(),
            self.data.clone(),
            page.net.clone(),
            page.who.id.clone(),
        );
        page.tasks
            .push(glib::MainContext::default().spawn_local(async move {
                match srv
                    .client
                    .person(&srv.address, &srv.token, &srv.user_id, &id)
                    .await
                {
                    Ok(info) => net.borrow_mut().info = Some(info),
                    Err(Error::Unauthorized) => data.borrow_mut().session_ended = true,
                    Err(_) => {}
                }
            }));
        self.person = Some(page);
        self.screen = Screen::Person;
        self.focus_since = Instant::now();
        self.dirty = true;
    }

    /// Brings back the page under the one that was left (`GL-103`).
    pub fn restore(&mut self, f: Frame) {
        match f {
            Frame::Title(t) => {
                self.title = Some(*t);
                self.screen = Screen::Title;
                self.refresh_episodes();
            }
            Frame::Person(p) => {
                self.person = Some(*p);
                self.screen = Screen::Person;
            }
        }
        self.focus_since = Instant::now();
        self.dirty = true;
    }

    /// Takes what the network left for the page and asks for the pages the view needs.
    pub fn update_person(&mut self) {
        if self.screen != Screen::Person {
            return;
        }
        let (w, h) = self.design();
        let (cols, vis) = (grid_cols(w), view_rows(h));
        let (srv, data) = (self.srv.clone(), self.data.clone());
        let Some(p) = &mut self.person else { return };
        {
            let mut n = p.net.borrow_mut();
            if let Some(info) = n.info.take() {
                p.info = Some(info);
                self.dirty = true;
            }
            for (page, r) in std::mem::take(&mut n.pages) {
                self.dirty = true;
                match r {
                    Ok((items, total)) => {
                        if p.items.len() as u64 != total {
                            p.items.resize(total as usize, None);
                        }
                        p.total = Some(total);
                        for (i, it) in items.into_iter().enumerate() {
                            let at = (page * LIB_PAGE) as usize + i;
                            if at < p.items.len() {
                                p.items[at] = Some(it);
                            }
                        }
                        if page == 0 {
                            perf::mark("person_content", &total.to_string());
                        }
                    }
                    Err(e) => {
                        if page == 0 {
                            p.total = Some(0);
                            p.error = Some(e);
                        }
                    }
                }
            }
        }
        for page in pages_needed(p.top, vis, cols, p.total) {
            if !p.requested.insert(page) {
                continue;
            }
            let (srv, data, net, id) = (srv.clone(), data.clone(), p.net.clone(), p.who.id.clone());
            p.tasks
                .push(glib::MainContext::default().spawn_local(async move {
                    let r = srv
                        .client
                        .person_titles(&srv.address, &srv.token, &srv.user_id, &id, page * LIB_PAGE)
                        .await;
                    if matches!(r, Err(Error::Unauthorized)) {
                        data.borrow_mut().session_ended = true;
                    }
                    net.borrow_mut().pages.push((
                        page,
                        r.map_err(|e| format!("Can't load the titles: {}", e.describe(&srv.name))),
                    ));
                }));
        }
    }

    pub fn person_focus_desc(&self) -> String {
        match &self.person {
            Some(p) => format!("person card {}", p.card),
            None => String::new(),
        }
    }

    pub fn act_person(&mut self, a: Action) {
        let (w, h) = self.design();
        let (cols, vis) = (grid_cols(w), view_rows(h));
        let Some(p) = &mut self.person else {
            self.screen = Screen::Home;
            return;
        };
        let total = p.total.unwrap_or(0) as usize;
        match a {
            Action::Move(d) => {
                if total > 0
                    && let Some(i) = grid_step(p.card, total, cols, d)
                {
                    p.card = i;
                    p.top = top_for(p.top, i / cols, vis);
                }
                self.focus_since = Instant::now();
            }
            Action::Accept => {
                if let Some(item) = p.items.get(p.card).cloned().flatten() {
                    self.open_item(item);
                }
            }
            Action::Back => {
                self.person = None;
                match self.trail.pop() {
                    Some(f) => self.restore(f),
                    None => self.screen = Screen::Home,
                }
            }
            Action::Quit => self.quit = true,
            _ => {}
        }
    }

    pub fn draw_person(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32) {
        let Some(p) = &self.person else { return };
        let (cols, vis) = (grid_cols(w), view_rows(h));
        let _ = vis;
        let (who, info, total, card, top) = (p.who.clone(), p.info.clone(), p.total, p.card, p.top);
        let error = p.error.clone();
        let items: Vec<Option<Item>> = {
            let ytop = scroll_for(top);
            let r0 = (((ytop - ROWS_Y) / CELL_H).floor().max(0.0)) as usize;
            let first = r0 * cols;
            let last = ((r0 + view_rows(h) + 2) * cols).min(total.unwrap_or(0) as usize);
            (first..last)
                .map(|i| p.items.get(i).cloned().flatten())
                .collect()
        };
        let ytop = anim::follow(K_PERSON_Y, scroll_for(top));
        let lead = SIDE + ROOM;
        g.push_xf(1.0, 0.0, -ytop * s);
        let r = Rect::new(lead * s, TOP * s, PHOTO_W * s, PHOTO_H * s);
        let tag = info
            .as_ref()
            .and_then(|i| i.image_tag.clone())
            .or(who.image_tag.clone());
        let name = info.as_ref().map_or(who.name.as_str(), |i| i.name.as_str());
        self.person_photo(g, t, s, name, &who.id, tag.as_deref(), r, RADIUS * s, 96.0);
        let x0 = lead + PHOTO_W + 32.0;
        let tw = w - x0 - 48.0;
        let head = t.shape(name, 56.0 * s, 800, Some(tw * s), 2);
        t.draw(g, &head, x0 * s, TOP * s, TEXT);
        let mut y = TOP + head.height / s + 8.0;
        if let Some(info) = &info {
            let life = info.life_line();
            if !life.is_empty() {
                let sh = t.shape(&life, BODY * s, 700, Some(tw * s), 1);
                t.draw(g, &sh, x0 * s, y * s, SUBTEXT0);
                y += LINE + 12.0;
            }
            if !info.overview.is_empty() {
                let sh = t.shape_block(
                    &info.overview,
                    BODY * s,
                    400,
                    Some(tw * s),
                    BIO_LINES,
                    Flow::Paragraphs,
                );
                t.draw(g, &sh, x0 * s, y * s, TEXT);
            }
        }
        let hd = t.shape("Titles", ROW_TITLE * s, 800, None, 1);
        t.draw(g, &hd, lead * s, (ROWS_Y - 44.0) * s, TEXT);
        g.pop_xf();
        let x0 = grid_x0(w, cols);
        let loading = total.is_none();
        let r0 = (((scroll_for(top) - ROWS_Y) / CELL_H).floor().max(0.0)) as usize;
        let first = r0 * cols;
        let n_cells = if loading { cols * 2 } else { items.len() };
        let mut focused: Option<(Item, f32, f32)> = None;
        for k in 0..n_cells {
            let i = first + k;
            let (row, col) = (i / cols, i % cols);
            let cx = x0 + col as f32 * CELL_W + GRID_MARGIN.0;
            let cy = ROWS_Y + row as f32 * CELL_H - ytop + GRID_MARGIN.1;
            match items.get(k).cloned().flatten() {
                Some(it) => {
                    if i == card {
                        focused = Some((it, cx, cy));
                    } else {
                        self.card(g, t, s, &it, Kind::Poster, cx, cy, GRID_POSTER);
                    }
                }
                None => {
                    let r = Rect::new(cx * s, cy * s, GRID_POSTER.0 * s, GRID_POSTER.1 * s);
                    g.rrect(r, RADIUS * s, alpha(SURFACE0, 0.55), None);
                }
            }
        }
        if let Some((it, x, y)) = focused {
            let k = self.focus_scale();
            let (cw, ch) = GRID_POSTER;
            g.push_scale_about(k, (x + cw / 2.0) * s, (y + (ch + 58.0) / 2.0) * s);
            let r = Rect::new(x * s, y * s, cw * s, ch * s);
            let r = anim::ring(0x9_0000 + card as u64, r);
            g.glow(
                r.inflate(OUTLINE_GAP * s),
                RADIUS * s,
                GLOW * s,
                alpha(MAUVE, 0.5),
            );
            self.images.urgent = true;
            self.card(g, t, s, &it, Kind::Poster, x, y, GRID_POSTER);
            self.images.urgent = false;
            Self::ring(g, s, r, RADIUS);
            g.pop_xf();
        }
        if total == Some(0) {
            let (line, col) = match error {
                Some(e) => (e, RED),
                None => ("No titles in this library".to_owned(), SUBTEXT0),
            };
            let sh = t.shape(&line, BODY * s, 700, Some((w - 2.0 * lead) * s), 2);
            t.draw(g, &sh, lead * s, (ROWS_Y + 12.0 - ytop) * s, col);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_zero_shows_the_header_and_other_rows_scroll_it_away_in_whole_rows() {
        assert_eq!(top_for(0, 0, 2), 0);
        assert_eq!(top_for(0, 1, 2), 1, "row 1 is below the fold of the header");
        assert_eq!(top_for(1, 2, 2), 1);
        assert_eq!(top_for(1, 3, 2), 2);
        assert_eq!(top_for(3, 1, 2), 1);
        assert_eq!(
            top_for(1, 0, 2),
            0,
            "up to the first row brings the header back"
        );
        assert_eq!(scroll_for(0), 0.0);
        assert!(scroll_for(1) > ROWS_Y);
        assert_eq!(view_rows(720.0), 2);
    }

    #[test]
    fn pages_follow_the_view_and_the_total() {
        assert_eq!(pages_needed(0, 2, 7, None), [0]);
        assert_eq!(pages_needed(0, 2, 7, Some(130)), [0]);
        assert_eq!(
            pages_needed(10, 2, 7, Some(130)),
            [0],
            "rows 10 to 13 end at 97"
        );
        assert_eq!(
            pages_needed(11, 2, 7, Some(130)),
            [0, 1],
            "row 14 is item 98"
        );
        assert_eq!(pages_needed(13, 2, 7, Some(130)), [0, 1]);
        assert_eq!(pages_needed(0, 2, 7, Some(0)), [0]);
    }

    #[test]
    fn dropping_a_page_aborts_its_requests() {
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| {
            let done = Rc::new(std::cell::Cell::new(false));
            let mut p = PersonPage::new(Person::default());
            let d = done.clone();
            p.tasks.push(ctx.spawn_local(async move {
                glib::timeout_future(std::time::Duration::from_millis(50)).await;
                d.set(true);
            }));
            drop(p);
            let end = Instant::now() + std::time::Duration::from_millis(200);
            while Instant::now() < end {
                ctx.iteration(false);
            }
            assert!(!done.get(), "the aborted task never ran on");
            let mut q = PersonPage::new(Person::default());
            let d = done.clone();
            q.tasks.push(ctx.spawn_local(async move {
                glib::timeout_future(std::time::Duration::from_millis(50)).await;
                d.set(true);
            }));
            let end = Instant::now() + std::time::Duration::from_millis(200);
            while Instant::now() < end {
                ctx.iteration(false);
            }
            assert!(done.get(), "a kept page's task does run");
        })
        .unwrap();
    }
}
