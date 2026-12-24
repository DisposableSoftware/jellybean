//! The settings, keyboard shortcuts, server list and cards of the GL app (`GL-60` to `GL-63`): the
//! screens (settings.rs, help.rs, servers.rs, ui.rs) return an `Effect`; `App::apply` does it.

use super::{help, servers, settings, ui};
use crate::app::{App, Screen, Srv};
use crate::gfx::Gfx;
use crate::input::Action;
use crate::nav::Dir;
use crate::text::Text;
use gtk::glib;
use jellybean::accounts::{self, Accounts};
use jellybean::config::{self, Fullscreen};
use jellybean::jellyfin::Client;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Nothing,
    Close,
    OpenSettings,
    OpenHelp,
    OpenServers,
    HomeOptions,
    OpenServer(String),
    OpenUpdate,
    AddServer,
    SignIn(String),
    ServerOptions(String),
    SignOut(String),
    SignOutCurrent,
    ConfirmRemove(String),
    Remove(String),
    Write {
        section: &'static str,
        key: &'static str,
        value: String,
    },
    Retry,
    Quit,
}

pub struct Card {
    title: String,
    detail: String,
    entries: Vec<(String, Effect)>,
    /// Buttons side by side (a question) or rows one under the other (a list).
    horizontal: bool,
    focus: usize,
}

impl Card {
    fn act(&mut self, a: Action) -> Effect {
        let (prev, next) = if self.horizontal {
            (Dir::Left, Dir::Right)
        } else {
            (Dir::Up, Dir::Down)
        };
        match a {
            Action::Move(d) if d == prev => self.focus = self.focus.saturating_sub(1),
            Action::Move(d) if d == next => {
                self.focus = (self.focus + 1).min(self.entries.len() - 1);
            }
            Action::Accept => return self.entries[self.focus].1.clone(),
            Action::Back => return Effect::Close,
            _ => {}
        }
        Effect::Nothing
    }
}

pub enum View {
    Settings(settings::State),
    Help(help::State),
    Servers(servers::State),
    Card(Card),
}

enum Msg {
    /// An account change finished: the id, and whether it was the server now open.
    Changed {
        id: String,
        current: bool,
        line: String,
    },
}

type Job = (PathBuf, &'static str, &'static str, String);

/// Writes `config.ini` one change at a time, off the main loop (`SET-6`).
struct Writer {
    tx: mpsc::Sender<Job>,
    rx: mpsc::Receiver<Result<(), String>>,
}

impl Writer {
    fn new() -> Self {
        let (tx, jobs) = mpsc::channel::<Job>();
        let (done, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for (dir, section, key, value) in jobs {
                let _ = done.send(config::write_value(&dir, section, key, &value));
            }
        });
        Self { tx, rx }
    }
}

#[derive(Default)]
pub struct Shell {
    stack: Vec<View>,
    /// The focused button of the error panel (`ACCT-21`).
    pub err_focus: usize,
    /// A page opened from the server list is on top of it, and `back` there returns to the list (`ACCT-1`, `ACCT-2`).
    pub page_over: bool,
    fullscreen: Option<Fullscreen>,
    note: &'static str,
    inbox: Rc<RefCell<Vec<Msg>>>,
    writer: Option<Writer>,
}

impl Shell {
    pub fn active(&self) -> bool {
        !self.stack.is_empty()
    }

    /// Which view is on top and how deep the stack is, so a change of it fades in (`GL-83`).
    pub fn layer_key(&self) -> u32 {
        let kind = match self.stack.last() {
            None => 0,
            Some(View::Settings(_)) => 1,
            Some(View::Help(_)) => 2,
            Some(View::Servers(_)) => 3,
            Some(View::Card(_)) => 4,
        };
        kind | (self.stack.len() as u32) << 3
    }

    pub fn take_fullscreen(&mut self) -> Option<Fullscreen> {
        self.fullscreen.take()
    }

    pub fn describe(&self) -> Option<String> {
        Some(match self.stack.last()? {
            View::Settings(s) => s.describe(),
            View::Help(h) => h.describe(),
            View::Servers(s) => s.describe(),
            View::Card(c) => format!("card {} {}", c.title, c.entries[c.focus].0),
        })
    }

    fn act(&mut self, a: Action, h: f32) -> Effect {
        match self.stack.last_mut() {
            Some(View::Settings(s)) => s.act(a),
            Some(View::Help(v)) => v.act(a, h),
            Some(View::Servers(s)) => s.act(a),
            Some(View::Card(c)) => c.act(a),
            None => Effect::Nothing,
        }
    }

