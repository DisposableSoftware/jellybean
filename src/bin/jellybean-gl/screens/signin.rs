//! Add server and sign-in (`GL-53`, `GL-54`, `GL-55`): the discovery list, the address field,
//! Quick Connect and the password form, drawn with the app's renderer.

use super::{Out, Page, Shared, steam_hint};
use crate::app::{App, SIDE};
use crate::gfx::{Gfx, Rect};
use crate::input::Action;
use crate::nav::Dir;
use crate::text::Text;
use crate::theme::*;
use crate::widgets::textfield::{EditKey, FIELD_H, TextField};
use crate::widgets::{button, focus_glow, focus_ring};
use gtk::glib;
use jellybean::accounts::{Server, Session};
use jellybean::discovery::{self, Found};
use jellybean::jellyfin::{Auth, Error};
use jellybean::perf;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

const COL_W: f32 = 560.0;
const BTN_H: f32 = 56.0;

fn col_x(w: f32) -> f32 {
    (w - COL_W) / 2.0
}

fn px(r: Rect, s: f32) -> Rect {
    Rect::new(r.x * s, r.y * s, r.w * s, r.h * s)
}

fn title(g: &mut Gfx, t: &mut Text, s: f32, w: f32, text: &str) {
    let sh = t.shape(text, HEADING * s, 800, Some((COL_W) * s), 1);
    t.draw(g, &sh, col_x(w) * s, 40.0 * s, TEXT);
}

fn note(g: &mut Gfx, t: &mut Text, s: f32, w: f32, y: f32, text: &str, lines: usize) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let sh = t.shape(text, BODY * s, 400, Some(COL_W * s), lines);
    t.draw(g, &sh, col_x(w) * s, y * s, SUBTEXT0);
    sh.height / s
}

fn abort_all(tasks: &mut Vec<glib::JoinHandle<()>>) {
    for t in tasks.drain(..) {
        t.abort();
    }
}

fn step(focus: usize, n: usize, a: Action) -> Option<usize> {
    match a {
        Action::Move(Dir::Down) => Some((focus + 1).min(n.saturating_sub(1))),
        Action::Move(Dir::Up) => Some(focus.saturating_sub(1)),
        _ => None,
    }
}

// ---------------------------------------------------------------- Add server

#[derive(Default)]
struct Probe {
    found: Option<Vec<Found>>,
}

pub struct AddServer {
    shared: Rc<Shared>,
    /// Opened from the server list: `back` returns to it (`ACCT-1`).
    from_list: bool,
    found: Vec<Found>,
    looked: bool,
    focus: usize,
    net: Rc<RefCell<Probe>>,
    tasks: Vec<glib::JoinHandle<()>>,
}

impl AddServer {
    pub fn new(shared: Rc<Shared>) -> Self {
        let net: Rc<RefCell<Probe>> = Rc::default();
        let target = std::env::var("JELLYBEAN_DISCOVERY_TARGET")
            .unwrap_or_else(|_| format!("255.255.255.255:{}", discovery::PORT));
        let n2 = net.clone();
        let task = glib::MainContext::default().spawn_local(async move {
            loop {
                let found = discovery::probe(&target, Duration::from_millis(1500)).await;
                n2.borrow_mut().found = Some(found);
                glib::timeout_future(Duration::from_secs(5)).await;
            }
        });
        Self {
            shared,
            from_list: false,
            found: Vec::new(),
            looked: false,
            focus: 0,
            net,
            tasks: vec![task],
        }
    }

    pub fn over_list(mut self) -> Self {
        self.from_list = true;
        self
    }

    /// `Switch server` on a first screen when a server is saved (`ACCT-22`).
    fn has_switch(&self) -> bool {
        !self.from_list && !self.shared.accounts.borrow().servers.is_empty()
    }

    fn rows(&self, w: f32) -> Vec<Rect> {
        let first = self
            .focus
            .saturating_sub(3)
            .min(self.found.len().saturating_sub(3));
        let mut y = 150.0;
        let mut out = Vec::new();
        let extra = usize::from(self.has_switch());
        for i in 0..=self.found.len() + extra {
            if i < first || i > first + 3 && i < self.found.len() {
                out.push(Rect::new(0.0, -1000.0, 0.0, 0.0));
                continue;
            }
            let h = if i < self.found.len() { 64.0 } else { BTN_H };
            out.push(Rect::new(col_x(w), y, COL_W, h));
            y += h + 12.0;
        }
        out
    }
}

