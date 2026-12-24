//! The app's own update (`GL-24`, `UPD-1` to `UPD-10`): a button on home and an update screen
//! over the shared `self_update::Updater`. The updater runs on the glib main context that the
//! SDL loop pumps every frame, so nothing here blocks.

use crate::gfx::{Gfx, Rect};
use crate::input::Action;
use crate::nav::Dir;
use crate::text::Text;
use crate::theme::*;
use gtk::glib;
use jellybean::self_update::{self, State, Updater};
use jellybean::{accounts, config, perf};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// What the home button says (`UPD-3`): nothing unless a release is offered or swapped in. The
/// version is the last one seen, so a failed update still offers itself again.
pub fn button_label(state: &State, version: Option<&str>) -> Option<String> {
    match state {
        State::Ready(v) => Some(format!("Restart for {v}")),
        State::Unsupported | State::UpToDate | State::Checking => None,
        State::Available(v) => Some(format!("Update to {v}")),
        State::Downloading(..) | State::Verifying | State::Failed(_) => {
            version.map(|v| format!("Update to {v}"))
        }
    }
}

/// The line under the title and the bar's fill (`UPD-4`, `UPD-8`).
pub fn status(state: &State) -> (String, f32) {
    match state {
        State::Downloading(done, total) if *total > 0 => (
            format!("Downloading… {} of {} MB", done >> 20, total >> 20),
            *done as f32 / *total as f32,
        ),
        State::Downloading(..) => ("Starting…".to_owned(), 0.0),
        State::Verifying => ("Checking the download…".to_owned(), 1.0),
        State::Ready(v) => (
            format!(
                "Jellybean {v} is ready. If Steam shows Jellybean as closed after the restart, open it again from the library."
            ),
            1.0,
        ),
        State::Failed(why) => (why.clone(), 0.0),
        _ => (String::new(), 0.0),
    }
}

/// The buttons of the update screen for `state`.
pub fn screen_buttons(state: &State) -> &'static [&'static str] {
    match state {
        State::Ready(_) => &["Restart now", "Later"],
        State::Failed(_) => &["Try again", "Close"],
        _ => &[],
    }
}

pub struct Update {
    shared: Arc<Mutex<Shared>>,
    worker: Option<glib::MainContext>,
    /// The update screen is open.
    pub open: bool,
    /// The home button has the focus.
    pub focus: bool,
    sel: usize,
    note: Option<String>,
    /// `Restart now` started the new copy: the app quits.
    pub restart: bool,
    playing: bool,
}

/// What the worker thread tells the screen.
struct Shared {
    state: State,
    version: Option<String>,
    changed: bool,
    restarted: Option<Result<(), String>>,
}

type Task = Option<glib::JoinHandle<()>>;

thread_local! {
    /// The updater and its running download, on the worker thread.
    static WORKER: RefCell<Option<(Rc<Updater>, Task)>> =
        const { RefCell::new(None) };
}

fn with_updater(f: impl FnOnce(&Rc<Updater>, &mut Task)) {
    WORKER.with(|w| {
        if let Some((u, task)) = w.borrow_mut().as_mut() {
            f(u, task);
        }
    });
}

impl Update {
    /// For the running AppImage and the real or test-hook release source (`UPD-1`, `UPD-2`).
    /// The updater lives on its own thread with its own glib main context: its downloads and
    /// its libsoup session never wait for a frame, and a frame never waits for them.
    pub fn new() -> Self {
        let (check, shared) = (
            config::get().check_updates,
            Arc::new(Mutex::new(Shared {
                state: State::Unsupported,
                version: None,
                changed: true,
                restarted: None,
            })),
        );
        let (tx, rx) = std::sync::mpsc::channel();
        let sh = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("update".into())
            .spawn(move || {
                let ctx = glib::MainContext::new();
                let _ = ctx.with_thread_default(|| {
                    let updater = Updater::new(
                        self_update::Source::real(),
                        self_update::running_appimage(),
                        accounts::dir(),
                        env!("CARGO_PKG_VERSION"),
                        check,
                    );
                    let sh2 = sh.clone();
                    updater.subscribe(move |s| {
                        let mut g = sh2.lock().unwrap();
                        if let State::Available(v) | State::Ready(v) = s {
                            g.version = Some(v.clone());
                        }
                        g.state = s.clone();
                        g.changed = true;
                        true
                    });
                    WORKER.with(|w| *w.borrow_mut() = Some((updater, None)));
                    let main_loop = glib::MainLoop::new(Some(&ctx), false);
                    let _ = tx.send(ctx.clone());
                    main_loop.run();
                });
            });
        let worker = spawned.ok().and_then(|_| rx.recv().ok());
        Self::build(shared, worker)
    }

