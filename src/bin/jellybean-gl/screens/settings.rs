//! The settings screen (`GL-60`, `SET-1` to `SET-10`): rows under headings, values changed
//! with `left` and `right`, each change written to `config.ini` by `config::write_value`.

use super::{Effect, ui};
use crate::gfx::{Gfx, Rect};
use crate::input::Action;
use crate::nav::Dir;
use crate::text::Text;
use crate::theme::*;
use jellybean::config::{self, Fullscreen, SubtitleMode};
use std::sync::Mutex;

/// The settings as they are now: `config.ini` at start, then what this screen changed.
#[derive(Clone)]
pub struct Live {
    pub max_bitrate_mbps: u32,
    pub audio_language: String,
    pub subtitle_language: String,
    pub subtitles: SubtitleMode,
    pub fullscreen: Fullscreen,
    pub check_updates: bool,
    pub animations: bool,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);

pub fn live() -> Live {
    let mut g = LIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    g.get_or_insert_with(|| {
        let c = config::get();
        Live {
            max_bitrate_mbps: c.max_bitrate_mbps,
            audio_language: c.audio_language.clone(),
            subtitle_language: c.subtitle_language.clone(),
            subtitles: c.subtitles,
            fullscreen: c.fullscreen,
            check_updates: c.check_updates,
            animations: c.animations,
        }
    })
    .clone()
}

/// `[playback] max_bitrate` in bits per second for `PlaybackInfo`; none for no limit.
pub fn max_bitrate_bps() -> Option<i64> {
    match live().max_bitrate_mbps {
        0 => None,
        n => Some(i64::from(n) * 1_000_000),
    }
}

/// What the next title picks first, from the settings as they are now (`GL-43`, `PLAY-12`).
pub fn track_prefs() -> jellybean::tracks::Prefs {
    let l = live();
    jellybean::tracks::Prefs {
        audio_language: l.audio_language,
        subtitle_language: l.subtitle_language,
        subtitles: l.subtitles,
    }
}

/// Stores a value written to `config.ini` in the live settings.
pub fn apply_live(key: &str, value: &str) {
    let mut l = live();
    match key {
        "max_bitrate" => l.max_bitrate_mbps = config::parse_max_bitrate(value),
        "audio_language" => l.audio_language = config::parse_language(value),
        "subtitle_language" => l.subtitle_language = config::parse_language(value),
        "subtitles" => {
            l.subtitles = match value {
                "off" => SubtitleMode::Off,
                "always" => SubtitleMode::Always,
                _ => SubtitleMode::Auto,
            }
        }
        "fullscreen" => l.fullscreen = fullscreen_of(value),
        "check" => l.check_updates = value == "true",
        "animations" => {
            l.animations = value != "off";
            crate::anim::set_enabled(l.animations);
        }
        _ => {}
    }
    *LIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(l);
}

pub fn fullscreen_of(value: &str) -> Fullscreen {
    match value {
        "true" => Fullscreen::Always,
        "false" => Fullscreen::Never,
        _ => Fullscreen::Auto,
    }
}

pub type Options = Vec<(String, String)>;

fn pairs(list: &[(&str, &str)]) -> Options {
    list.iter()
        .map(|(l, v)| ((*l).to_owned(), (*v).to_owned()))
        .collect()
}

/// `options` with `current` selected, added at the end when it is not there (`SET-3`).
fn with_current(
    mut options: Options,
    current: &str,
    label: impl Fn(&str) -> String,
) -> (Options, usize) {
    let found = options
        .iter()
        .position(|(_, v)| v.eq_ignore_ascii_case(current));
    let idx = found.unwrap_or_else(|| {
        options.push((label(current), current.to_owned()));
        options.len() - 1
    });
    (options, idx)
}