impl Drop for AddServer {
    fn drop(&mut self) {
        abort_all(&mut self.tasks);
    }
}

impl Page for AddServer {
    fn act(&mut self, _app: &mut App, a: Action) -> Out {
        let n = self.found.len() + 1 + usize::from(self.has_switch());
        if let Some(f) = step(self.focus, n, a) {
            self.focus = f;
            return Out::Stay;
        }
        match a {
            Action::Back | Action::Quit if self.from_list => return Out::Close,
            Action::Back | Action::Quit => return Out::AskQuit,
            Action::Accept if self.focus == self.found.len() => {
                return Out::Goto(Box::new(
                    EnterAddress::new(self.shared.clone()).list(self.from_list),
                ));
            }
            Action::Accept if self.focus > self.found.len() => return Out::Switch,
            Action::Accept => {
                let f = self.found[self.focus].clone();
                let server = {
                    let mut accts = self.shared.accounts.borrow_mut();
                    let i = accts.add(&f.id, &f.name, &f.address);
                    accts.servers[i].clone()
                };
                self.shared.save();
                perf::mark("server_added", &f.address);
                return Out::Goto(Box::new(
                    SignIn::new(self.shared.clone(), server, "", false).list(self.from_list),
                ));
            }
            _ => {}
        }
        Out::Stay
    }

    fn update(&mut self, app: &mut App) -> Out {
        let Some(found) = self.net.borrow_mut().found.take() else {
            return Out::Stay;
        };
        let saved: Vec<String> = self
            .shared
            .accounts
            .borrow()
            .servers
            .iter()
            .map(|s| s.id.clone())
            .collect();
        let tail = self.focus.checked_sub(self.found.len());
        self.found = found
            .into_iter()
            .filter(|f| !saved.contains(&f.id))
            .collect();
        self.looked = true;
        perf::mark("discovery", &self.found.len().to_string());
        self.focus = match tail {
            Some(t) => self.found.len() + t,
            None => self.focus.min(self.found.len()),
        };
        app.dirty = true;
        Out::Stay
    }

    fn desc(&self) -> String {
        format!("add server {}", self.focus)
    }

    fn draw(&mut self, _app: &mut App, g: &mut Gfx, t: &mut Text, s: f32, w: f32, _h: f32) {
        title(g, t, s, w, "Add server");
        let line = match (self.looked, self.found.is_empty()) {
            (false, _) => "Looking for servers on this network",
            (true, true) => "No new servers found on this network.",
            (true, false) => "Found on this network:",
        };
        note(g, t, s, w, 98.0, line, 1);
        let rects = self.rows(w);
        let mut ring = None;
        for (i, r) in rects.iter().enumerate() {
            if r.h == 0.0 {
                continue;
            }
            let p = px(*r, s);
            let on = i == self.focus;
            if on {
                focus_glow(g, s, p, 16.0);
                ring = Some(p);
            }
            if i < self.found.len() {
                g.rrect(p, 16.0 * s, if on { SURFACE1 } else { SURFACE0 }, None);
                let f = &self.found[i];
                let n = t.shape(&f.name, BODY * s, 700, Some((COL_W - 32.0) * s), 1);
                t.draw(g, &n, p.x + 16.0 * s, p.y + 8.0 * s, TEXT);
                let a = t.shape(&f.address, 16.0 * s, 400, Some((COL_W - 32.0) * s), 1);
                t.draw(g, &a, p.x + 16.0 * s, p.y + 36.0 * s, SUBTEXT0);
            } else if i == self.found.len() {
                button(g, t, s, p, "Enter address", self.found.is_empty(), on);
            } else {
                button(g, t, s, p, "Switch server", false, on);
            }
        }
        if let Some(p) = ring {
            focus_ring(g, s, p, 16.0);
        }
    }
}

// -------------------------------------------------------------- Enter address

#[derive(Default)]
struct Reach {
    result: Option<Result<jellybean::jellyfin::PublicInfo, Error>>,
}

pub struct EnterAddress {
    shared: Rc<Shared>,
    from_list: bool,
    field: TextField,
    focus: usize,
    message: String,
    busy: bool,
    address: String,
    net: Rc<RefCell<Reach>>,
    tasks: Vec<glib::JoinHandle<()>>,
}