    fn has_settings(&self) -> bool {
        self.stack.iter().any(|v| matches!(v, View::Settings(_)))
    }

    fn servers_mut(&mut self) -> Option<&mut servers::State> {
        self.stack.iter_mut().rev().find_map(|v| match v {
            View::Servers(s) => Some(s),
            _ => None,
        })
    }
}

/// The buttons of the error panel (`ACCT-21`, `GL-21`).
pub fn error_buttons() -> &'static [&'static str] {
    &["Try again", "Switch server", "Settings"]
}

fn read_accounts() -> Option<Accounts> {
    let data = std::fs::read_to_string(accounts::dir().join("accounts.ini")).ok()?;
    Accounts::parse(&data)
}

impl App {
    fn is_current(&self, s: &accounts::Server) -> bool {
        s.session
            .as_ref()
            .is_some_and(|se| !self.srv.token.is_empty() && se.token == self.srv.token)
    }

    fn current_id(&self, accts: &Accounts) -> String {
        accts
            .servers
            .iter()
            .find(|s| self.is_current(s))
            .map(|s| s.id.clone())
            .unwrap_or_default()
    }

    /// The keys, before the screen below sees them. True when a screen here took it.
    pub fn shell_act(&mut self, a: Action) -> bool {
        if self.screen == Screen::Player || self.quit_card.is_some() {
            return false;
        }
        let typing = self.wants_text();
        let page_up = self.page_active() && !self.shell.active();
        let on_card = matches!(self.shell.stack.last(), Some(View::Card(_)));
        match a {
            Action::Menu if !on_card && !typing => {
                if !self.shell.has_settings() {
                    self.apply(Effect::OpenSettings);
                }
                return true;
            }
            Action::Help if !on_card && !typing => {
                if !matches!(self.shell.stack.last(), Some(View::Help(_))) {
                    self.apply(Effect::OpenHelp);
                }
                return true;
            }
            _ => {}
        }
        if self.shell.active() {
            let pop = on_card && a == Action::Accept;
            let fx = self.shell.act(a, self.design_h());
            if pop {
                self.shell.stack.pop();
            }
            self.apply(fx);
            return true;
        }
        if page_up || self.screen != Screen::Home {
            return false;
        }
        if self.data.borrow().home_error.is_some() {
            let labels = error_buttons();
            let f = &mut self.shell.err_focus;
            match a {
                Action::Move(Dir::Left) => *f = f.saturating_sub(1),
                Action::Move(Dir::Right) => *f = (*f + 1).min(labels.len() - 1),
                Action::Accept => {
                    let fx = match labels[*f] {
                        "Try again" => Effect::Retry,
                        "Switch server" => Effect::OpenServers,
                        "Settings" => Effect::OpenSettings,
                        _ => Effect::Quit,
                    };
                    self.apply(fx);
                }
                Action::Back | Action::Quit => self.quit = true,
                _ => {}
            }
            return true;
        }
        if a == Action::Options && self.home.is_some() {
            self.apply(Effect::HomeOptions);
            return true;
        }
        false
    }

    fn design_h(&self) -> f32 {
        self.height as f32 / self.scale()
    }

    fn open_card(
        &mut self,
        title: &str,
        detail: &str,
        entries: Vec<(&str, Effect)>,
        horizontal: bool,
    ) {
        self.shell.stack.push(View::Card(Card {
            title: title.to_owned(),
            detail: detail.to_owned(),
            entries: entries
                .into_iter()
                .map(|(l, e)| (l.to_owned(), e))
                .collect(),
            horizontal,
            focus: 0,
        }));
    }