pub fn bitrate_options(mbps: u32) -> (Options, usize) {
    let mut o = vec![("Auto".to_owned(), "0".to_owned())];
    for n in [40, 20, 10, 8, 4, 2] {
        o.push((format!("{n} Mbps"), n.to_string()));
    }
    with_current(o, &mbps.to_string(), |v| format!("{v} Mbps"))
}

const LANGUAGES: [(&str, &str); 12] = [
    ("English", "eng"),
    ("French", "fra"),
    ("German", "deu"),
    ("Spanish", "spa"),
    ("Italian", "ita"),
    ("Portuguese", "por"),
    ("Dutch", "nld"),
    ("Swedish", "swe"),
    ("Russian", "rus"),
    ("Japanese", "jpn"),
    ("Korean", "kor"),
    ("Chinese", "zho"),
];

pub fn language_options(current: &str) -> (Options, usize) {
    let mut o = vec![("Server default".to_owned(), "server".to_owned())];
    o.extend(
        LANGUAGES
            .iter()
            .map(|(n, c)| ((*n).to_owned(), (*c).to_owned())),
    );
    let current = if current.is_empty() {
        "server"
    } else {
        current
    };
    with_current(o, current, str::to_uppercase)
}

pub fn subtitle_options(m: SubtitleMode) -> (Options, usize) {
    with_current(
        pairs(&[("Off", "off"), ("Auto", "auto"), ("Always", "always")]),
        m.as_str(),
        str::to_owned,
    )
}

pub fn fullscreen_options(f: Fullscreen) -> (Options, usize) {
    let v = match f {
        Fullscreen::Auto => "auto",
        Fullscreen::Always => "true",
        Fullscreen::Never => "false",
    };
    with_current(
        pairs(&[("Auto", "auto"), ("On", "true"), ("Off", "false")]),
        v,
        str::to_owned,
    )
}

fn on_off(on: bool) -> (Options, usize) {
    (pairs(&[("On", "true"), ("Off", "false")]), usize::from(!on))
}

/// The index after moving `dir` places in a list of `len`, wrapping round (`SET-2`).
pub fn step(idx: usize, len: usize, dir: i32) -> usize {
    ((idx as i64 + i64::from(dir)).rem_euclid(len as i64)) as usize
}