impl EnterAddress {
    pub fn list(mut self, from_list: bool) -> Self {
        self.from_list = from_list;
        self
    }

    pub fn new(shared: Rc<Shared>) -> Self {
        Self {
            shared,
            from_list: false,
            field: TextField::new("192.168.1.10 or https://jellyfin.example.com"),
            focus: 0,
            message: String::new(),
            busy: false,
            address: String::new(),
            net: Rc::default(),
            tasks: Vec::new(),
        }
    }

    fn submit(&mut self) {
        if self.busy {
            return;
        }
        let Some(address) = jellybean::address::parse(self.field.text()) else {
            self.message = "That isn't an address".into();
            return;
        };
        self.message = format!("Connecting to {address}");
        self.busy = true;
        self.address.clone_from(&address);
        perf::mark("connect", &address);
        let (client, net) = (self.shared.client.clone(), self.net.clone());
        self.tasks
            .push(glib::MainContext::default().spawn_local(async move {
                let r = client.public_info(&address).await;
                net.borrow_mut().result = Some(r);
            }));
    }
}

impl Drop for EnterAddress {
    fn drop(&mut self) {
        abort_all(&mut self.tasks);
    }
}

impl Page for EnterAddress {
    fn act(&mut self, _app: &mut App, a: Action) -> Out {
        if let Some(f) = step(self.focus, 2, a) {
            self.focus = f;
            return Out::Stay;
        }
        match (a, self.focus) {
            (Action::Back | Action::Quit, _) => {
                let mut p = AddServer::new(self.shared.clone());
                if self.from_list {
                    p = p.over_list();
                }
                return Out::Goto(Box::new(p));
            }
            (Action::Move(Dir::Left), 0) => {
                self.field.key(EditKey::Left(false));
            }
            (Action::Move(Dir::Right), 0) => {
                self.field.key(EditKey::Right(false));
            }
            (Action::Accept, _) => self.submit(),
            _ => {}
        }
        Out::Stay
    }

    fn update(&mut self, app: &mut App) -> Out {
        let Some(r) = self.net.borrow_mut().result.take() else {
            return Out::Stay;
        };
        self.busy = false;
        app.dirty = true;
        match r {
            Ok(info) => {
                let server = {
                    let mut accts = self.shared.accounts.borrow_mut();
                    let i = accts.add(&info.id, &info.name, &self.address);
                    accts.servers[i].clone()
                };
                self.shared.save();
                perf::mark("server_added", &self.address);
                Out::Goto(Box::new(
                    SignIn::new(self.shared.clone(), server, "", false).list(self.from_list),
                ))
            }
            Err(e) => {
                self.message = e.describe(&self.address);
                Out::Stay
            }
        }
    }

    fn field(&mut self) -> Option<&mut TextField> {
        (self.focus == 0).then_some(&mut self.field)
    }

    fn animating(&self) -> bool {
        self.focus == 0
    }

    fn desc(&self) -> String {
        format!("address {}", self.focus)
    }

    fn draw(&mut self, _app: &mut App, g: &mut Gfx, t: &mut Text, s: f32, w: f32, _h: f32) {
        title(g, t, s, w, "Server address");
        let fr = Rect::new(col_x(w), 110.0, COL_W, FIELD_H);
        let br = Rect::new(col_x(w), 230.0, 200.0, BTN_H);
        note(g, t, s, w, 182.0, &self.message, 1);
        let ring = if self.focus == 0 { fr } else { br };
        focus_glow(
            g,
            s,
            px(ring, s),
            if self.focus == 0 { RADIUS } else { 16.0 },
        );
        self.field.draw(g, t, s, fr, self.focus == 0);
        if self.focus == 0
            && let Some(h) = steam_hint()
        {
            let sh = t.shape(h, 16.0 * s, 400, None, 1);
            t.draw(g, &sh, (fr.x + 8.0) * s, (fr.bottom() + 6.0) * s, SUBTEXT0);
        }
        button(g, t, s, px(br, s), "Connect", true, self.focus == 1);
        focus_ring(
            g,
            s,
            px(ring, s),
            if self.focus == 0 { RADIUS } else { 16.0 },
        );
    }
}

// -------------------------------------------------------------------- Sign in

