//! The text field (`GL-40`, `GL-41`): the text, a caret, an optional selection, the input
//! method's composition, and its drawing. It edits by clusters (a base character with its
//! combining marks, an emoji with its joiners) so the caret and Backspace never split one.

use crate::gfx::{Gfx, Rect};
use crate::text::Text;
use crate::theme::*;
use sdl3::keyboard::{Keycode, Mod};
use std::time::Instant;

pub const MAX_CHARS: usize = 256;
pub const FIELD_H: f32 = 56.0;
const PAD: f32 = 16.0;
const MASK: char = '\u{2022}';

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKey {
    Left(bool),
    Right(bool),
    Home(bool),
    End(bool),
    Backspace,
    Delete,
    SelectAll,
    Copy,
    Cut,
    Paste,
}

/// The editing key `keycode` with `mods` stands for, if it is one. These keys never reach
/// the shortcut table while a field has focus (`GL-41`).
pub fn edit_key(key: Option<Keycode>, mods: Mod) -> Option<EditKey> {
    let ctrl = mods.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
    let shift = mods.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
    Some(match key? {
        Keycode::Left => EditKey::Left(shift),
        Keycode::Right => EditKey::Right(shift),
        Keycode::Home => EditKey::Home(shift),
        Keycode::End => EditKey::End(shift),
        Keycode::Backspace => EditKey::Backspace,
        Keycode::Delete => EditKey::Delete,
        Keycode::Insert if shift => EditKey::Paste,
        Keycode::A if ctrl => EditKey::SelectAll,
        Keycode::C if ctrl => EditKey::Copy,
        Keycode::X if ctrl => EditKey::Cut,
        Keycode::V if ctrl => EditKey::Paste,
        _ => return None,
    })
}

/// True for the keys a focused field leaves to the shortcut table: moving off the field,
/// accepting and going back. Every other key either edits or types (`GL-41`).
pub fn navigation_key(key: Option<Keycode>) -> bool {
    matches!(
        key,
        Some(
            Keycode::Up
                | Keycode::Down
                | Keycode::Return
                | Keycode::KpEnter
                | Keycode::Escape
                | Keycode::Tab
                | Keycode::F3
        )
    )
}

/// The line under a focused field in Game Mode (`GL-41`).
pub fn steam_hint(env: &dyn Fn(&str) -> Option<String>) -> Option<&'static str> {
    env("SteamGameId")
        .filter(|v| !v.is_empty())
        .map(|_| "Steam + X opens the keyboard")
}

fn extends(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF
        | 0x3099 | 0x309A | 0x200D | 0xFE00..=0xFE0F | 0x1F3FB..=0x1F3FF
        | 0xE0100..=0xE01EF | 0xE0020..=0xE007F)
}

/// The byte offsets where a cluster starts, then the length of `s`.
fn bounds(s: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut joined = false;
    for (i, c) in s.char_indices() {
        if !(extends(c) || joined) || i == 0 {
            out.push(i);
        }
        joined = c == '\u{200D}';
    }
    out.push(s.len());
    out
}

fn prev(s: &str, i: usize) -> usize {
    bounds(s).into_iter().rev().find(|b| *b < i).unwrap_or(0)
}

fn next(s: &str, i: usize) -> usize {
    bounds(s).into_iter().find(|b| *b > i).unwrap_or(s.len())
}

/// The scroll that keeps the caret inside a field `inner` wide (all in px).
pub fn scroll_for(caret: f32, inner: f32, full: f32, scroll: f32) -> f32 {
    let mut s = scroll;
    if caret - s > inner - 2.0 {
        s = caret - inner + 2.0;
    }
    if caret - s < 0.0 {
        s = caret;
    }
    s.min((full - inner + 2.0).max(0.0)).max(0.0)
}

pub struct TextField {
    text: String,
    caret: usize,
    anchor: Option<usize>,
    pub password: bool,
    pub revealed: bool,
    pub placeholder: &'static str,
    comp: String,
    scroll: f32,
    edited: Instant,
    /// Where it was last drawn, in design px, for the input method's candidate window.
    pub area: Rect,
}

impl TextField {
    pub fn new(placeholder: &'static str) -> Self {
        Self {
            text: String::new(),
            caret: 0,
            anchor: None,
            password: false,
            revealed: false,
            placeholder,
            comp: String::new(),
            scroll: 0.0,
            edited: Instant::now(),
            area: Rect::new(0.0, 0.0, 0.0, 0.0),
        }
    }

