//! The keyboard shortcuts screen (`GL-61`, `KEY-5`, `WIN-5`): every binding with its keys
//! now, from the same table and groups as the GTK help screen.

use super::{Effect, ui};
use crate::gfx::{Gfx, Rect};
use crate::input::Action;
use crate::nav::Dir;
use crate::text::Text;
use crate::theme::*;
use jellybean::bindings;

const LINE_H: f32 = 48.0;
const HEAD_H: f32 = 56.0;

pub struct State {
    groups: Vec<(&'static str, Vec<(String, String)>)>,
    pub top: f32,
}

impl State {
    pub fn new() -> Self {
        let live = bindings::live_with(&jellybean::config::get().keybindings);
        Self::from_live(&live)
    }

    pub fn from_live(live: &[bindings::Live]) -> Self {
        Self {
            groups: bindings::rows(live, &bindings::key_label),
            top: 0.0,
        }
    }

    fn content_h(&self) -> f32 {
        self.groups
            .iter()
            .map(|(_, r)| HEAD_H + r.len() as f32 * LINE_H)
            .sum::<f32>()
            + 16.0
    }

    pub fn act(&mut self, a: Action, h: f32) -> Effect {
        let max = (self.content_h() - ui::view_h(h)).max(0.0);
        match a {
            Action::Move(Dir::Down) => self.top = (self.top + 3.0 * LINE_H).min(max),
            Action::Move(Dir::Up) => self.top = (self.top - 3.0 * LINE_H).max(0.0),
            Action::Back => return Effect::Close,
            _ => {}
        }
        Effect::Nothing
    }

    pub fn describe(&self) -> String {
        format!("help top {}", self.top as i32)
    }

    pub fn draw(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32) {
        ui::title(g, t, s, w, "Keyboard shortcuts");
        let max = (self.content_h() - ui::view_h(h)).max(0.0);
        self.top = self.top.min(max);
        let top = crate::anim::follow(crate::app::K_LIST_Y + 2, self.top);
        g.push_clip(ui::view(s, w, h));
        let x = ui::left(w);
        let mut y = ui::TOP + 8.0 - top;
        for (group, rows) in &self.groups {
            let hd = t.shape(group, BODY * s, 800, None, 1);
            t.draw(g, &hd, (x + ui::PAD) * s, (y + 24.0) * s, SUBTEXT0);
            y += HEAD_H;
            for (name, keys) in rows {
                let p = Rect::new(x * s, y * s, ui::LIST_W * s, (LINE_H - 2.0) * s);
                g.rrect(p, 12.0 * s, alpha(SURFACE0, 0.6), None);
                let ks = t.shape(keys, BODY * s, 700, Some(ui::LIST_W * 0.55 * s), 1);
                let ns = t.shape(name, BODY * s, 700, Some(ui::LIST_W * 0.4 * s), 1);
                t.draw(g, &ns, p.x + ui::PAD * s, p.cy() - ns.height / 2.0, TEXT);
                t.draw(
                    g,
                    &ks,
                    p.right() - ui::PAD * s - ks.width,
                    p.cy() - ks.height / 2.0,
                    SUBTEXT0,
                );
                y += LINE_H;
            }
        }
        g.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_lists_every_binding_with_the_live_keys() {
        let o = std::collections::HashMap::from([("accept".to_owned(), vec!["a".to_owned()])]);
        let st = State::from_live(&bindings::live_with(&o));
        let all: Vec<_> = st.groups.iter().flat_map(|(_, r)| r.iter()).collect();
        assert_eq!(all.len(), bindings::BINDINGS.len());
        assert!(
            all.iter().any(|(n, k)| n == "Select" && k == "A"),
            "a remap shows"
        );
    }

    #[test]
    fn up_and_down_scroll_and_back_closes() {
        let mut st = State::from_live(&bindings::live_with(&Default::default()));
        assert_eq!(st.act(Action::Move(Dir::Down), 720.0), Effect::Nothing);
        assert!(st.top > 0.0);
        st.act(Action::Move(Dir::Up), 720.0);
        assert_eq!(st.top, 0.0);
        assert_eq!(st.act(Action::Back, 720.0), Effect::Close);
    }
}
