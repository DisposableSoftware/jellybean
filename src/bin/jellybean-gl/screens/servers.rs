//! The server list (`GL-62`, `ACCT-1` to `ACCT-4`, `ACCT-20`): the saved servers and
//! `Add server`.

use super::{Effect, ui};
use crate::gfx::{Gfx, Rect};
use crate::input::Action;
use crate::nav::Dir;
use crate::text::Text;
use crate::theme::*;
use jellybean::accounts::{Accounts, Server};

const SERVER_H: f32 = 88.0;

pub struct State {
    pub servers: Vec<Server>,
    pub focus: usize,
    pub top: f32,
    pub notice: String,
}

/// Where the add-server screen plugs in. Until it does, the list says so.
pub fn open_add_server(notice: &mut String) {
    *notice = "Add server is not available in this version yet.".to_owned();
}

/// Where the sign-in screen for a server without a session plugs in.
pub fn open_sign_in(notice: &mut String, server: &Server) {
    *notice = format!(
        "Signing in to {} is not available in this version yet.",
        server.name
    );
}

pub fn user_line(s: &Server) -> String {
    match &s.session {
        Some(se) if !se.user_name.is_empty() => {
            format!("{}  \u{00b7}  {}", s.address, se.user_name)
        }
        Some(_) => s.address.clone(),
        None => format!("{}  \u{00b7}  Not signed in", s.address),
    }
}

impl State {
    /// `focus_id` is the server to start on: the one in use (`ACCT-20`).
    pub fn new(accts: &Accounts, focus_id: &str) -> Self {
        let mut st = Self {
            servers: Vec::new(),
            focus: 0,
            top: 0.0,
            notice: String::new(),
        };
        st.reload(accts);
        st.focus = st
            .servers
            .iter()
            .position(|s| s.id == focus_id)
            .or_else(|| {
                accts
                    .in_use()
                    .and_then(|u| st.servers.iter().position(|s| s.id == u.id))
            })
            .unwrap_or(st.servers.len());
        st
    }

    pub fn reload(&mut self, accts: &Accounts) {
        self.servers.clone_from(&accts.servers);
        self.focus = self.focus.min(self.servers.len());
    }

    fn layout(&self) -> Vec<(f32, f32)> {
        let mut y = ui::ROOM_PX;
        let mut out: Vec<_> = self
            .servers
            .iter()
            .map(|_| {
                let at = (y, SERVER_H);
                y += SERVER_H + ui::GAP;
                at
            })
            .collect();
        out.push((y, ui::ROW_H));
        out
    }

    pub fn act(&mut self, a: Action) -> Effect {
        let n = self.servers.len();
        match a {
            Action::Move(Dir::Up) => self.focus = self.focus.saturating_sub(1),
            Action::Move(Dir::Down) => self.focus = (self.focus + 1).min(n),
            Action::Accept => {
                self.notice.clear();
                match self.servers.get(self.focus) {
                    Some(s) if s.session.is_some() => return Effect::OpenServer(s.id.clone()),
                    Some(s) => open_sign_in(&mut self.notice, s),
                    None => open_add_server(&mut self.notice),
                }
            }
            Action::Options => {
                if let Some(s) = self.servers.get(self.focus) {
                    return Effect::ServerOptions(s.id.clone());
                }
            }
            Action::Back => return Effect::Close,
            _ => {}
        }
        Effect::Nothing
    }

    pub fn describe(&self) -> String {
        match self.servers.get(self.focus) {
            Some(s) => format!("servers {}", s.name),
            None => "servers Add server".to_owned(),
        }
    }

    pub fn draw(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32) {
        ui::title(g, t, s, w, "Servers");
        let lay = self.layout();
        let (y, hh) = lay[self.focus.min(lay.len() - 1)];
        ui::keep_visible(&mut self.top, y, hh, ui::view_h(h));
        g.push_clip(ui::view(s, w, h));
        let x = ui::left(w);
        let mut ringed = None;
        for (i, &(y, hh)) in lay.iter().enumerate() {
            let r = Rect::new(x, ui::TOP + y - self.top, ui::LIST_W, hh);
            let focused = i == self.focus;
            match self.servers.get(i) {
                Some(sv) => {
                    let p = ui::scaled(r, s);
                    if focused {
                        g.glow(
                            p.inflate(OUTLINE_GAP * s),
                            16.0 * s,
                            GLOW * s,
                            alpha(MAUVE, 0.5),
                        );
                    }
                    g.rrect(p, 16.0 * s, if focused { SURFACE1 } else { SURFACE0 }, None);
                    let maxw = (ui::LIST_W - 2.0 * ui::PAD) * s;
                    let name = t.shape(&sv.name, BODY * s, 700, Some(maxw), 1);
                    t.draw(g, &name, p.x + ui::PAD * s, p.y + 14.0 * s, TEXT);
                    let sub = t.shape(&user_line(sv), BODY * s, 400, Some(maxw), 1);
                    t.draw(
                        g,
                        &sub,
                        p.x + ui::PAD * s,
                        p.y + (14.0 + LINE + 6.0) * s,
                        SUBTEXT0,
                    );
                }
                None => ui::row(g, t, s, r, "Add server", "", focused),
            }
            if focused {
                ringed = Some(r);
            }
        }
        if let Some(r) = ringed {
            ui::ring(g, s, r);
        }
        g.pop_clip();
        ui::status(g, t, s, w, h, &self.notice);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellybean::accounts::Session;

    fn accts() -> Accounts {
        let mk = |id: &str, name: &str, user: Option<&str>| Server {
            id: id.into(),
            name: name.into(),
            address: format!("http://{id}"),
            session: user.map(|u| Session {
                user_name: u.into(),
                user_id: "U".into(),
                token: "T".into(),
            }),
        };
        Accounts {
            device_id: "d".into(),
            last: "b".into(),
            servers: vec![mk("a", "Alpha", Some("ann")), mk("b", "Beta", None)],
        }
    }

    #[test]
    fn focus_starts_on_the_server_in_use_or_add_server() {
        assert_eq!(State::new(&accts(), "a").focus, 0);
        assert_eq!(State::new(&accts(), "").focus, 1, "last = b");
        assert_eq!(State::new(&Accounts::default(), "").focus, 0, "Add server");
    }

    #[test]
    fn rows_say_the_user_or_not_signed_in() {
        let a = accts();
        assert!(user_line(&a.servers[0]).ends_with("ann"));
        assert!(user_line(&a.servers[1]).ends_with("Not signed in"));
    }

    #[test]
    fn accept_opens_a_signed_in_server_and_the_others_say_not_yet() {
        let mut st = State::new(&accts(), "a");
        assert_eq!(st.act(Action::Accept), Effect::OpenServer("a".into()));
        st.act(Action::Move(Dir::Down));
        assert_eq!(st.act(Action::Accept), Effect::Nothing);
        assert!(st.notice.contains("not available"), "{}", st.notice);
        st.act(Action::Move(Dir::Down));
        st.act(Action::Move(Dir::Down));
        assert_eq!(st.focus, 2);
        st.notice.clear();
        st.act(Action::Accept);
        assert!(st.notice.contains("Add server"));
        assert_eq!(
            st.act(Action::Options),
            Effect::Nothing,
            "no options on Add server"
        );
    }

    #[test]
    fn options_name_the_server() {
        let mut st = State::new(&accts(), "a");
        assert_eq!(st.act(Action::Options), Effect::ServerOptions("a".into()));
    }
}
