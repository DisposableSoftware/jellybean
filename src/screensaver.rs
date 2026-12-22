//! The `org.freedesktop.ScreenSaver` hold (`PLAY-13`). Game Mode has no Wayland idle
//! inhibitor, so this is the call a Game Mode inhibit helper answers.

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

const NAME: &str = "org.freedesktop.ScreenSaver";
const PATH: &str = "/org/freedesktop/ScreenSaver";

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum State {
    Off,
    /// `Inhibit` is in flight; `release` says the wish changed meanwhile.
    Asking {
        release: bool,
    },
    Held(u32),
    /// The service is missing or refused: no retry until the wish goes away.
    Failed,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Nothing,
    Inhibit,
    UnInhibit(u32),
}

/// What to call on the bus, as the wish and the answers change.
#[derive(Debug)]
pub struct Hold(State);

impl Hold {
    pub fn new() -> Self {
        Hold(State::Off)
    }

    pub fn want(&mut self, want: bool) -> Step {
        match (self.0, want) {
            (State::Off, true) => {
                self.0 = State::Asking { release: false };
                Step::Inhibit
            }
            (State::Held(c), false) => {
                self.0 = State::Off;
                Step::UnInhibit(c)
            }
            (State::Asking { .. }, w) => {
                self.0 = State::Asking { release: !w };
                Step::Nothing
            }
            (State::Failed, false) => {
                self.0 = State::Off;
                Step::Nothing
            }
            _ => Step::Nothing,
        }
    }

    pub fn answered(&mut self, cookie: Option<u32>) -> Step {
        let State::Asking { release } = self.0 else {
            return Step::Nothing;
        };
        match (cookie, release) {
            (Some(c), true) => {
                self.0 = State::Off;
                Step::UnInhibit(c)
            }
            (Some(c), false) => {
                self.0 = State::Held(c);
                Step::Nothing
            }
            (None, true) => {
                self.0 = State::Off;
                Step::Nothing
            }
            (None, false) => {
                self.0 = State::Failed;
                Step::Nothing
            }
        }
    }
}

#[derive(Clone)]
pub struct ScreenSaver(Rc<RefCell<Hold>>);

impl ScreenSaver {
    pub fn new() -> Self {
        ScreenSaver(Rc::new(RefCell::new(Hold::new())))
    }

    pub fn set(&self, want: bool) {
        let step = self.0.borrow_mut().want(want);
        self.run(step);
    }

    fn run(&self, step: Step) {
        match step {
            Step::Nothing => {}
            Step::Inhibit => {
                let this = self.clone();
                call(
                    "Inhibit",
                    ("Jellybean", "Playing a video").to_variant(),
                    move |reply| {
                        let cookie = reply.and_then(|v| v.child_value(0).get::<u32>());
                        let step = this.0.borrow_mut().answered(cookie);
                        this.run(step);
                    },
                );
            }
            Step::UnInhibit(c) => call("UnInhibit", (c,).to_variant(), |_| {}),
        }
    }
}

/// An error, or no service on the bus, is quiet: `PLAY-9` still holds the idle inhibit.
fn call(
    method: &'static str,
    args: glib::Variant,
    done: impl FnOnce(Option<glib::Variant>) + 'static,
) {
    gio::bus_get(gio::BusType::Session, gio::Cancellable::NONE, move |conn| {
        let Ok(conn) = conn else {
            return done(None);
        };
        conn.call(
            Some(NAME),
            PATH,
            NAME,
            method,
            Some(&args),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            2000,
            gio::Cancellable::NONE,
            move |reply| done(reply.ok()),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hold_asks_once_and_lets_go_once() {
        let mut h = Hold::new();
        assert_eq!(h.want(true), Step::Inhibit);
        assert_eq!(h.want(true), Step::Nothing, "already asking");
        assert_eq!(h.answered(Some(7)), Step::Nothing);
        assert_eq!(h.want(true), Step::Nothing, "already held");
        assert_eq!(h.want(false), Step::UnInhibit(7));
        assert_eq!(h.want(false), Step::Nothing);
        assert_eq!(h.want(true), Step::Inhibit, "and again for the next title");
    }

    #[test]
    fn a_release_before_the_cookie_comes_is_made_when_it_comes() {
        let mut h = Hold::new();
        assert_eq!(h.want(true), Step::Inhibit);
        assert_eq!(h.want(false), Step::Nothing);
        assert_eq!(h.answered(Some(3)), Step::UnInhibit(3));
        assert_eq!(h.want(true), Step::Inhibit);
        assert_eq!(h.want(false), Step::Nothing);
        assert_eq!(h.want(true), Step::Nothing, "the wish came back");
        assert_eq!(h.answered(Some(4)), Step::Nothing);
        assert_eq!(h.want(false), Step::UnInhibit(4));
    }

    #[test]
    fn a_missing_service_is_asked_once_until_the_wish_goes_away() {
        let mut h = Hold::new();
        assert_eq!(h.want(true), Step::Inhibit);
        assert_eq!(h.answered(None), Step::Nothing);
        assert_eq!(h.want(true), Step::Nothing, "no retry on every key");
        assert_eq!(h.want(false), Step::Nothing);
        assert_eq!(h.want(true), Step::Inhibit, "paused and resumed: try again");
        assert_eq!(h.want(false), Step::Nothing);
        assert_eq!(h.answered(None), Step::Nothing);
        assert_eq!(h.want(true), Step::Inhibit);
    }
}