#[derive(Default)]
struct Net {
    qc: Option<bool>,
    code: Option<String>,
    auth: Option<Result<Auth, Error>>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Checking,
    Quick,
    Password,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum It {
    User,
    Pass,
    Show,
    SignIn,
    UseQc,
    UsePw,
    Switch,
}

pub struct SignIn {
    shared: Rc<Shared>,
    server: Server,
    first: bool,
    /// Opened from the list or through `Add server` from it, and straight from it.
    from_list: bool,
    direct: bool,
    mode: Mode,
    qc_on: bool,
    message: String,
    user: TextField,
    pass: TextField,
    focus: usize,
    busy: bool,
    code: String,
    net: Rc<RefCell<Net>>,
    tasks: Vec<glib::JoinHandle<()>>,
    qc_task: Vec<glib::JoinHandle<()>>,
}

impl SignIn {
    pub fn new(shared: Rc<Shared>, server: Server, message: &str, first: bool) -> Self {
        let net: Rc<RefCell<Net>> = Rc::default();
        let (client, address, n2) = (shared.client.clone(), server.address.clone(), net.clone());
        let check = glib::MainContext::default().spawn_local(async move {
            n2.borrow_mut().qc = Some(client.quick_connect_enabled(&address).await);
        });
        let mut me = Self {
            user: TextField::new("Username"),
            pass: TextField::password("Password"),
            shared,
            server,
            first,
            from_list: false,
            direct: false,
            mode: Mode::Checking,
            qc_on: false,
            message: message.to_owned(),
            focus: 0,
            busy: false,
            code: String::new(),
            net,
            tasks: vec![check],
            qc_task: Vec::new(),
        };
        if let Some(s) = &me.server.session {
            let name = s.user_name.clone();
            me.user.set_text(&name);
        }
        me
    }

    /// Opened by `accept` on a server of the list: `back` returns to the list (`ACCT-2`).
    pub fn over_list(mut self) -> Self {
        self.from_list = true;
        self.direct = true;
        self
    }

    pub fn list(mut self, from_list: bool) -> Self {
        self.from_list = from_list;
        self
    }

    pub fn with_user(mut self, name: &str) -> Self {
        if !name.is_empty() {
            self.user.set_text(name);
        }
        self
    }

    fn items(&self) -> Vec<It> {
        let mut v = match self.mode {
            Mode::Checking => Vec::new(),
            Mode::Quick => vec![It::UsePw],
            Mode::Password if self.qc_on => {
                vec![It::User, It::Pass, It::Show, It::SignIn, It::UseQc]
            }
            Mode::Password => vec![It::User, It::Pass, It::Show, It::SignIn],
        };
        if self.first {
            v.push(It::Switch);
        }
        v
    }

    fn current(&self) -> Option<It> {
        self.items().get(self.focus).copied()
    }

    fn start_quick(&mut self) {
        abort_all(&mut self.qc_task);
        self.mode = Mode::Quick;
        self.focus = 0;
        self.code.clear();
        self.message.clear();
        let (client, address, net) = (
            self.shared.client.clone(),
            self.server.address.clone(),
            self.net.clone(),
        );
        perf::mark("quick_connect", &self.server.name);
        self.qc_task
            .push(glib::MainContext::default().spawn_local(async move {
                let n2 = net.clone();
                let r = client
                    .quick_connect(&address, Duration::from_secs(3), move |c| {
                        n2.borrow_mut().code = Some(c.to_owned())
                    })
                    .await;
                net.borrow_mut().auth = Some(r);
            }));
    }

    fn use_password(&mut self) {
        abort_all(&mut self.qc_task);
        self.mode = Mode::Password;
        self.focus = if self.user.text().is_empty() { 0 } else { 1 };
    }

    fn submit(&mut self) {
        if self.busy {
            return;
        }
        if self.user.text().is_empty() {
            self.message = "Enter your username".into();
            self.focus = 0;
            return;
        }
        self.busy = true;
        self.message = "Signing in".into();
        let (client, address, net) = (
            self.shared.client.clone(),
            self.server.address.clone(),
            self.net.clone(),
        );
        let (name, password) = (self.user.text().to_owned(), self.pass.text().to_owned());
        perf::mark("sign_in", &name);
        self.tasks
            .push(glib::MainContext::default().spawn_local(async move {
                let r = client.sign_in(&address, &name, &password).await;
                net.borrow_mut().auth = Some(r);
            }));
    }

