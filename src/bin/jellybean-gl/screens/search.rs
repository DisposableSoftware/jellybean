//! Search (`GL-52`, `BRW-10`): one text field and the results below it. The query runs
//! once, 400 ms after the last change, and an older answer never replaces a newer one.

use super::{Out, Page, steam_hint};
use crate::app::{App, CELL_H, CELL_W, Kind, SIDE, grid_cols, grid_step, grid_x0, snap_top};
use crate::gfx::{Gfx, Rect};
use crate::input::Action;
use crate::nav::Dir;
use crate::text::Text;
use crate::theme::*;
use crate::widgets::{focus_glow, focus_ring, textfield::FIELD_H, textfield::TextField};
use gtk::glib;
use jellybean::jellyfin::{Error, Item};
use jellybean::perf;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const DEBOUNCE: Duration = Duration::from_millis(400);
const HEAD: f32 = 88.0;
const HINT_H: f32 = 24.0;

/// The term to ask for: the text trimmed, or nothing when it is blank.
pub fn term_of(text: &str) -> Option<String> {
    let t = text.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Focus {
    Field,
    Grid,
}

#[derive(Clone, PartialEq, Debug)]
enum Status {
    Idle,
    Loading,
    Done,
    Failed(String),
}

#[derive(Default)]
struct Answer {
    seq: u64,
    result: Option<Result<Vec<Item>, Error>>,
}

pub struct Search {
    field: TextField,
    focus: Focus,
    card: usize,
    top: usize,
    items: Vec<Item>,
    due: Option<Instant>,
    asked: String,
    seq: u64,
    net: Rc<RefCell<Answer>>,
    status: Status,
}

impl Search {
    pub fn new() -> Self {
        Self {
            field: TextField::new("Search movies, shows and episodes"),
            focus: Focus::Field,
            card: 0,
            top: 0,
            items: Vec::new(),
            due: None,
            asked: String::new(),
            seq: 0,
            net: Rc::default(),
            status: Status::Idle,
        }
    }

    /// The term to request now, when the quiet time has passed and the term is new.
    fn poll_due(&mut self, now: Instant) -> Option<String> {
        let due = self.due?;
        if now < due {
            return None;
        }
        self.due = None;
        let term = term_of(self.field.text()).unwrap_or_default();
        if term == self.asked {
            return None;
        }
        self.asked.clone_from(&term);
        self.seq += 1;
        if term.is_empty() {
            self.items.clear();
            self.status = Status::Idle;
            return None;
        }
        self.status = Status::Loading;
        Some(term)
    }

    /// An answer is kept only if it is for the latest request.
    fn accept(&mut self, seq: u64, result: Result<Vec<Item>, Error>) -> bool {
        if seq != self.seq {
            return false;
        }
        match result {
            Ok(items) => {
                self.items = items;
                self.status = Status::Done;
            }
            Err(e) => {
                self.items.clear();
                self.status = Status::Failed(e.describe("the server"));
            }
        }
        self.card = 0;
        self.top = 0;
        true
    }

    fn head(&self) -> f32 {
        HEAD + if self.hint_shown() { HINT_H } else { 0.0 }
    }

    fn hint_shown(&self) -> bool {
        self.focus == Focus::Field && steam_hint().is_some()
    }

    fn fire(&self, app: &App, term: String) {
        perf::mark("search", &term);
        let (srv, net, seq) = (app.srv.clone(), self.net.clone(), self.seq);
        glib::MainContext::default().spawn_local(async move {
            let r = srv
                .client
                .search(&srv.address, &srv.token, &srv.user_id, &term)
                .await;
            let mut n = net.borrow_mut();
            if n.seq <= seq {
                *n = Answer {
                    seq,
                    result: Some(r),
                };
            }
        });
    }
}

impl Page for Search {
    fn act(&mut self, app: &mut App, a: Action) -> Out {
        let (w, h) = (
            app.width as f32 / app.scale(),
            app.height as f32 / app.scale(),
        );
        let (cols, total) = (grid_cols(w), self.items.len());
        let vis = (((h - self.head() - 8.0) / CELL_H).floor() as usize).max(1);
        match (self.focus, a) {
            (_, Action::Back) => return Out::Close,
            (_, Action::Quit) => app.quit = true,
            (Focus::Field, Action::Move(Dir::Left)) => {
                self.field
                    .key(crate::widgets::textfield::EditKey::Left(false));
            }
            (Focus::Field, Action::Move(Dir::Right)) => {
                self.field
                    .key(crate::widgets::textfield::EditKey::Right(false));
            }
            (Focus::Field, Action::Move(Dir::Down) | Action::Accept) if total > 0 => {
                self.focus = Focus::Grid;
            }
            (Focus::Grid, Action::Move(d)) => match grid_step(self.card, total, cols, d) {
                Some(i) => {
                    self.card = i;
                    self.top = snap_top(self.top, i / cols, vis);
                }
                None => self.focus = Focus::Field,
            },
            (Focus::Grid, Action::Accept) => {
                if let Some(item) = self.items.get(self.card).cloned() {
                    app.open_item(item);
                }
            }
            _ => {}
        }
        Out::Stay
    }

    fn update(&mut self, app: &mut App) -> Out {
        if let Some(term) = self.poll_due(Instant::now()) {
            self.fire(app, term);
            app.dirty = true;
        }
        let answer = {
            let mut n = self.net.borrow_mut();
            n.result.take().map(|r| (n.seq, r))
        };
        if let Some((seq, r)) = answer {
            if matches!(r, Err(Error::Unauthorized)) {
                app.data.borrow_mut().session_ended = true;
            }
            if self.accept(seq, r) {
                perf::mark("search_results", &self.items.len().to_string());
                app.dirty = true;
            }
        }
        Out::Stay
    }

    fn field(&mut self) -> Option<&mut TextField> {
        (self.focus == Focus::Field).then_some(&mut self.field)
    }

    fn changed(&mut self) {
        self.due = Some(Instant::now() + DEBOUNCE);
    }

    fn animating(&self) -> bool {
        self.focus == Focus::Field || self.due.is_some()
    }

    fn desc(&self) -> String {
        match self.focus {
            Focus::Field => "search field".to_owned(),
            Focus::Grid => format!("search card {} top {}", self.card, self.top),
        }
    }

    fn draw(&mut self, app: &mut App, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32) {
        let head = self.head();
        let cols = grid_cols(w);
        let vis = (((h - head - 8.0) / CELL_H).floor() as usize).max(1);
        let x0 = grid_x0(w, cols);
        let on_field = self.focus == Focus::Field;
        let field_r = Rect::new(SIDE + ROOM, 12.0, w - 2.0 * (SIDE + ROOM), FIELD_H);
        let fp = Rect::new(field_r.x * s, field_r.y * s, field_r.w * s, field_r.h * s);
        if on_field {
            focus_glow(g, s, fp, RADIUS);
        }
        self.field.draw(g, t, s, field_r, on_field);
        if self.hint_shown()
            && let Some(hint) = steam_hint()
        {
            let sh = t.shape(hint, 16.0 * s, 400, None, 1);
            t.draw(g, &sh, fp.x + 8.0 * s, fp.bottom() + 6.0 * s, SUBTEXT0);
        }

        let view = Rect::new(0.0, head * s, w * s, (h - head) * s);
        g.push_clip(view);
        let ytop = crate::anim::follow(crate::app::K_LIST_Y + 4, self.top as f32 * CELL_H);
        let r0 = (ytop / CELL_H).floor().max(0.0) as usize;
        let first = r0 * cols;
        let last = ((r0 + vis + 2) * cols).min(self.items.len());
        let mut focused: Option<(Item, f32, f32)> = None;
        for i in first..last {
            let (row, col) = (i / cols, i % cols);
            let cx = x0 + col as f32 * CELL_W + crate::theme::GRID_MARGIN.0;
            let cy = head + row as f32 * CELL_H - ytop + crate::theme::GRID_MARGIN.1;
            let it = self.items[i].clone();
            if self.focus == Focus::Grid && i == self.card {
                focused = Some((it, cx, cy));
            } else {
                app.card(g, t, s, &it, Kind::Poster, cx, cy, GRID_POSTER);
            }
        }
        if let Some((it, x, y)) = focused {
            let (cw, ch) = GRID_POSTER;
            let k = app.focus_scale();
            g.push_scale_about(k, (x + cw / 2.0) * s, (y + (ch + 58.0) / 2.0) * s);
            let p = Rect::new(x * s, y * s, cw * s, ch * s);
            focus_glow(g, s, p, RADIUS);
            app.images.urgent = true;
            app.card(g, t, s, &it, Kind::Poster, x, y, GRID_POSTER);
            app.images.urgent = false;
            focus_ring(g, s, p, RADIUS);
            g.pop_xf();
        }
        g.pop_clip();

        if self.items.is_empty() {
            let line = match &self.status {
                Status::Idle => "Type to search".to_owned(),
                Status::Loading => "Searching".to_owned(),
                Status::Done => format!("Nothing found for \u{201c}{}\u{201d}", self.asked),
                Status::Failed(e) => e.clone(),
            };
            let sh = t.shape(&line, HEADING * s, 800, Some((w - 128.0) * s), 1);
            t.draw(
                g,
                &sh,
                w * s / 2.0 - sh.width / 2.0,
                (head + (h - head) / 3.0) * s,
                SUBTEXT0,
            );
        }
        // The field's ring is the last thing drawn (`GL-10`).
        if on_field {
            focus_ring(g, s, fp, RADIUS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(s: &mut Search, text: &str, at: Instant) {
        s.field.set_text(text);
        s.due = Some(at + DEBOUNCE);
    }

    #[test]
    fn the_term_is_the_trimmed_text_and_blank_is_none() {
        assert_eq!(term_of("  alien "), Some("alien".to_owned()));
        assert_eq!(term_of("   "), None);
        assert_eq!(term_of(""), None);
    }

    #[test]
    fn three_keystrokes_inside_the_quiet_time_make_one_request() {
        let mut s = Search::new();
        let t0 = Instant::now();
        let mut asked = Vec::new();
        for (i, text) in ["a", "al", "ali"].iter().enumerate() {
            let at = t0 + Duration::from_millis(100 * i as u64);
            typed(&mut s, text, at);
            asked.extend(s.poll_due(at + Duration::from_millis(50)));
        }
        assert!(asked.is_empty(), "still typing");
        let at = t0 + Duration::from_millis(200);
        assert_eq!(
            s.poll_due(at + DEBOUNCE + Duration::from_millis(1)),
            Some("ali".to_owned())
        );
        assert_eq!(s.poll_due(at + Duration::from_secs(5)), None, "asked once");
    }

    #[test]
    fn the_same_term_is_not_asked_twice_and_a_blank_one_clears_the_results() {
        let mut s = Search::new();
        let t0 = Instant::now();
        typed(&mut s, "alien", t0);
        assert!(s.poll_due(t0 + DEBOUNCE).is_some());
        s.accept(s.seq, Ok(vec![Item::default()]));
        typed(&mut s, "alien ", t0);
        assert_eq!(s.poll_due(t0 + DEBOUNCE), None, "trimmed: the same term");
        assert_eq!(s.items.len(), 1);
        typed(&mut s, "  ", t0);
        assert_eq!(s.poll_due(t0 + DEBOUNCE), None);
        assert!(s.items.is_empty());
        assert_eq!(s.status, Status::Idle);
    }

    #[test]
    fn an_older_answer_never_replaces_a_newer_one() {
        let mut s = Search::new();
        let t0 = Instant::now();
        typed(&mut s, "al", t0);
        s.poll_due(t0 + DEBOUNCE);
        let first = s.seq;
        typed(&mut s, "alien", t0);
        s.poll_due(t0 + DEBOUNCE);
        assert!(s.seq > first);
        let item = Item {
            name: "Alien".into(),
            ..Item::default()
        };
        assert!(s.accept(s.seq, Ok(vec![item])));
        assert!(!s.accept(first, Ok(vec![Item::default(), Item::default()])));
        assert_eq!(s.items.len(), 1, "the late answer for `al` was dropped");
    }

    #[test]
    fn a_failure_is_a_line_and_no_results() {
        let mut s = Search::new();
        let t0 = Instant::now();
        typed(&mut s, "x", t0);
        s.poll_due(t0 + DEBOUNCE);
        s.accept(s.seq, Err(Error::Unreachable));
        assert!(matches!(s.status, Status::Failed(_)));
        assert!(s.items.is_empty());
    }
}