    fn build(shared: Arc<Mutex<Shared>>, worker: Option<glib::MainContext>) -> Self {
        Self {
            shared,
            worker,
            open: false,
            focus: false,
            sel: 0,
            note: None,
            restart: false,
            playing: false,
        }
    }

    /// Runs `f` on the worker thread.
    fn tell(&self, f: impl FnOnce(&Rc<Updater>, &mut Task) + Send + 'static) {
        if let Some(ctx) = &self.worker {
            ctx.invoke(move || with_updater(f));
        }
    }

    /// Housekeeping and the check at start (`UPD-2`, `UPD-6`).
    pub fn start(&self) {
        self.tell(|u, _| {
            let ctx = glib::MainContext::ref_thread_default();
            let tidy = u.clone();
            ctx.spawn_local(async move { tidy.tidy().await });
            let check = u.clone();
            ctx.spawn_local(async move { check.check(false).await });
        });
    }

    /// The player is open or not (`UPD-10`); true when something changed on screen since.
    pub fn sync(&mut self, playing: bool) -> bool {
        if playing != self.playing {
            self.playing = playing;
            self.tell(move |u, _| u.set_playing(playing));
        }
        let mut g = self.shared.lock().unwrap();
        match g.restarted.take() {
            Some(Ok(())) => {
                perf::mark("update_restart", "");
                self.restart = true;
            }
            Some(Err(e)) => self.note = Some(format!("Could not restart: {e}")),
            None => {}
        }
        std::mem::replace(&mut g.changed, false)
    }

    pub fn state(&self) -> State {
        self.shared.lock().unwrap().state.clone()
    }

    fn version(&self) -> Option<String> {
        self.shared.lock().unwrap().version.clone()
    }

    /// The row of settings under `Updates` (`UPD-3`): the same label as the home button and
    /// whether `accept` opens the update screen, or the state line, or nothing.
    pub fn settings_row(&self) -> Option<(String, bool)> {
        if let Some(l) = self.label() {
            return Some((l, true));
        }
        match self.state() {
            State::UpToDate => Some((
                format!("Jellybean {} is up to date", env!("CARGO_PKG_VERSION")),
                false,
            )),
            State::Checking => Some(("Checking\u{2026}".to_owned(), false)),
            _ => None,
        }
    }

    pub fn label(&self) -> Option<String> {
        button_label(&self.state(), self.version().as_deref())
    }

    /// Takes the key when the screen is open or the button has the focus, or moves the focus to
    /// the button (`up` from the first home row). True when it did.
    pub fn act(&mut self, a: Action, first_row: bool) -> bool {
        if self.open {
            self.act_screen(a);
            return true;
        }
        if self.label().is_none() {
            self.focus = false;
            return false;
        }
        if self.focus {
            match a {
                Action::Accept => self.show(),
                Action::Move(Dir::Down) | Action::Back => self.focus = false,
                Action::Quit => return false,
                _ => {}
            }
            return true;
        }
        if first_row && a == Action::Move(Dir::Up) {
            self.focus = true;
            return true;
        }
        false
    }

    /// Opens the update screen from settings (`UPD-3`).
    pub fn open_screen(&mut self) {
        if self.label().is_some() {
            self.show();
        }
    }

    fn show(&mut self) {
        self.open = true;
        self.sel = 0;
        self.note = None;
        if matches!(self.state(), State::Available(_) | State::Failed(_)) {
            self.begin();
        }
    }

    fn begin(&mut self) {
        perf::mark("update_start", "");
        self.tell(|u, task| {
            let u = u.clone();
            *task = Some(
                glib::MainContext::ref_thread_default().spawn_local(async move {
                    u.update().await;
                }),
            );
        });
    }

    fn act_screen(&mut self, a: Action) {
        let state = self.state();
        let buttons = screen_buttons(&state);
        match a {
            Action::Back => match state {
                State::Downloading(..) => {
                    let back = self.version();
                    let to = back.map_or(State::UpToDate, State::Available);
                    {
                        let mut g = self.shared.lock().unwrap();
                        g.state = to.clone();
                        g.changed = true;
                    }
                    self.tell(move |u, task| {
                        if let Some(t) = task.take() {
                            t.abort();
                        }
                        u.set(to);
                    });
                    perf::mark("update_cancel", "");
                    self.open = false;
                }
                State::Verifying => {}
                _ => self.open = false,
            },
            Action::Move(Dir::Left) => self.sel = self.sel.saturating_sub(1),
            Action::Move(Dir::Right) => self.sel = (self.sel + 1).min(buttons.len().max(1) - 1),
            Action::Accept => match buttons.get(self.sel).copied() {
                Some("Restart now") => {
                    let sh = self.shared.clone();
                    self.tell(move |u, _| {
                        let r = u.restart();
                        sh.lock().unwrap().restarted = Some(r);
                    });
                }
                Some("Try again") => {
                    self.sel = 0;
                    self.begin();
                }
                Some(_) => self.open = false,
                None => {}
            },
            _ => {}
        }
        if buttons.len() <= self.sel {
            self.sel = 0;
        }
    }