    pub fn password(placeholder: &'static str) -> Self {
        Self {
            password: true,
            ..Self::new(placeholder)
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, s: &str) {
        self.text.clear();
        self.caret = 0;
        self.anchor = None;
        self.insert(s);
    }

    pub fn selection(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        (a != self.caret).then(|| (a.min(self.caret), a.max(self.caret)))
    }

    pub fn selected_text(&self) -> Option<String> {
        self.selection().map(|(a, b)| self.text[a..b].to_owned())
    }

    fn touch(&mut self) {
        self.edited = Instant::now();
    }

    fn delete_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection() else {
            self.anchor = None;
            return false;
        };
        self.text.replace_range(a..b, "");
        self.caret = a;
        self.anchor = None;
        true
    }

    /// Typed, committed or pasted text: replaces the selection, drops control characters
    /// (a pasted newline included) and stops at `MAX_CHARS`.
    pub fn insert(&mut self, s: &str) {
        self.comp.clear();
        self.delete_selection();
        let room = MAX_CHARS.saturating_sub(self.text.chars().count());
        let clean: String = s.chars().filter(|c| !c.is_control()).take(room).collect();
        self.text.insert_str(self.caret, &clean);
        self.caret += clean.len();
        self.touch();
    }

    /// The input method's pending text, drawn at the caret and not yet part of the text.
    pub fn set_composition(&mut self, s: &str) {
        self.comp = s.chars().filter(|c| !c.is_control()).collect();
        self.touch();
    }

    /// Applies an editing key. Returns the text for the clipboard after `Copy` and `Cut`;
    /// `Paste` is `insert` with the clipboard's text.
    pub fn key(&mut self, k: EditKey) -> Option<String> {
        self.touch();
        let mut copied = None;
        match k {
            EditKey::Left(sel) => match self.selection() {
                Some((a, _)) if !sel => self.go(false, a),
                _ => self.go(sel, prev(&self.text, self.caret)),
            },
            EditKey::Right(sel) => match self.selection() {
                Some((_, b)) if !sel => self.go(false, b),
                _ => self.go(sel, next(&self.text, self.caret)),
            },
            EditKey::Home(sel) => self.go(sel, 0),
            EditKey::End(sel) => self.go(sel, self.text.len()),
            EditKey::Backspace => {
                if !self.delete_selection() && self.caret > 0 {
                    let p = prev(&self.text, self.caret);
                    self.text.replace_range(p..self.caret, "");
                    self.caret = p;
                }
            }
            EditKey::Delete => {
                if !self.delete_selection() && self.caret < self.text.len() {
                    let n = next(&self.text, self.caret);
                    self.text.replace_range(self.caret..n, "");
                }
            }
            EditKey::SelectAll => {
                self.anchor = Some(0);
                self.caret = self.text.len();
            }
            EditKey::Copy => copied = self.selected_text(),
            EditKey::Cut => {
                copied = self.selected_text();
                self.delete_selection();
            }
            EditKey::Paste => {}
        }
        if self.password && !self.revealed {
            // A masked field never gives its text away.
            copied = None;
        }
        copied
    }