    pub fn apply(&mut self, fx: Effect) {
        self.dirty = true;
        match fx {
            Effect::Nothing => {}
            Effect::Close => {
                self.shell.stack.pop();
            }
            Effect::Quit => self.quit = true,
            Effect::Retry => self.retry_home(),
            Effect::OpenSettings => {
                let acct = settings::Account {
                    can_sign_out: !self.srv.token.is_empty(),
                    update: self.upd.settings_row(),
                };
                self.shell
                    .stack
                    .push(View::Settings(settings::State::new(&acct)));
            }
            Effect::OpenUpdate => {
                self.shell.stack.clear();
                self.upd.open_screen();
            }
            Effect::OpenHelp => self.shell.stack.push(View::Help(help::State::new())),
            Effect::OpenServers => {
                let accts = read_accounts().unwrap_or_default();
                let id = self.current_id(&accts);
                self.shell
                    .stack
                    .push(View::Servers(servers::State::new(&accts, &id)));
            }
            Effect::HomeOptions => self.open_card(
                "Options",
                "",
                vec![
                    ("Settings", Effect::OpenSettings),
                    ("Keyboard shortcuts", Effect::OpenHelp),
                    ("Switch server", Effect::OpenServers),
                ],
                false,
            ),
            Effect::ServerOptions(id) => {
                let signed_in = self
                    .shell
                    .servers_mut()
                    .and_then(|s| s.servers.iter().find(|x| x.id == id))
                    .is_some_and(|x| x.session.is_some());
                let mut entries = Vec::new();
                if signed_in {
                    entries.push(("Sign out", Effect::SignOut(id.clone())));
                }
                entries.push(("Remove", Effect::ConfirmRemove(id)));
                entries.push(("Cancel", Effect::Nothing));
                self.open_card("Server", "", entries, false);
            }
            Effect::ConfirmRemove(id) => {
                let name = self
                    .shell
                    .servers_mut()
                    .and_then(|s| s.servers.iter().find(|x| x.id == id))
                    .map_or_else(String::new, |x| x.name.clone());
                self.open_card(
                    &format!("Remove {name}?"),
                    "Its sign-in is forgotten too.",
                    vec![("Keep", Effect::Nothing), ("Remove", Effect::Remove(id))],
                    true,
                );
            }
            Effect::SignOutCurrent => {
                if let Some(id) = read_accounts().map(|a| self.current_id(&a)) {
                    self.apply(Effect::SignOut(id));
                }
            }
            Effect::SignOut(id) => self.change_account(id, false),
            Effect::Remove(id) => self.change_account(id, true),
            Effect::OpenServer(id) => self.open_server(&id),
            Effect::AddServer => {
                let shared = self.shared_synced();
                self.shell.page_over = true;
                self.page = Some(Box::new(super::signin::AddServer::new(shared).over_list()));
                self.mark_page();
            }
            Effect::SignIn(id) => {
                let shared = self.shared_synced();
                let server = shared.accounts.borrow().find(&id).cloned();
                if let Some(server) = server {
                    self.shell.page_over = true;
                    self.page = Some(Box::new(
                        super::signin::SignIn::new(shared, server, "", false).over_list(),
                    ));
                    self.mark_page();
                }
            }
            Effect::Write {
                section,
                key,
                value,
            } => {
                settings::apply_live(key, &value);
                if key == "fullscreen" {
                    self.shell.fullscreen = Some(settings::fullscreen_of(&value));
                }
                self.shell.note = if key == "check" {
                    " It takes effect at the next start."
                } else {
                    ""
                };
                let w = self.shell.writer.get_or_insert_with(Writer::new);
                let _ = w.tx.send((config::dir(), section, key, value));
            }
        }
    }

    /// Signs out of, or removes, a server: the request and the file in the background, then
    /// `Msg::Changed` (`ACCT-3`, `ACCT-4`).
    fn change_account(&mut self, id: String, remove: bool) {
        let inbox = self.shell.inbox.clone();
        let client = self.srv.client.clone();
        let accts = read_accounts().unwrap_or_default();
        let (current, name) = accts
            .find(&id)
            .map(|s| (self.is_current(s), s.name.clone()))
            .unwrap_or_default();
        let session = accts
            .find(&id)
            .and_then(|s| s.session.clone().map(|se| (s.address.clone(), se.token)));
        glib::MainContext::default().spawn_local(async move {
            if let Some((address, token)) = session {
                let _ = client.sign_out(&address, &token).await;
            }
            let mut a = read_accounts().unwrap_or_default();
            if remove {
                a.remove(&id);
            } else if let Some(s) = a.find_mut(&id) {
                s.session = None;
            }
            let _ = accounts::save(&accounts::dir(), &a).await;
            jellybean::homecache::forget(&id);
            let line = if remove {
                format!("You removed {name}.")
            } else {
                format!("You signed out of {name}.")
            };
            inbox.borrow_mut().push(Msg::Changed { id, current, line });
        });
    }

    /// Opens the home of a server with a session and drops every screen under it (`ACCT-2`).
    fn open_server(&mut self, id: &str) {
        let Some(mut accts) = read_accounts() else {
            return;
        };
        let Some(sv) = accts.find(id).cloned() else {
            return;
        };
        let Some(se) = sv.session.clone() else {
            return;
        };
        if accts.use_server(id) {
            let a = accts.clone();
            glib::MainContext::default().spawn_local(async move {
                let _ = accounts::save(&accounts::dir(), &a).await;
            });
        }
        jellybean::perf::mark("server_open", &sv.name);
        let srv = Srv {
            name: sv.name,
            client: Rc::new(Client::new(&accts.device_id)),
            address: sv.address,
            token: se.token,
            user_id: se.user_id,
        };
        let mut next = App::new(srv, self.width, self.height, String::new());
        std::mem::swap(&mut next.hud, &mut self.hud);
        next.shared = self.shared.take();
        *self = next;
    }