    /// The home button (`UPD-3`), top right over the hero.
    pub fn draw_button(&self, g: &mut Gfx, t: &mut Text, s: f32, w: f32) {
        let Some(label) = self.label() else { return };
        let sh = t.shape(&label, BODY * s, 700, None, 1);
        let (bw, bh) = (sh.width + 48.0 * s, 48.0 * s);
        let r = Rect::new(w * s - SIDE_PX * s - bw, 24.0 * s, bw, bh);
        button(g, t, s, r, &sh, true, self.focus);
    }

    /// The update screen over home (`UPD-4`, `UPD-8`).
    pub fn draw_screen(&self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32) {
        if !self.open {
            return;
        }
        let state = self.state();
        let (line, frac) = status(&state);
        let line = match &self.note {
            Some(n) => format!("{line}\n{n}"),
            None => line,
        };
        g.rrect(
            Rect::new(0.0, 0.0, w * s, h * s),
            0.0,
            alpha(BASE, 0.9),
            None,
        );
        let (cw, pad) = (760.0, 40.0);
        let inner = (cw - 2.0 * pad) * s;
        let head = t.shape("Updating Jellybean", HEADING * s, 800, Some(inner), 1);
        let body = t.shape(&line, BODY * s, 400, Some(inner), 6);
        let buttons = screen_buttons(&state);
        let (bar_h, btn_h) = (12.0, 64.0);
        let mut ch = pad + HEADING * 1.25 + 16.0 + body.height / s + 24.0 + bar_h + pad;
        if !buttons.is_empty() {
            ch += 32.0 + btn_h;
        }
        let card = Rect::new((w - cw) / 2.0 * s, (h - ch) / 2.0 * s, cw * s, ch * s);
        g.rrect(card, 24.0 * s, MANTLE, None);
        let x = card.x + pad * s;
        let mut y = card.y + pad * s;
        t.draw(g, &head, x, y, TEXT);
        y += (HEADING * 1.25 + 16.0) * s;
        t.draw(g, &body, x, y, SUBTEXT0);
        y += body.height + 24.0 * s;
        let bar = Rect::new(x, y, inner, bar_h * s);
        g.rrect(bar, bar_h / 2.0 * s, SURFACE0, None);
        if frac > 0.0 {
            let fill = Rect::new(bar.x, bar.y, (bar.w * frac.min(1.0)).max(bar.h), bar.h);
            g.rrect(fill, bar_h / 2.0 * s, MAUVE, None);
        }
        y += (bar_h + 32.0) * s;
        let mut bx = x;
        for (i, label) in buttons.iter().enumerate() {
            let sh = t.shape(label, BODY * s, 700, None, 1);
            let r = Rect::new(bx, y, sh.width + 80.0 * s, btn_h * s);
            button(g, t, s, r, &sh, i == 0, i == self.sel);
            bx += r.w + 16.0 * s;
        }
    }
}

const SIDE_PX: f32 = 32.0;