    fn rect_of(&self, it: It, w: f32) -> Rect {
        let x = col_x(w);
        match it {
            It::User => Rect::new(x, 140.0, COL_W, FIELD_H),
            It::Pass => Rect::new(x, 224.0, COL_W, FIELD_H),
            It::Show => Rect::new(x, 300.0, 240.0, 44.0),
            It::SignIn => Rect::new(x, 364.0, 240.0, BTN_H),
            It::UseQc => Rect::new(x, 436.0, 320.0, 48.0),
            It::UsePw => Rect::new(x, 330.0, 240.0, BTN_H),
            It::Switch => {
                let y = match self.mode {
                    Mode::Checking => 140.0,
                    Mode::Quick => 410.0,
                    Mode::Password if self.qc_on => 504.0,
                    Mode::Password => 436.0,
                };
                Rect::new(x, y, 240.0, 48.0)
            }
        }
    }
}

impl Drop for SignIn {
    fn drop(&mut self) {
        abort_all(&mut self.tasks);
        abort_all(&mut self.qc_task);
    }
}

impl Page for SignIn {
    fn act(&mut self, _app: &mut App, a: Action) -> Out {
        let items = self.items();
        if let Some(f) = step(self.focus, items.len(), a) {
            self.focus = f;
            return Out::Stay;
        }
        let cur = self.current();
        match (a, cur) {
            (Action::Back | Action::Quit, _) => {
                return if self.first {
                    Out::AskQuit
                } else if self.direct {
                    Out::Close
                } else {
                    let p = AddServer::new(self.shared.clone());
                    Out::Goto(Box::new(if self.from_list { p.over_list() } else { p }))
                };
            }
            (Action::Accept, Some(It::Switch)) => return Out::Switch,
            (Action::Move(d @ (Dir::Left | Dir::Right)), Some(It::User | It::Pass)) => {
                let k = if d == Dir::Left {
                    EditKey::Left(false)
                } else {
                    EditKey::Right(false)
                };
                if let Some(f) = self.field() {
                    f.key(k);
                }
            }
            (Action::Accept, Some(It::User)) => self.focus = 1,
            (Action::Accept, Some(It::Pass | It::SignIn)) => self.submit(),
            (Action::Accept, Some(It::Show)) => self.pass.toggle_reveal(),
            (Action::Accept, Some(It::UseQc)) => self.start_quick(),
            (Action::Accept, Some(It::UsePw)) => self.use_password(),
            _ => {}
        }
        Out::Stay
    }

    fn update(&mut self, app: &mut App) -> Out {
        let (qc, code, auth) = {
            let mut n = self.net.borrow_mut();
            (n.qc.take(), n.code.take(), n.auth.take())
        };
        if let Some(on) = qc {
            self.qc_on = on;
            if on {
                self.start_quick();
            } else {
                self.use_password();
            }
            app.dirty = true;
        }
        if let Some(c) = code {
            self.code = c;
            app.dirty = true;
        }
        let Some(r) = auth else { return Out::Stay };
        app.dirty = true;
        self.busy = false;
        match r {
            Ok(auth) => {
                let server = {
                    let mut accts = self.shared.accounts.borrow_mut();
                    let id = self.server.id.clone();
                    if let Some(s) = accts.find_mut(&id) {
                        s.session = Some(Session {
                            user_name: auth.user_name,
                            user_id: auth.user_id,
                            token: auth.token,
                        });
                    }
                    accts.use_server(&id);
                    accts
                        .find(&id)
                        .cloned()
                        .unwrap_or_else(|| self.server.clone())
                };
                self.shared.save();
                perf::mark("signed_in", &server.name);
                Out::SignedIn(self.shared.srv(&server))
            }
            Err(Error::Unauthorized) => {
                self.message = "Wrong username or password".into();
                if self.mode == Mode::Quick {
                    self.use_password();
                }
                Out::Stay
            }
            Err(e) => {
                self.message = e.describe(&self.server.name);
                if self.mode == Mode::Quick {
                    self.use_password();
                }
                Out::Stay
            }
        }
    }

    fn field(&mut self) -> Option<&mut TextField> {
        match self.current()? {
            It::User => Some(&mut self.user),
            It::Pass => Some(&mut self.pass),
            _ => None,
        }
    }