    fn mark_page(&self) {
        if let Some(p) = &self.page {
            crate::perf::mark("page", &p.desc());
        }
    }

    /// The pages' copy of `accounts.ini`, read again: the list changes the file behind it.
    fn shared_synced(&mut self) -> Rc<super::Shared> {
        let shared = self.shared.get_or_insert_with(super::Shared::load).clone();
        if let Some(a) = read_accounts() {
            *shared.accounts.borrow_mut() = a;
        }
        shared
    }

    /// The server in use was signed out of or removed: the only way forward is its sign-in,
    /// or `Add server` when none is left (`ACCT-12`, `ACCT-22`).
    fn leave_current(&mut self, id: &str, line: &str) {
        let shared = self.shared_synced();
        let server = shared.accounts.borrow().find(id).cloned();
        self.home = None;
        self.lib = None;
        self.screen = Screen::Home;
        self.shell.stack.clear();
        self.shell.page_over = false;
        self.page = Some(match server {
            Some(s) => Box::new(super::signin::SignIn::new(shared, s, line, true)),
            None => Box::new(super::signin::AddServer::new(shared)),
        });
        self.mark_page();
    }

    /// What finished in the background: account changes and `config.ini` writes.
    pub fn shell_poll(&mut self) {
        let msgs: Vec<Msg> = self.shell.inbox.borrow_mut().drain(..).collect();
        for Msg::Changed { id, current, line } in msgs {
            self.dirty = true;
            if current {
                self.leave_current(&id, &line);
            } else {
                let _ = id;
                let accts = read_accounts().unwrap_or_default();
                if let Some(s) = self.shell.servers_mut() {
                    s.reload(&accts);
                }
            }
        }
        let note = self.shell.note;
        if let Some(w) = &self.shell.writer {
            while let Ok(r) = w.rx.try_recv() {
                self.dirty = true;
                let line = match r {
                    Ok(()) => format!("Saved.{note}"),
                    Err(e) => format!("Not saved: {e}"),
                };
                for v in &mut self.shell.stack {
                    if let View::Settings(s) = v
                        && s.writable.is_ok()
                    {
                        s.status.clone_from(&line);
                    }
                }
            }
        }
    }

    /// Draws the screens on top, from the lowest that is not a card. False when there are none.
    pub fn draw_shell(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32) -> bool {
        let Some(first) = self
            .shell
            .stack
            .iter()
            .rposition(|v| !matches!(v, View::Card(_)))
            .or_else(|| (!self.shell.stack.is_empty()).then_some(0))
        else {
            return false;
        };
        for v in &mut self.shell.stack[first..] {
            match v {
                View::Settings(st) => st.draw(g, t, s, w, h),
                View::Help(st) => st.draw(g, t, s, w, h),
                View::Servers(st) => st.draw(g, t, s, w, h),
                View::Card(c) if c.horizontal => {
                    let labels: Vec<&str> = c.entries.iter().map(|e| e.0.as_str()).collect();
                    App::panel(g, t, s, w, h, &c.title, &c.detail, &labels, c.focus);
                }
                View::Card(c) => {
                    let labels: Vec<&str> = c.entries.iter().map(|e| e.0.as_str()).collect();
                    ui::menu_card(g, t, s, (w, h), &c.title, &labels, c.focus);
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_error_panel_has_three_buttons_and_try_again_first() {
        assert_eq!(error_buttons(), ["Try again", "Switch server", "Settings"]);
    }

    #[test]
    fn a_card_moves_along_its_axis_and_accept_gives_the_entry() {
        let mut c = Card {
            title: String::new(),
            detail: String::new(),
            entries: vec![
                ("Keep".into(), Effect::Nothing),
                ("Remove".into(), Effect::Remove("a".into())),
            ],
            horizontal: true,
            focus: 0,
        };
        assert_eq!(c.act(Action::Move(Dir::Down)), Effect::Nothing);
        assert_eq!(c.focus, 0);
        c.act(Action::Move(Dir::Right));
        assert_eq!(c.act(Action::Accept), Effect::Remove("a".into()));
        assert_eq!(c.act(Action::Back), Effect::Close);
    }
}