fn button(
    g: &mut Gfx,
    t: &mut Text,
    s: f32,
    r: Rect,
    sh: &crate::text::Shaped,
    primary: bool,
    focused: bool,
) {
    let fill = if primary {
        MAUVE
    } else if focused {
        SURFACE1
    } else {
        SURFACE0
    };
    if focused {
        g.glow(
            r.inflate(OUTLINE_GAP * s),
            16.0 * s,
            GLOW * s,
            alpha(MAUVE, 0.5),
        );
    }
    g.rrect(r, 16.0 * s, fill, None);
    t.draw(
        g,
        sh,
        r.cx() - sh.width / 2.0,
        r.cy() - sh.height / 2.0,
        if primary { BASE } else { TEXT },
    );
    if focused {
        g.rrect(
            r.inflate((OUTLINE_GAP + OUTLINE) * s),
            (16.0 + OUTLINE_GAP + OUTLINE) * s,
            [0.0; 4],
            Some((OUTLINE * s, MAUVE)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(state: State) -> Update {
        let u = Update::build(
            Arc::new(Mutex::new(Shared {
                state: State::UpToDate,
                version: None,
                changed: false,
                restarted: None,
            })),
            None,
        );
        put(&u, state);
        u
    }

    fn put(u: &Update, state: State) {
        let mut g = u.shared.lock().unwrap();
        if let State::Available(v) | State::Ready(v) = &state {
            g.version = Some(v.clone());
        }
        g.state = state;
    }

    /// `GL-24`, `UPD-3`: the button's words in each state.
    #[test]
    fn the_button_says_update_or_restart_and_nothing_otherwise() {
        let l = |s, v| button_label(&s, v);
        assert_eq!(l(State::Unsupported, None), None);
        assert_eq!(l(State::UpToDate, None), None);
        assert_eq!(l(State::Checking, Some("0.9.0")), None);
        assert_eq!(
            l(State::Available("0.9.0".into()), None),
            Some("Update to 0.9.0".into())
        );
        assert_eq!(
            l(State::Ready("0.9.0".into()), None),
            Some("Restart for 0.9.0".into())
        );
        assert_eq!(
            l(State::Failed("x".into()), Some("0.9.0")),
            Some("Update to 0.9.0".into())
        );
        assert_eq!(l(State::Failed("x".into()), None), None);
    }

    /// `UPD-4`, `UPD-8`: the screen's line, bar and buttons.
    #[test]
    fn the_screen_shows_progress_the_check_and_the_restart_choice() {
        let (line, f) = status(&State::Downloading(50 << 20, 100 << 20));
        assert_eq!(line, "Downloading… 50 of 100 MB");
        assert!((f - 0.5).abs() < 1e-6);
        assert_eq!(status(&State::Downloading(0, 0)).0, "Starting…");
        assert_eq!(status(&State::Verifying).0, "Checking the download…");
        assert!(
            status(&State::Ready("0.9.0".into()))
                .0
                .contains("0.9.0 is ready")
        );
        assert_eq!(
            screen_buttons(&State::Ready("0.9.0".into())),
            ["Restart now", "Later"]
        );
        assert!(screen_buttons(&State::Downloading(1, 2)).is_empty());
        assert_eq!(
            status(&State::Failed("Could not update".into())).0,
            "Could not update"
        );
    }

    /// `UPD-3`: `up` from the first row reaches the button, `down` and `back` leave it, and
    /// with nothing to offer no key is taken.
    #[test]
    fn up_reaches_the_button_only_when_there_is_one() {
        let mut none = up(State::UpToDate);
        assert!(!none.act(Action::Move(Dir::Up), true));
        assert!(!none.focus);

        let mut u = up(State::Available("0.9.0".into()));
        assert!(
            !u.act(Action::Move(Dir::Up), false),
            "only from the first row"
        );
        assert!(u.act(Action::Move(Dir::Up), true));
        assert!(u.focus);
        assert!(u.act(Action::Move(Dir::Left), true), "sideways stays");
        assert!(u.focus);
        assert!(u.act(Action::Back, true));
        assert!(!u.focus, "back leaves the button, it does not quit");
        assert!(u.act(Action::Move(Dir::Up), true));
        assert!(u.act(Action::Move(Dir::Down), true));
        assert!(!u.focus);
    }

    /// `UPD-8`: with the file swapped in `accept` is `Restart now`, `Later` closes and leaves
    /// the button as `Restart for`.
    #[test]
    fn later_closes_the_screen_and_the_button_stays() {
        let mut u = up(State::Ready("0.9.0".into()));
        assert_eq!(u.label().as_deref(), Some("Restart for 0.9.0"));
        assert!(u.act(Action::Move(Dir::Up), true));
        assert!(u.act(Action::Accept, true));
        assert!(u.open);
        assert!(u.act(Action::Move(Dir::Right), true));
        assert!(
            u.act(Action::Move(Dir::Right), true),
            "no further than Later"
        );
        assert!(u.act(Action::Accept, true));
        assert!(!u.open && !u.restart);
        assert_eq!(u.label().as_deref(), Some("Restart for 0.9.0"));
    }

    /// `UPD-4`: `back` while the file downloads cancels and offers the update again; while it
    /// is checked `back` waits.
    #[test]
    fn back_cancels_a_download_and_waits_for_the_check() {
        let mut u = up(State::Available("0.9.0".into()));
        put(&u, State::Downloading(1 << 20, 10 << 20));
        u.open = true;
        assert!(u.act(Action::Back, false));
        assert!(!u.open);
        assert_eq!(u.state(), State::Available("0.9.0".into()));

        put(&u, State::Verifying);
        u.open = true;
        u.act(Action::Back, false);
        assert!(u.open, "the check and the swap are not cut off");
    }
}