    fn go(&mut self, select: bool, to: usize) {
        if select {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = to;
        if self.anchor == Some(self.caret) {
            self.anchor = None;
        }
    }

    fn mask(&self, s: &str) -> String {
        if self.password && !self.revealed {
            std::iter::repeat_n(MASK, bounds(s).len().saturating_sub(1)).collect()
        } else {
            s.to_owned()
        }
    }

    /// What is drawn: the text with the composition at the caret, masked in a hidden password.
    pub fn shown(&self) -> String {
        format!(
            "{}{}{}",
            self.mask(&self.text[..self.caret]),
            self.comp,
            self.mask(&self.text[self.caret..])
        )
    }

    pub fn composing(&self) -> bool {
        !self.comp.is_empty()
    }

    pub fn toggle_reveal(&mut self) {
        self.revealed = !self.revealed;
    }

    fn caret_on(&self) -> bool {
        (self.edited.elapsed().as_millis() / 530).is_multiple_of(2)
    }

    /// Draws the field in `r` (design px). The ring is the screen's to draw, last.
    pub fn draw(&mut self, g: &mut Gfx, t: &mut Text, s: f32, r: Rect, focused: bool) {
        self.area = r;
        let p = Rect::new(r.x * s, r.y * s, r.w * s, r.h * s);
        g.rrect(
            p,
            RADIUS * s,
            if focused { SURFACE0 } else { MANTLE },
            Some((2.0 * s, SURFACE1)),
        );
        let inner = Rect::new(p.x + PAD * s, p.y, p.w - 2.0 * PAD * s, p.h);
        let px = BODY * s;
        let shown = self.shown();
        if shown.is_empty() {
            let sh = t.shape(self.placeholder, px, 400, Some(inner.w), 1);
            t.draw(g, &sh, inner.x, p.cy() - sh.height / 2.0, SUBTEXT0);
            if focused && self.caret_on() {
                g.rrect(
                    Rect::new(inner.x, p.cy() - px * 0.7, 2.0 * s, px * 1.4),
                    1.0 * s,
                    TEXT,
                    None,
                );
            }
            return;
        }
        let full = t.shape(&shown, px, 400, None, 1);
        if !focused {
            self.scroll = 0.0;
            let sh = t.shape(&shown, px, 400, Some(inner.w), 1);
            g.push_clip(inner);
            t.draw(g, &sh, inner.x, p.cy() - sh.height / 2.0, TEXT);
            g.pop_clip();
            return;
        }
        let before = self.mask(&self.text[..self.caret]);
        let upto = format!("{before}{}", self.comp);
        let caret_px = t.shape(&upto, px, 400, None, 1).width;
        self.scroll = scroll_for(caret_px, inner.w, full.width, self.scroll);
        g.push_clip(inner);
        let (x0, y0) = (inner.x - self.scroll, p.cy() - full.height / 2.0);
        if let Some((a, b)) = self.selection() {
            let xa = t.shape(&self.mask(&self.text[..a]), px, 400, None, 1).width;
            let xb = t.shape(&self.mask(&self.text[..b]), px, 400, None, 1).width;
            g.rrect(
                Rect::new(x0 + xa, p.cy() - px * 0.75, xb - xa, px * 1.5),
                4.0 * s,
                alpha(MAUVE, 0.4),
                None,
            );
        }
        t.draw(g, &full, x0, y0, TEXT);
        if self.composing() {
            let from = t.shape(&before, px, 400, None, 1).width;
            g.rrect(
                Rect::new(x0 + from, p.cy() + px * 0.7, caret_px - from, 2.0 * s),
                0.0,
                TEXT,
                None,
            );
        }
        if self.caret_on() {
            g.rrect(
                Rect::new(x0 + caret_px, p.cy() - px * 0.7, 2.0 * s, px * 1.4),
                1.0 * s,
                TEXT,
                None,
            );
        }
        g.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(s: &str) -> TextField {
        let mut f = TextField::new("x");
        f.insert(s);
        f
    }

    #[test]
    fn typing_and_deleting_happen_at_the_caret() {
        let mut f = field("helo");
        f.key(EditKey::Left(false));
        f.insert("l");
        assert_eq!(f.text(), "hello");
        f.key(EditKey::Home(false));
        f.key(EditKey::Delete);
        assert_eq!(f.text(), "ello");
        f.key(EditKey::Backspace);
        assert_eq!(f.text(), "ello", "nothing before the caret");
        f.key(EditKey::End(false));
        f.key(EditKey::Backspace);
        assert_eq!(f.text(), "ell");
        f.key(EditKey::Delete);
        assert_eq!(f.text(), "ell", "nothing after the caret");
    }

    #[test]
    fn a_combining_mark_or_an_emoji_moves_and_deletes_as_one() {
        let mut f = field("e\u{301}x");
        f.key(EditKey::Left(false));
        f.key(EditKey::Left(false));
        assert_eq!(f.caret, 0, "the accent did not stop the caret");
        f.key(EditKey::Delete);
        assert_eq!(f.text(), "x");
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        let mut f = field(&format!("a{family}"));
        f.key(EditKey::Backspace);
        assert_eq!(f.text(), "a");
        let mut w = field("日本語");
        w.key(EditKey::Left(false));
        w.key(EditKey::Backspace);
        assert_eq!(w.text(), "日語", "a wide glyph is one character");
    }

    #[test]
    fn a_selection_is_replaced_cut_and_copied() {
        let mut f = field("hello world");
        f.key(EditKey::Home(false));
        for _ in 0..5 {
            f.key(EditKey::Right(true));
        }
        assert_eq!(f.selected_text().as_deref(), Some("hello"));
        assert_eq!(f.key(EditKey::Copy).as_deref(), Some("hello"));
        f.insert("bye");
        assert_eq!(f.text(), "bye world");
        f.key(EditKey::SelectAll);
        assert_eq!(f.key(EditKey::Cut).as_deref(), Some("bye world"));
        assert_eq!(f.text(), "");
        f.insert("a");
        f.key(EditKey::Left(true));
        f.key(EditKey::Right(false));
        assert_eq!(f.selection(), None, "Right collapses the selection");
        assert_eq!(f.caret, 1);
    }

    #[test]
    fn a_paste_drops_newlines_and_stops_at_the_limit() {
        let mut f = field("");
        f.insert("one\ntwo\r\n\tthree");
        assert_eq!(f.text(), "onetwothree");
        f.insert(&"x".repeat(1000));
        assert_eq!(f.text().chars().count(), MAX_CHARS);
    }

    #[test]
    fn a_password_is_masked_and_not_copied_until_shown() {
        let mut f = TextField::password("Password");
        f.insert("p@ss é");
        assert_eq!(f.shown(), "\u{2022}".repeat(6));
        f.key(EditKey::SelectAll);
        assert_eq!(f.key(EditKey::Copy), None);
        f.toggle_reveal();
        assert_eq!(f.shown(), "p@ss é");
        assert_eq!(f.key(EditKey::Copy).as_deref(), Some("p@ss é"));
    }

    #[test]
    fn a_composition_shows_at_the_caret_and_is_replaced_by_the_commit() {
        let mut f = field("ab");
        f.key(EditKey::Left(false));
        f.set_composition("に");
        assert_eq!(f.shown(), "aにb");
        assert!(f.composing());
        f.insert("日");
        assert_eq!(f.shown(), "a日b");
        assert!(!f.composing());
    }

    #[test]
    fn the_scroll_keeps_the_caret_in_view() {
        assert_eq!(scroll_for(50.0, 200.0, 300.0, 0.0), 0.0);
        assert_eq!(scroll_for(260.0, 200.0, 300.0, 0.0), 62.0);
        assert_eq!(scroll_for(10.0, 200.0, 300.0, 62.0), 10.0);
        assert_eq!(scroll_for(300.0, 200.0, 300.0, 0.0), 102.0);
        assert_eq!(
            scroll_for(5.0, 200.0, 100.0, 40.0),
            0.0,
            "short text never scrolls"
        );
    }

    #[test]
    fn keys_map_to_edits_and_navigation_stays_with_the_shortcuts() {
        use Keycode as K;
        assert_eq!(
            edit_key(Some(K::Left), Mod::LSHIFTMOD),
            Some(EditKey::Left(true))
        );
        assert_eq!(edit_key(Some(K::V), Mod::LCTRLMOD), Some(EditKey::Paste));
        assert_eq!(edit_key(Some(K::V), Mod::empty()), None, "a plain v types");
        assert_eq!(
            edit_key(Some(K::Backspace), Mod::empty()),
            Some(EditKey::Backspace)
        );
        assert!(navigation_key(Some(K::Down)) && navigation_key(Some(K::Escape)));
        assert!(!navigation_key(Some(K::O)) && !navigation_key(Some(K::Space)));
    }

    #[test]
    fn the_steam_hint_shows_only_in_game_mode() {
        assert!(steam_hint(&|_| None).is_none());
        assert!(steam_hint(&|_| Some(String::new())).is_none());
        assert_eq!(
            steam_hint(&|k| (k == "SteamGameId").then(|| "1".to_owned())),
            Some("Steam + X opens the keyboard")
        );
    }

    #[test]
    fn trailing_spaces_and_wide_glyphs_have_a_width_to_put_the_caret_after() {
        let mut t = Text::new(256);
        let a = t.shape("a", 20.0, 400, None, 1).width;
        let b = t.shape("a  ", 20.0, 400, None, 1).width;
        assert!(b > a + 3.0, "{b} against {a}");
        let m = t.shape("\u{2022}\u{2022}", 20.0, 400, None, 1).width;
        assert!(m > 8.0, "the mask glyph is in the font: {m}");
    }
}