pub enum Row {
    Head(&'static str),
    Pick {
        label: &'static str,
        section: &'static str,
        key: &'static str,
        options: Options,
        idx: usize,
    },
    Act(&'static str, Effect),
    /// The update on offer: opens the update screen (`UPD-3`, `UPD-4`).
    Update(String),
    Info(String),
}

impl Row {
    fn focusable(&self) -> bool {
        matches!(self, Row::Pick { .. } | Row::Act(..) | Row::Update(_))
    }

    fn height(&self) -> f32 {
        match self {
            Row::Head(_) => 52.0,
            Row::Info(_) => 40.0,
            _ => ui::ROW_H + ui::GAP,
        }
    }
}

/// What the screen needs to know about the accounts when it opens.
pub struct Account {
    pub can_sign_out: bool,
    /// `Update to X`, `Restart for X` or a state line, and whether it opens the update screen.
    pub update: Option<(String, bool)>,
}

pub struct State {
    pub rows: Vec<Row>,
    pub focus: usize,
    pub top: f32,
    pub status: String,
    pub writable: Result<(), config::Blocked>,
}

pub fn rows(l: &Live, acct: &Account) -> Vec<Row> {
    let pick = |label, section, key, (options, idx)| Row::Pick {
        label,
        section,
        key,
        options,
        idx,
    };
    let mut r = vec![
        Row::Head("Playback"),
        pick(
            "Max bitrate",
            "playback",
            "max_bitrate",
            bitrate_options(l.max_bitrate_mbps),
        ),
        pick(
            "Audio language",
            "playback",
            "audio_language",
            language_options(&l.audio_language),
        ),
        pick(
            "Subtitle language",
            "playback",
            "subtitle_language",
            language_options(&l.subtitle_language),
        ),
        pick(
            "Subtitles",
            "playback",
            "subtitles",
            subtitle_options(l.subtitles),
        ),
        Row::Head("Window"),
        pick(
            "Fullscreen",
            "window",
            "fullscreen",
            fullscreen_options(l.fullscreen),
        ),
        Row::Head("Appearance"),
        pick(
            "Animations",
            "appearance",
            "animations",
            (
                pairs(&[("On", "on"), ("Off", "off")]),
                usize::from(!l.animations),
            ),
        ),
        Row::Head("Updates"),
        pick(
            "Check for updates",
            "updates",
            "check",
            on_off(l.check_updates),
        ),
    ];
    match &acct.update {
        Some((label, true)) => r.push(Row::Update(label.clone())),
        Some((line, false)) => r.push(Row::Info(line.clone())),
        None => {}
    }
    r.push(Row::Head("Account"));
    if acct.can_sign_out {
        r.push(Row::Act("Sign out", Effect::SignOutCurrent));
    }
    r.push(Row::Act("Switch server", Effect::OpenServers));
    r.push(Row::Head("About"));
    r.push(Row::Act("Keyboard shortcuts", Effect::OpenHelp));
    r.push(Row::Info(format!(
        "Jellybean {}",
        env!("CARGO_PKG_VERSION")
    )));
    // ABOUT ROW HOOK: more About lines (the update state) go above the credit line.
    r.push(Row::Info(
        "Colours: Catppuccin Mocha (catppuccin.com)".to_owned(),
    ));
    r
}

impl State {
    pub fn new(acct: &Account) -> Self {
        Self::with(rows(&live(), acct), config::writable(&config::dir()))
    }

    pub fn with(rows: Vec<Row>, writable: Result<(), config::Blocked>) -> Self {
        let focus = rows.iter().position(Row::focusable).unwrap_or(0);
        let status = writable
            .err()
            .map_or(String::new(), |b| b.reason().to_owned());
        Self {
            rows,
            focus,
            top: 0.0,
            status,
            writable,
        }
    }

    fn layout(&self) -> Vec<(f32, f32)> {
        let mut y = ui::ROOM_PX;
        self.rows
            .iter()
            .map(|r| {
                let at = (y, r.height());
                y += r.height();
                at
            })
            .collect()
    }

    fn move_focus(&mut self, down: bool) {
        let n = self.rows.len();
        let next = if down {
            (self.focus + 1..n).find(|&i| self.rows[i].focusable())
        } else {
            (0..self.focus).rev().find(|&i| self.rows[i].focusable())
        };
        if let Some(i) = next {
            self.focus = i;
        }
    }

    fn adjust(&mut self, dir: i32) -> Effect {
        if self.writable.is_err() {
            return Effect::Nothing;
        }
        let Some(Row::Pick {
            section,
            key,
            options,
            idx,
            ..
        }) = self.rows.get_mut(self.focus)
        else {
            return Effect::Nothing;
        };
        *idx = step(*idx, options.len(), dir);
        Effect::Write {
            section,
            key,
            value: options[*idx].1.clone(),
        }
    }

    pub fn act(&mut self, a: Action) -> Effect {
        match a {
            Action::Move(Dir::Up) => self.move_focus(false),
            Action::Move(Dir::Down) => self.move_focus(true),
            Action::Move(Dir::Left) => return self.adjust(-1),
            Action::Move(Dir::Right) => return self.adjust(1),
            Action::Accept => {
                if let Some(Row::Act(_, e)) = self.rows.get(self.focus) {
                    return e.clone();
                }
                if let Some(Row::Update(_)) = self.rows.get(self.focus) {
                    return Effect::OpenUpdate;
                }
                return self.adjust(1);
            }
            Action::Back => return Effect::Close,
            _ => {}
        }
        Effect::Nothing
    }

    pub fn describe(&self) -> String {
        match self.rows.get(self.focus) {
            Some(Row::Pick {
                label,
                options,
                idx,
                ..
            }) => format!("settings {label}={}", options[*idx].0),
            Some(Row::Act(label, _)) => format!("settings {label}"),
            Some(Row::Update(label)) => format!("settings {label}"),
            _ => "settings".to_owned(),
        }
    }

    pub fn draw(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32) {
        ui::title(g, t, s, w, "Settings");
        let lay = self.layout();
        if let Some(&(y, hh)) = lay.get(self.focus) {
            let (y, hh) = match self.focus.checked_sub(1).map(|i| (&self.rows[i], lay[i])) {
                Some((Row::Head(_), (hy, hh0))) => (hy, hh + hh0),
                _ => (y, hh),
            };
            ui::keep_visible(&mut self.top, y, hh, ui::view_h(h));
        }
        let top = crate::anim::follow(crate::app::K_LIST_Y, self.top);
        g.push_clip(ui::view(s, w, h));
        let x = ui::left(w);
        let mut ringed = None;
        for (i, row) in self.rows.iter().enumerate() {
            let (y, hh) = lay[i];
            let ry = ui::TOP + y - top;
            if ry + hh < ui::TOP - 8.0 || ry > h {
                continue;
            }
            let focused = i == self.focus;
            let r = Rect::new(x, ry, ui::LIST_W, ui::ROW_H);
            match row {
                Row::Head(text) => {
                    let sh = t.shape(text, BODY * s, 800, None, 1);
                    t.draw(g, &sh, (x + 16.0) * s, (ry + 22.0) * s, SUBTEXT0);
                }
                Row::Info(text) => {
                    let sh = t.shape(text, BODY * s, 400, Some(ui::LIST_W * s), 1);
                    t.draw(g, &sh, (x + 16.0) * s, (ry + 6.0) * s, SUBTEXT0);
                }
                Row::Pick {
                    label,
                    options,
                    idx,
                    ..
                } => {
                    let v = &options[*idx].0;
                    let shown = if self.writable.is_ok() {
                        format!("\u{2039}  {v}  \u{203a}")
                    } else {
                        v.clone()
                    };
                    ui::row(g, t, s, r, label, &shown, focused);
                }
                Row::Act(label, _) => ui::row(g, t, s, r, label, "", focused),
                Row::Update(label) => ui::row(g, t, s, r, label, "", focused),
            }
            if focused {
                ringed = Some(r);
            }
        }
        if let Some(r) = ringed {
            ui::ring(g, s, r, 0x6_0000 + self.focus as u64);
        }
        g.pop_clip();
        ui::status(g, t, s, w, h, &self.status);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live0() -> Live {
        Live {
            max_bitrate_mbps: 0,
            audio_language: String::new(),
            subtitle_language: "fra".into(),
            subtitles: SubtitleMode::Auto,
            fullscreen: Fullscreen::Auto,
            check_updates: true,
            animations: true,
        }
    }

    fn state(writable: Result<(), config::Blocked>) -> State {
        State::with(
            rows(
                &live0(),
                &Account {
                    can_sign_out: true,
                    update: None,
                },
            ),
            writable,
        )
    }

    #[test]
    fn a_list_wraps_both_ways() {
        assert_eq!(step(0, 7, -1), 6);
        assert_eq!(step(6, 7, 1), 0);
    }

    #[test]
    fn bitrate_has_the_listed_values_and_keeps_an_unknown_one() {
        let (o, i) = bitrate_options(0);
        assert_eq!(
            o.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(),
            [
                "Auto", "40 Mbps", "20 Mbps", "10 Mbps", "8 Mbps", "4 Mbps", "2 Mbps"
            ]
        );
        assert_eq!(i, 0);
        let (o, i) = bitrate_options(15);
        assert_eq!((o[i].0.as_str(), o.len()), ("15 Mbps", 8));
    }

    #[test]
    fn right_changes_the_value_and_says_what_to_write() {
        let mut st = state(Ok(()));
        assert_eq!(
            st.act(Action::Move(Dir::Right)),
            Effect::Write {
                section: "playback",
                key: "max_bitrate",
                value: "40".into()
            }
        );
        assert_eq!(
            st.act(Action::Move(Dir::Left)),
            Effect::Write {
                section: "playback",
                key: "max_bitrate",
                value: "0".into()
            }
        );
        st.act(Action::Move(Dir::Down));
        st.act(Action::Move(Dir::Down));
        assert_eq!(st.describe(), "settings Subtitle language=French");
        st.act(Action::Move(Dir::Down));
        assert_eq!(
            st.act(Action::Accept),
            Effect::Write {
                section: "playback",
                key: "subtitles",
                value: "always".into()
            },
            "accept moves a list to its next value"
        );
    }

    #[test]
    fn a_read_only_file_changes_nothing() {
        let mut st = state(Err(config::Blocked::Symlink));
        assert_eq!(st.act(Action::Move(Dir::Right)), Effect::Nothing);
        assert!(st.status.contains("managed elsewhere"));
    }

    #[test]
    fn focus_skips_headings_and_stays_at_the_ends() {
        let mut st = state(Ok(()));
        st.act(Action::Move(Dir::Up));
        assert_eq!(st.describe(), "settings Max bitrate=Auto");
        for _ in 0..30 {
            st.act(Action::Move(Dir::Down));
        }
        assert_eq!(st.describe(), "settings Keyboard shortcuts");
        assert_eq!(st.act(Action::Back), Effect::Close);
        assert_eq!(st.act(Action::Menu), Effect::Nothing);
    }

    #[test]
    fn the_update_row_is_under_updates_and_opens_the_update_screen() {
        let acct = |update| Account {
            can_sign_out: false,
            update,
        };
        let mut st = State::with(
            rows(&live0(), &acct(Some(("Update to 9.9.9".into(), true)))),
            Ok(()),
        );
        let at = st
            .rows
            .iter()
            .position(|r| matches!(r, Row::Update(_)))
            .expect("the row");
        assert!(matches!(st.rows[at - 1], Row::Pick { key: "check", .. }));
        assert!(matches!(st.rows[at + 1], Row::Head("Account")));
        st.focus = at;
        assert_eq!(st.act(Action::Accept), Effect::OpenUpdate);
        let line = rows(&live0(), &acct(Some(("Checking\u{2026}".into(), false))));
        assert!(
            line.iter()
                .any(|r| matches!(r, Row::Info(t) if t == "Checking\u{2026}"))
        );
        let none = rows(&live0(), &acct(None));
        assert!(!none.iter().any(|r| matches!(r, Row::Update(_))));
    }

    #[test]
    fn the_track_choice_reads_the_live_settings() {
        apply_live("audio_language", "fra");
        apply_live("subtitle_language", "deu");
        apply_live("subtitles", "always");
        let p = track_prefs();
        assert_eq!(p.audio_language, "fra");
        assert_eq!(p.subtitle_language, "deu");
        assert_eq!(p.subtitles, SubtitleMode::Always);
    }

    #[test]
    fn rows_are_at_least_64_px_and_text_at_least_20() {
        const { assert!(ui::ROW_H >= 64.0) };
        const { assert!(BODY >= 20.0) };
        let st = state(Ok(()));
        assert!(st.rows.iter().any(|r| matches!(r, Row::Act("Sign out", _))));
        let st = State::with(
            rows(
                &live0(),
                &Account {
                    can_sign_out: false,
                    update: None,
                },
            ),
            Ok(()),
        );
        assert!(!st.rows.iter().any(|r| matches!(r, Row::Act("Sign out", _))));
    }

    #[test]
    fn the_ring_is_drawn_after_the_rows() {
        let src = include_str!("settings.rs");
        let body = &src[src.find("pub fn draw").unwrap()..];
        assert!(body.find("ui::ring").unwrap() > body.find("for (i, row)").unwrap());
    }
}