    fn animating(&self) -> bool {
        matches!(self.current(), Some(It::User | It::Pass)) || self.mode == Mode::Checking
    }

    fn desc(&self) -> String {
        format!("sign in {:?} {}", self.mode, self.focus)
    }

    fn draw(&mut self, _app: &mut App, g: &mut Gfx, t: &mut Text, s: f32, w: f32, _h: f32) {
        title(g, t, s, w, &format!("Sign in to {}", self.server.name));
        note(g, t, s, w, 92.0, &self.message, 1);
        let items = self.items();
        let cur = self.current();
        if self.mode == Mode::Quick {
            note(
                g,
                t,
                s,
                w,
                140.0,
                "On another device signed in to Jellyfin, open Settings, then Quick Connect, and enter this code:",
                3,
            );
            let code = if self.code.is_empty() {
                "…"
            } else {
                &self.code
            };
            let sh = t.shape(code, 72.0 * s, 800, None, 1);
            t.draw(
                g,
                &sh,
                (col_x(w) + COL_W / 2.0) * s - sh.width / 2.0,
                214.0 * s,
                MAUVE,
            );
        }
        let mut ring = None;
        for it in &items {
            let r = self.rect_of(*it, w);
            let p = px(r, s);
            let on = cur == Some(*it);
            if on {
                focus_glow(
                    g,
                    s,
                    p,
                    if matches!(it, It::User | It::Pass) {
                        RADIUS
                    } else {
                        16.0
                    },
                );
                ring = Some((
                    p,
                    if matches!(it, It::User | It::Pass) {
                        RADIUS
                    } else {
                        16.0
                    },
                ));
            }
            match it {
                It::User => self.user.draw(g, t, s, r, on),
                It::Pass => self.pass.draw(g, t, s, r, on),
                It::Show => button(
                    g,
                    t,
                    s,
                    p,
                    if self.pass.revealed {
                        "Hide password"
                    } else {
                        "Show password"
                    },
                    false,
                    on,
                ),
                It::SignIn => button(g, t, s, p, "Sign in", true, on),
                It::UseQc => button(g, t, s, p, "Use Quick Connect", false, on),
                It::UsePw => button(g, t, s, p, "Use password", false, on),
                It::Switch => button(g, t, s, p, "Switch server", false, on),
            }
            if on
                && matches!(it, It::User | It::Pass)
                && let Some(h) = steam_hint()
            {
                let sh = t.shape(h, 16.0 * s, 400, None, 1);
                t.draw(g, &sh, p.x + 8.0 * s, p.bottom() + 6.0 * s, SUBTEXT0);
            }
        }
        let _ = SIDE;
        if let Some((p, r)) = ring {
            focus_ring(g, s, p, r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellybean::accounts::Accounts;

    #[test]
    fn up_and_down_stop_at_the_ends() {
        assert_eq!(step(0, 3, Action::Move(Dir::Up)), Some(0));
        assert_eq!(step(2, 3, Action::Move(Dir::Down)), Some(2));
        assert_eq!(step(1, 3, Action::Move(Dir::Down)), Some(2));
        assert_eq!(step(1, 3, Action::Accept), None);
    }

    #[test]
    fn start_goes_to_the_right_first_screen() {
        let ctx = glib::MainContext::default();
        let _g = ctx.acquire().unwrap();
        let mk = |servers: Vec<Server>| {
            Rc::new(Shared {
                client: Rc::new(jellybean::jellyfin::Client::new("t")),
                accounts: RefCell::new(Accounts {
                    device_id: "t".into(),
                    last: String::new(),
                    servers,
                }),
                dir: std::env::temp_dir(),
            })
        };
        let server = |session: bool| Server {
            id: "a".into(),
            name: "A".into(),
            address: "http://127.0.0.1:1".into(),
            session: session.then(|| Session {
                user_name: "u".into(),
                user_id: "i".into(),
                token: "t".into(),
            }),
        };
        assert!(
            matches!(super::super::start(&mk(vec![])), super::super::Start::Page(p) if p.desc().starts_with("add server"))
        );
        assert!(
            matches!(super::super::start(&mk(vec![server(false)])), super::super::Start::Page(p) if p.desc().starts_with("sign in"))
        );
        assert!(
            matches!(super::super::start(&mk(vec![server(true)])), super::super::Start::Home(s) if s.token == "t")
        );
    }
}
