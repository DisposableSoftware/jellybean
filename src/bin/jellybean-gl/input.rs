//! Input (`GL-6`): SDL keys and gamepad buttons become the app's actions. Key names and
//! defaults are the shared `bindings::BINDINGS`, with the overrides of `keybindings.ini`.

use crate::nav::Dir;
use jellybean::bindings::BINDINGS;
use sdl3::gamepad::{Axis, Button};
use sdl3::keyboard::{Keycode, Mod};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Move(Dir),
    Accept,
    Back,
    Menu,
    Options,
    Help,
    Next,
    Previous,
    PlayPause,
    SeekBack,
    SeekForward,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Spec {
    key: Option<Keycode>,
    raw: Option<u16>,
    ctrl: bool,
    shift: bool,
    alt: bool,
}

fn keys_for(name: &str) -> Vec<(Option<Keycode>, Option<u16>, Option<bool>)> {
    let k = |c: Keycode| vec![(Some(c), None, None)];
    match name {
        "Up" => k(Keycode::Up),
        "Down" => k(Keycode::Down),
        "Left" => k(Keycode::Left),
        "Right" => k(Keycode::Right),
        "Return" => k(Keycode::Return),
        "KP_Enter" => k(Keycode::KpEnter),
        "Escape" => k(Keycode::Escape),
        "BackSpace" => k(Keycode::Backspace),
        "F10" => k(Keycode::F10),
        "space" => k(Keycode::Space),
        "MenuKB" => vec![
            (Some(Keycode::Menu), None, None),
            (Some(Keycode::Application), None, None),
        ],
        "AudioPlay" => k(Keycode::MediaPlay),
        "AudioPause" => k(Keycode::MediaPause),
        "AudioRewind" => k(Keycode::MediaRewind),
        "AudioForward" => k(Keycode::MediaFastForward),
        "AudioNext" => k(Keycode::MediaNextTrack),
        "AudioPrev" => k(Keycode::MediaPreviousTrack),
        "question" => vec![
            (Some(Keycode::Question), None, None),
            (Some(Keycode::Slash), None, Some(true)),
        ],
        n if n.chars().count() == 1 => {
            let c = n.chars().next().unwrap().to_ascii_lowercase();
            Keycode::from_u32(c as u32)
                .map(|c| vec![(Some(c), None, None)])
                .unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

/// A GTK accelerator (`<Ctrl>Left`, `o`, `0x10081160`) as the SDL keys that match it. A hex
/// keyval is XKB's `0x10081000 + evdev code`, and SDL hands Wayland's raw code, which is the
/// evdev code plus 8 (`KEY-4`).
fn parse(accel: &str) -> Vec<Spec> {
    let mut rest = accel;
    let (mut ctrl, mut shift, mut alt) = (false, false, false);
    while let Some(r) = rest.strip_prefix('<') {
        let Some((m, tail)) = r.split_once('>') else {
            return Vec::new();
        };
        match m.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => ctrl = true,
            "shift" => shift = true,
            "alt" => alt = true,
            _ => return Vec::new(),
        }
        rest = tail;
    }
    if let Some(hex) = rest.strip_prefix("0x") {
        return u32::from_str_radix(hex, 16)
            .ok()
            .and_then(|v| v.checked_sub(0x1008_1000))
            .map(|code| {
                vec![Spec {
                    key: None,
                    raw: Some(code as u16 + 8),
                    ctrl,
                    shift,
                    alt,
                }]
            })
            .unwrap_or_default();
    }
    keys_for(rest)
        .into_iter()
        .map(|(key, raw, need_shift)| Spec {
            key,
            raw,
            ctrl,
            shift: shift || need_shift.unwrap_or(false),
            alt,
        })
        .collect()
}

fn action_for(name: &str) -> Option<Action> {
    Some(match name {
        "up" => Action::Move(Dir::Up),
        "down" => Action::Move(Dir::Down),
        "left" => Action::Move(Dir::Left),
        "right" => Action::Move(Dir::Right),
        "accept" => Action::Accept,
        "back" => Action::Back,
        "menu" => Action::Menu,
        "options" => Action::Options,
        "show-help" => Action::Help,
        "next" => Action::Next,
        "previous" => Action::Previous,
        "play-pause" => Action::PlayPause,
        "seek-back" => Action::SeekBack,
        "seek-forward" => Action::SeekForward,
        "quit" => Action::Quit,
        _ => return None,
    })
}

pub struct KeyMap(Vec<(Spec, Action)>);

impl KeyMap {
    pub fn new(overrides: &HashMap<String, Vec<String>>) -> Self {
        let mut v = Vec::new();
        for (name, _, _, defaults) in BINDINGS {
            let Some(action) = action_for(name) else {
                continue;
            };
            let accels: Vec<String> = match overrides.get(*name) {
                Some(custom) => custom.clone(),
                None => defaults.iter().map(|s| s.to_string()).collect(),
            };
            for a in accels {
                for spec in parse(&a) {
                    v.push((spec, action));
                }
            }
        }
        Self(v)
    }

    pub fn lookup(&self, key: Option<Keycode>, raw: u16, mods: Mod) -> Option<Action> {
        let ctrl = mods.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
        let shift = mods.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
        let alt = mods.intersects(Mod::LALTMOD | Mod::RALTMOD);
        self.0
            .iter()
            .find(|(s, _)| {
                let same = match (s.key, s.raw) {
                    (Some(k), _) => key == Some(k),
                    (None, Some(r)) => raw == r,
                    _ => false,
                };
                same && s.ctrl == ctrl
                    && s.alt == alt
                    && (s.shift == shift || s.key == Some(Keycode::Question))
            })
            .map(|(_, a)| *a)
    }
}

pub fn button_action(b: Button) -> Option<Action> {
    Some(match b {
        Button::DPadUp => Action::Move(Dir::Up),
        Button::DPadDown => Action::Move(Dir::Down),
        Button::DPadLeft => Action::Move(Dir::Left),
        Button::DPadRight => Action::Move(Dir::Right),
        Button::South => Action::Accept,
        Button::East => Action::Back,
        Button::Start => Action::Menu,
        Button::West => Action::Options,
        Button::LeftShoulder => Action::Previous,
        Button::RightShoulder => Action::Next,
        _ => return None,
    })
}

/// The left stick as four buttons with a dead zone, repeating while held like a key.
pub struct Stick {
    x: i16,
    y: i16,
    held: Option<Dir>,
    next: Instant,
}

const DEAD: i16 = 16000;
const FIRST_REPEAT: Duration = Duration::from_millis(350);
const REPEAT: Duration = Duration::from_millis(110);

impl Stick {
    pub fn new(now: Instant) -> Self {
        Self {
            x: 0,
            y: 0,
            held: None,
            next: now,
        }
    }

    fn dir(&self) -> Option<Dir> {
        let (ax, ay) = (self.x.unsigned_abs(), self.y.unsigned_abs());
        if ax.max(ay) < DEAD as u16 {
            None
        } else if ax >= ay {
            Some(if self.x > 0 { Dir::Right } else { Dir::Left })
        } else {
            Some(if self.y > 0 { Dir::Down } else { Dir::Up })
        }
    }

    /// An axis moved. Returns the move when the stick newly points somewhere.
    pub fn axis(&mut self, axis: Axis, value: i16, now: Instant) -> Option<Dir> {
        match axis {
            Axis::LeftX => self.x = value,
            Axis::LeftY => self.y = value,
            _ => return None,
        }
        let d = self.dir();
        if d != self.held {
            self.held = d;
            self.next = now + FIRST_REPEAT;
            return d;
        }
        None
    }

    /// Repeats the held direction.
    pub fn repeat(&mut self, now: Instant) -> Option<Dir> {
        let d = self.held?;
        if now >= self.next {
            self.next = now + REPEAT;
            return Some(d);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> KeyMap {
        KeyMap::new(&HashMap::new())
    }

    #[test]
    fn the_default_keys_give_the_actions() {
        let m = map();
        let n = Mod::NOMOD;
        assert_eq!(
            m.lookup(Some(Keycode::Up), 0, n),
            Some(Action::Move(Dir::Up))
        );
        assert_eq!(m.lookup(Some(Keycode::Return), 0, n), Some(Action::Accept));
        assert_eq!(m.lookup(Some(Keycode::Escape), 0, n), Some(Action::Back));
        assert_eq!(m.lookup(Some(Keycode::Backspace), 0, n), Some(Action::Back));
        assert_eq!(m.lookup(Some(Keycode::F10), 0, n), Some(Action::Menu));
        assert_eq!(m.lookup(Some(Keycode::O), 0, n), Some(Action::Options));
        assert_eq!(
            m.lookup(Some(Keycode::Left), 0, Mod::LCTRLMOD),
            Some(Action::SeekBack)
        );
        assert_eq!(
            m.lookup(Some(Keycode::N), 0, Mod::LSHIFTMOD),
            Some(Action::Next)
        );
        assert_eq!(
            m.lookup(Some(Keycode::P), 0, Mod::RSHIFTMOD),
            Some(Action::Previous)
        );
        assert_eq!(
            m.lookup(Some(Keycode::MediaPlay), 0, n),
            Some(Action::PlayPause)
        );
        assert_eq!(
            m.lookup(Some(Keycode::Q), 0, Mod::LCTRLMOD),
            Some(Action::Quit)
        );
        assert_eq!(m.lookup(Some(Keycode::Q), 0, n), None);
        assert_eq!(
            m.lookup(Some(Keycode::N), 0, n),
            None,
            "n alone is not Next"
        );
    }

    #[test]
    fn a_cec_key_with_no_name_matches_by_its_raw_code() {
        // 0x10081160 is evdev 0x160 (KEY_OK); Wayland reports it as 0x168.
        assert_eq!(map().lookup(None, 0x168, Mod::NOMOD), Some(Action::Accept));
        // 0x100810ae is evdev 0xae (KEY_EXIT).
        assert_eq!(map().lookup(None, 0xb6, Mod::NOMOD), Some(Action::Back));
    }

    #[test]
    fn overrides_replace_the_defaults_of_one_action() {
        let o = HashMap::from([("accept".to_owned(), vec!["a".to_owned()])]);
        let m = KeyMap::new(&o);
        assert_eq!(
            m.lookup(Some(Keycode::A), 0, Mod::NOMOD),
            Some(Action::Accept)
        );
        assert_eq!(m.lookup(Some(Keycode::Return), 0, Mod::NOMOD), None);
        assert_eq!(
            m.lookup(Some(Keycode::Escape), 0, Mod::NOMOD),
            Some(Action::Back)
        );
    }

    #[test]
    fn every_binding_of_the_table_parses() {
        for (name, _, _, accels) in BINDINGS {
            for a in *accels {
                assert!(!parse(a).is_empty(), "{name}: {a}");
            }
        }
    }

    #[test]
    fn every_binding_has_an_action_but_the_window_ones() {
        for (name, _, _, _) in BINDINGS {
            let gtk_only = ["new-window", "close-window"].contains(name);
            assert_eq!(action_for(name).is_none(), gtk_only, "{name}");
        }
        assert_eq!(
            map().lookup(Some(Keycode::Question), 0, Mod::NOMOD),
            Some(Action::Help)
        );
    }

    #[test]
    fn gamepad_buttons_map_to_actions() {
        assert_eq!(button_action(Button::South), Some(Action::Accept));
        assert_eq!(button_action(Button::East), Some(Action::Back));
        assert_eq!(button_action(Button::Start), Some(Action::Menu));
        assert_eq!(
            button_action(Button::DPadDown),
            Some(Action::Move(Dir::Down))
        );
        assert_eq!(button_action(Button::RightShoulder), Some(Action::Next));
        assert_eq!(button_action(Button::LeftShoulder), Some(Action::Previous));
        assert_eq!(button_action(Button::Guide), None);
    }

    #[test]
    fn the_stick_moves_once_then_repeats_while_held() {
        let t0 = Instant::now();
        let mut s = Stick::new(t0);
        assert_eq!(s.axis(Axis::LeftY, 5000, t0), None, "inside the dead zone");
        assert_eq!(s.axis(Axis::LeftY, 30000, t0), Some(Dir::Down));
        assert_eq!(
            s.axis(Axis::LeftY, 31000, t0),
            None,
            "still down: not a new move"
        );
        assert_eq!(s.repeat(t0 + Duration::from_millis(100)), None);
        assert_eq!(s.repeat(t0 + Duration::from_millis(400)), Some(Dir::Down));
        assert_eq!(s.repeat(t0 + Duration::from_millis(450)), None);
        assert_eq!(s.repeat(t0 + Duration::from_millis(520)), Some(Dir::Down));
        assert_eq!(s.axis(Axis::LeftY, 0, t0), None);
        assert_eq!(s.repeat(t0 + Duration::from_secs(5)), None, "released");
        assert_eq!(s.axis(Axis::LeftX, -30000, t0), Some(Dir::Left));
    }
}
