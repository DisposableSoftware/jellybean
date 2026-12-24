//! Screens that sit on top of home and take text: search, add server, sign-in. A `Page` owns
//! its state and draws with the app's renderer; the app routes input to it while it is up
//! (`GL-50` to `GL-55`).

pub mod help;
pub mod search;
pub mod servers;
pub mod settings;
pub mod shell;
pub mod signin;
mod ui;

pub use shell::{Effect, Shell, error_buttons};

use crate::app::{self, App, Screen, Srv};
use crate::gfx::Gfx;
use crate::input::Action;
use crate::text::Text;
use crate::widgets::textfield::{EditKey, TextField};
use gtk::glib;
use jellybean::accounts::{self, Accounts, Server};
use jellybean::jellyfin::Client;
use jellybean::perf;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

/// What a page asks the app to do after it handled something.
pub enum Out {
    Stay,
    /// Leave the page: home is under it.
    Close,
    Goto(Box<dyn Page>),
    /// Ask `Quit Jellybean?` (`back` on a first screen).
    AskQuit,
    /// A session was saved: open home for this server.
    SignedIn(Srv),
    /// Open the server list over this first screen (`ACCT-22`).
    Switch,
}

pub trait Page {
    fn act(&mut self, app: &mut App, a: Action) -> Out;
    fn update(&mut self, _app: &mut App) -> Out {
        Out::Stay
    }
    fn draw(&mut self, app: &mut App, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32);
    /// The text field that has focus now, if one has.
    fn field(&mut self) -> Option<&mut TextField> {
        None
    }
    /// The focused field's text changed.
    fn changed(&mut self) {}
    fn animating(&self) -> bool {
        false
    }
    fn desc(&self) -> String;
}

/// The accounts and the one client every page shares.
pub struct Shared {
    pub client: Rc<Client>,
    pub accounts: RefCell<Accounts>,
    pub dir: PathBuf,
}

impl Shared {
    pub fn load() -> Rc<Self> {
        let dir = accounts::dir();
        let accounts = glib::MainContext::default().block_on(accounts::load(&dir));
        Rc::new(Self {
            client: Rc::new(Client::new(&accounts.device_id)),
            accounts: RefCell::new(accounts),
            dir,
        })
    }

    /// Writes `accounts.ini` in the background (`ACCT-15`).
    pub fn save(&self) {
        let (dir, copy) = (self.dir.clone(), self.accounts.borrow().clone());
        glib::MainContext::default().spawn_local(async move {
            if let Err(e) = accounts::save(&dir, &copy).await {
                eprintln!(
                    "jellybean-gl: accounts.ini was not written: {}",
                    e.message()
                );
            }
        });
    }

    pub fn srv(&self, server: &Server) -> Srv {
        let session = server.session.clone().unwrap_or_default();
        Srv {
            name: server.name.clone(),
            client: self.client.clone(),
            address: server.address.clone(),
            token: session.token,
            user_id: session.user_id,
        }
    }
}

pub enum Start {
    Home(Srv),
    Page(Box<dyn Page>),
}

/// The first screen from what is saved (`GL-55`, `ACCT-19`): the server in use, its home or,
/// without a session, its sign-in; with no server, `Add server`.
pub fn start(shared: &Rc<Shared>) -> Start {
    let server = shared.accounts.borrow().in_use().cloned();
    match server {
        Some(s) if s.session.is_some() => Start::Home(shared.srv(&s)),
        Some(s) => Start::Page(Box::new(signin::SignIn::new(shared.clone(), s, "", true))),
        None => Start::Page(Box::new(signin::AddServer::new(shared.clone()))),
    }
}

/// A `401` on the server in use: the token is dropped and sign-in is the only screen
/// (`ACCT-12`, `GL-55`).
pub fn session_ended(app: &mut App) {
    let Some(shared) = app.shared.clone() else {
        return;
    };
    let id = {
        let accts = shared.accounts.borrow();
        accts
            .servers
            .iter()
            .find(|s| s.address == app.srv.address)
            .map(|s| s.id.clone())
    };
    let Some(id) = id else { return };
    let mut server = {
        let mut accts = shared.accounts.borrow_mut();
        let Some(s) = accts.find_mut(&id) else { return };
        let before = s.clone();
        s.session = None;
        before
    };
    shared.save();
    perf::mark("session_ended", &server.name);
    let hint = server
        .session
        .take()
        .map(|s| s.user_name)
        .unwrap_or_default();
    app.home = None;
    perf::mark("page", "sign in");
    app.screen = Screen::Home;
    app.lib = None;
    app.page = Some(Box::new(
        signin::SignIn::new(shared, server, "Your session ended. Sign in again.", true)
            .with_user(&hint),
    ));
    app.dirty = true;
}

impl App {
    pub fn page_active(&self) -> bool {
        self.page.is_some() && self.screen == Screen::Home
    }

    /// The page is what the user sees and types into: no list of the shell over it.
    pub fn page_on_top(&self) -> bool {
        self.page_active() && (!self.shell.active() || self.shell.page_over)
    }

    /// A page opened from the server list is over it: the list gets no input and no frame.
    pub fn page_over_shell(&self) -> bool {
        self.page_active() && self.shell.page_over
    }

    fn apply_out(&mut self, out: Out) {
        self.dirty = true;
        self.focus_since = Instant::now();
        match out {
            Out::Stay => {}
            Out::Close => {
                self.page = None;
                self.shell.page_over = false;
            }
            Out::Switch => self.apply(Effect::OpenServers),
            Out::Goto(p) => {
                perf::mark("page", &p.desc());
                self.page = Some(p);
            }
            Out::AskQuit => self.quit_card = Some(0),
            Out::SignedIn(srv) => self.restart(srv),
        }
    }

    /// Runs `f` on the page with the page taken out of the app, so it can use the app.
    fn with_page<R>(&mut self, f: impl FnOnce(&mut Box<dyn Page>, &mut App) -> R) -> Option<R> {
        let mut p = self.page.take()?;
        let r = f(&mut p, self);
        if self.page.is_none() {
            self.page = Some(p);
        }
        Some(r)
    }

    /// Input for a page, or the quit card over it. True when it took the action.
    pub fn page_act(&mut self, a: Action) -> bool {
        if !self.page_active() {
            return false;
        }
        if let Some(i) = self.quit_card {
            let (card, quit) = app::quit_card_step(i, a);
            self.quit_card = card;
            self.quit |= quit;
            return true;
        }
        if let Some(out) = self.with_page(|p, app| p.act(app, a)) {
            self.apply_out(out);
        }
        true
    }

    pub fn page_update(&mut self) {
        if !self.page_active() {
            return;
        }
        if let Some(out) = self.with_page(|p, app| p.update(app))
            && !matches!(out, Out::Stay)
        {
            self.apply_out(out);
        }
    }

    pub fn page_draw(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32) {
        self.with_page(|p, app| p.draw(app, g, t, s, w, h));
        if let Some(i) = self.quit_card {
            App::panel(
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

    pub fn page_animating(&self) -> bool {
        self.page_active() && self.page.as_ref().is_some_and(|p| p.animating())
    }

    pub fn page_desc(&self) -> String {
        self.page.as_ref().map(|p| p.desc()).unwrap_or_default()
    }

    /// Whether typed text goes to a field now (`GL-51`).
    pub fn wants_text(&mut self) -> bool {
        self.page_on_top()
            && self.quit_card.is_none()
            && self.page.as_mut().is_some_and(|p| p.field().is_some())
    }

    /// Where the focused field is, in window px, for the input method's window.
    pub fn text_area(&mut self) -> Option<(i32, i32, u32, u32)> {
        let s = self.scale();
        let r = self.page.as_mut()?.field()?.area;
        Some((
            (r.x * s) as i32,
            (r.y * s) as i32,
            (r.w * s) as u32,
            (r.h * s) as u32,
        ))
    }

    fn edited(&mut self) {
        if let Some(p) = &mut self.page {
            p.changed();
        }
        self.dirty = true;
    }

    /// Committed text from SDL: typed, pasted, or from the input method or Steam's keyboard.
    pub fn text_input(&mut self, s: &str) {
        if !self.wants_text() {
            return;
        }
        if let Some(f) = self.page.as_mut().and_then(|p| p.field()) {
            f.insert(s);
        }
        self.edited();
    }

    pub fn text_composition(&mut self, s: &str) {
        if !self.wants_text() {
            return;
        }
        if let Some(f) = self.page.as_mut().and_then(|p| p.field()) {
            f.set_composition(s);
        }
        self.dirty = true;
    }

    /// An editing key. `paste` is the clipboard's text; the result is text for the clipboard.
    pub fn text_key(&mut self, k: EditKey, paste: &dyn Fn() -> String) -> Option<String> {
        if !self.wants_text() {
            return None;
        }
        let copied = {
            let f = self.page.as_mut().and_then(|p| p.field())?;
            if k == EditKey::Paste {
                f.insert(&paste());
                None
            } else {
                f.key(k)
            }
        };
        self.edited();
        copied
    }
}

/// The hint under a focused field in Game Mode (`GL-51`), or nothing.
pub fn steam_hint() -> Option<&'static str> {
    crate::widgets::textfield::steam_hint(&|k| std::env::var(k).ok())
}
