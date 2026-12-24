//! Animation (`GL-90` to `GL-95`): values that follow a target over time. Everything reads one
//! frame clock, so a move takes the same time at 60 and 120 Hz and under dropped frames, and
//! the app draws only while `active()`. The state is per thread (the GL thread), so screens
//! call `follow`, `appear` and `ring` from their draw code without carrying a handle.

use crate::gfx::Rect;
use jellybean::perf;
use std::cell::RefCell;
use std::time::Instant;

/// Spring stiffness: a critically damped spring settles within 1 % in about 200 ms.
const OMEGA: f32 = 34.0;
/// Under this distance (design px) and speed the spring is at rest.
const REST_X: f32 = 0.25;
const REST_V: f32 = 12.0;
/// A target farther than this (design px) is jumped to, not scrolled to.
const SNAP_OVER: f32 = 1800.0;
pub const FADE: f32 = 0.15;
pub const RING: f32 = 0.12;

/// A critically damped spring on a number. Stepping is the exact solution, so it does not
/// matter how long a step is; a new target keeps the position and the speed, and a speed that
/// would carry the value past the target is cut so it never overshoots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
    pub target: f32,
}

impl Spring {
    pub fn at(x: f32) -> Self {
        Self {
            x,
            v: 0.0,
            target: x,
        }
    }

    pub fn resting(&self) -> bool {
        self.x == self.target && self.v == 0.0
    }

    /// Moves `dt` seconds on. True while it still moves.
    pub fn step(&mut self, dt: f32, omega: f32) -> bool {
        if self.resting() {
            return false;
        }
        let a = self.x - self.target;
        let mut b = self.v + omega * a;
        if a * b < 0.0 {
            b = 0.0;
        }
        let dt = dt.max(0.0);
        let e = (-omega * dt).exp();
        let (na, nv) = ((a + b * dt) * e, (b - omega * (a + b * dt)) * e);
        if na.abs() < REST_X && nv.abs() < REST_V {
            self.x = self.target;
            self.v = 0.0;
            return false;
        }
        self.x = self.target + na;
        self.v = nv;
        true
    }
}

#[allow(dead_code)]
/// `from` to `to` over `dur` seconds, easing out. A zero duration is at `to` at once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tween {
    pub from: f32,
    pub to: f32,
    pub start: f32,
    pub dur: f32,
}

pub fn ease_out(p: f32) -> f32 {
    let q = 1.0 - p.clamp(0.0, 1.0);
    1.0 - q * q * q
}

#[allow(dead_code)]
impl Tween {
    pub fn new(from: f32, to: f32, start: f32, dur: f32) -> Self {
        Self {
            from,
            to,
            start,
            dur,
        }
    }

    pub fn progress(&self, now: f32) -> f32 {
        if self.dur <= 0.0 {
            1.0
        } else {
            ((now - self.start) / self.dur).clamp(0.0, 1.0)
        }
    }

    pub fn value(&self, now: f32) -> f32 {
        let p = self.progress(now);
        if p >= 1.0 {
            return self.to;
        }
        self.from + (self.to - self.from) * ease_out(p)
    }

    pub fn done(&self, now: f32) -> bool {
        self.progress(now) >= 1.0
    }

    /// A new target from where it is now, over `dur`.
    pub fn retarget(&mut self, to: f32, now: f32, dur: f32) {
        *self = Self::new(self.value(now), to, now, dur);
    }
}

/// 0 to 1 over `FADE` seconds from `born` (a `time()`), for a picture that just arrived.
pub fn fade_since(born: f32) -> f32 {
    S.with_borrow_mut(|st| {
        if !st.enabled() {
            return 1.0;
        }
        let p = ((st.now - born) / FADE).clamp(0.0, 1.0);
        if p < 1.0 {
            st.moving = true;
        }
        ease_out(p)
    })
}

struct SpringSlot {
    key: u32,
    s: Spring,
    t: f32,
    seen: u64,
}

struct FadeSlot {
    key: u32,
    start: f32,
    seen: u64,
}

struct RingState {
    key: u64,
    rect: Rect,
    delta: [f32; 4],
    start: f32,
    seen: u64,
}

struct State {
    on: bool,
    forced_off: bool,
    slow: f32,
    log: bool,
    epoch: Instant,
    now: f32,
    frame: u64,
    springs: Vec<SpringSlot>,
    fades: Vec<FadeSlot>,
    ring: Option<RingState>,
    moving: bool,
    moving_prev: bool,
}

thread_local! {
    static S: RefCell<State> = RefCell::new(State::new());
}

impl State {
    fn new() -> Self {
        let env = |k: &str| std::env::var(k).ok();
        Self {
            on: true,
            forced_off: env("JELLYBEAN_GL_ANIM").is_some_and(|v| v == "0"),
            slow: env("JELLYBEAN_GL_ANIM_SLOW")
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| *v >= 1.0)
                .unwrap_or(1.0),
            log: env("JELLYBEAN_GL_ANIM_LOG").is_some(),
            epoch: Instant::now(),
            now: 0.0,
            frame: 0,
            springs: Vec::new(),
            fades: Vec::new(),
            ring: None,
            moving: false,
            moving_prev: false,
        }
    }

    fn enabled(&self) -> bool {
        self.on && !self.forced_off
    }

    fn time(&self) -> f32 {
        self.epoch.elapsed().as_secs_f32() / self.slow
    }
}

/// A key for `follow` and `appear` from a name.
pub fn hash(s: &str) -> u32 {
    s.bytes().fold(2_166_136_261u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(16_777_619)
    })
}

/// `[appearance] animations` (`CONF-14`), also when it changes in settings.
pub fn set_enabled(on: bool) {
    S.with_borrow_mut(|s| s.on = on);
}

/// `JELLYBEAN_GL_ANIM_LOG`: the checks read positions and boxes from the perf log.
pub fn logging() -> bool {
    S.with_borrow(|s| s.log)
}

pub fn enabled() -> bool {
    S.with_borrow(State::enabled)
}

/// The clock in animation seconds (real seconds over `JELLYBEAN_GL_ANIM_SLOW`).
pub fn time() -> f32 {
    S.with_borrow(State::time)
}

/// Real seconds as animation seconds, for state that keeps an `Instant`.
pub fn scaled(real: f32) -> f32 {
    S.with_borrow(|s| real / s.slow)
}

/// Starts a frame: reads the clock once for everything drawn in it.
pub fn begin_frame() {
    S.with_borrow_mut(|s| {
        s.now = s.time();
        s.frame += 1;
        s.moving_prev = s.moving;
        s.moving = false;
    });
}

/// Ends a frame. True while something still moves, so the next frame must be drawn.
pub fn end_frame() -> bool {
    S.with_borrow_mut(|s| {
        if s.moving_prev && !s.moving && perf::enabled() {
            perf::mark("anim_idle", "");
        }
        s.moving
    })
}

/// Whether the last frame left something moving.
pub fn active() -> bool {
    S.with_borrow(|s| s.moving)
}

/// `target`, as a value that catches up to it by a spring: the scroll of a screen (`GL-91`).
/// `key` names the scroller. One that was not drawn in the frame before, or that is far from
/// the target, starts at the target.
pub fn follow(key: u32, target: f32) -> f32 {
    S.with_borrow_mut(|st| {
        if !st.enabled() {
            return target;
        }
        let (now, frame) = (st.now, st.frame);
        let i = match st.springs.iter().position(|p| p.key == key) {
            Some(i) => i,
            None => {
                st.springs.push(SpringSlot {
                    key,
                    s: Spring::at(target),
                    t: now,
                    seen: frame,
                });
                st.springs.len() - 1
            }
        };
        let log = st.log;
        let slot = &mut st.springs[i];
        let fresh = slot.seen + 1 < frame || (slot.s.x - target).abs() > SNAP_OVER;
        slot.seen = frame;
        if fresh {
            slot.s = Spring::at(target);
            slot.t = now;
            return target;
        }
        let mut dt = now - slot.t;
        slot.t = now;
        let mut started = false;
        if slot.s.target != target {
            started = slot.s.resting();
            slot.s.target = target;
            if started {
                dt = dt.min(1.0 / 120.0);
            }
        }
        let from = slot.s.x;
        let moving = slot.s.step(dt, OMEGA);
        let x = slot.s.x;
        if perf::enabled() {
            if started {
                perf::mark("scroll_anim", &format!("start {key} {from:.1} {target:.1}"));
            }
            if log && (moving || started) {
                perf::mark("scroll_pos", &format!("{key} {x:.2}"));
            }
            if !moving && !started {
                perf::mark("scroll_anim", &format!("end {key} {x:.1}"));
            }
        }
        st.moving |= moving;
        x
    })
}

/// 0 to 1 while an element that was not there in the frame before fades in over `FADE`
/// seconds, then 1 (`GL-93`, `GL-94`). Always 1 with animations off.
pub fn appear(key: u32) -> f32 {
    S.with_borrow_mut(|st| {
        if !st.enabled() {
            return 1.0;
        }
        let (now, frame) = (st.now, st.frame);
        let i = match st.fades.iter().position(|f| f.key == key) {
            Some(i) => i,
            None => {
                st.fades.push(FadeSlot {
                    key,
                    start: now,
                    seen: 0,
                });
                st.fades.len() - 1
            }
        };
        let f = &mut st.fades[i];
        if f.seen + 1 < frame {
            f.start = now;
        }
        f.seen = frame;
        let p = ((now - f.start) / FADE).clamp(0.0, 1.0);
        if p < 1.0 {
            st.moving = true;
        }
        ease_out(p)
    })
}

/// The rectangle of the focus outline for the card at `target` (design px): where the outline
/// was in the frame before, sliding to the card in `RING` seconds when the focus `key`
/// changed, and on the card, as it scrolls, otherwise (`GL-92`).
pub fn ring(key: u64, target: Rect) -> Rect {
    S.with_borrow_mut(|st| {
        if !st.enabled() {
            return target;
        }
        let (now, frame) = (st.now, st.frame);
        let r = st.ring.get_or_insert(RingState {
            key,
            rect: target,
            delta: [0.0; 4],
            start: now,
            seen: 0,
        });
        if r.seen == frame {
            return target;
        }
        if r.seen + 1 != frame {
            r.delta = [0.0; 4];
        } else if r.key != key {
            r.delta = [
                r.rect.x - target.x,
                r.rect.y - target.y,
                r.rect.w - target.w,
                r.rect.h - target.h,
            ];
            r.start = now;
        }
        r.key = key;
        r.seen = frame;
        let p = ((now - r.start) / RING).clamp(0.0, 1.0);
        let k = 1.0 - ease_out(p);
        let out = if p >= 1.0 {
            target
        } else {
            Rect::new(
                target.x + r.delta[0] * k,
                target.y + r.delta[1] * k,
                target.w + r.delta[2] * k,
                target.h + r.delta[3] * k,
            )
        };
        r.rect = out;
        if p < 1.0 {
            st.moving = true;
        }
        out
    })
}

#[cfg(test)]
pub fn reset_for_test() {
    S.with_borrow_mut(|s| *s = State::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &mut Spring, secs: f32, dt: f32) {
        let mut t = 0.0;
        while t < secs {
            s.step(dt, OMEGA);
            t += dt;
        }
    }

    #[test]
    fn a_spring_takes_the_same_time_at_any_frame_rate() {
        let at = |dt: f32| {
            let mut s = Spring::at(0.0);
            s.target = 300.0;
            run(&mut s, 0.1, dt);
            s.x
        };
        let (a, b, c) = (at(1.0 / 60.0), at(1.0 / 120.0), at(0.1));
        assert!((a - b).abs() < 0.5 && (a - c).abs() < 0.5, "{a} {b} {c}");
        let mut dropped = Spring::at(0.0);
        dropped.target = 300.0;
        dropped.step(0.05, OMEGA);
        dropped.step(0.05, OMEGA);
        assert!(
            (dropped.x - a).abs() < 0.5,
            "two long frames: {}",
            dropped.x
        );
    }

    #[test]
    fn a_spring_eases_out_and_finishes_exactly_on_the_target() {
        let mut s = Spring::at(10.0);
        s.target = 410.0;
        let mut last = s.x;
        let mut t = 0.0;
        let mut speeds = Vec::new();
        while s.step(1.0 / 120.0, OMEGA) {
            assert!(s.x >= last, "never goes back");
            assert!(s.x <= 410.0, "never overshoots");
            speeds.push(s.x - last);
            last = s.x;
            t += 1.0 / 120.0;
            assert!(t < 0.6, "settles");
        }
        assert_eq!(s.x, 410.0);
        assert_eq!(s.v, 0.0);
        assert!(t > 0.15 && t < 0.4, "settled in {t}");
        let peak = speeds.iter().cloned().fold(0.0, f32::max);
        assert!(
            speeds.last().unwrap() < &(peak / 4.0),
            "slows down at the end"
        );
    }

    #[test]
    fn a_new_target_keeps_the_position_and_the_speed() {
        let mut s = Spring::at(0.0);
        s.target = 300.0;
        run(&mut s, 0.06, 1.0 / 240.0);
        let (x, v) = (s.x, s.v);
        assert!(v > 0.0 && x > 0.0 && x < 300.0);
        s.target = 600.0;
        s.step(0.0, OMEGA);
        assert!(
            (s.x - x).abs() < 1e-3 && (s.v - v).abs() < 0.1,
            "no jump at the change"
        );
        s.step(1.0 / 240.0, OMEGA);
        assert!(
            (s.x - x).abs() < v / 240.0 * 2.0,
            "a small step, not a jump"
        );
        assert!((s.v - v).abs() < v * 0.8, "the speed carries on");
        run(&mut s, 1.0, 1.0 / 60.0);
        assert_eq!(s.x, 600.0);
    }

    #[test]
    fn held_keys_chase_a_moving_target_without_overshoot_or_standing_still() {
        let mut s = Spring::at(0.0);
        let mut moved = 0.0;
        for step in 0..20 {
            s.target = (step + 1) as f32 * 120.0;
            for _ in 0..4 {
                let before = s.x;
                s.step(1.0 / 240.0, OMEGA);
                assert!(s.x >= before && s.x <= s.target);
                moved += s.x - before;
            }
        }
        assert!(moved > 1500.0, "keeps up: {moved}");
        assert!(s.v > 0.0, "still moving when the key is held");
    }

    #[test]
    fn a_target_behind_the_speed_is_not_overshot() {
        let mut s = Spring::at(0.0);
        s.target = 1000.0;
        run(&mut s, 0.08, 1.0 / 240.0);
        s.target = s.x + 5.0;
        for _ in 0..600 {
            s.step(1.0 / 240.0, OMEGA);
            assert!(s.x <= s.target + 0.001, "{} past {}", s.x, s.target);
        }
        assert_eq!(s.x, s.target);
    }

    #[test]
    fn tweens_are_time_based_and_end_on_the_target() {
        let t = Tween::new(0.0, 1.0, 5.0, 0.2);
        assert_eq!(t.value(4.0), 0.0);
        assert_eq!(t.value(5.0), 0.0);
        let mid = t.value(5.1);
        assert!(
            mid > 0.5 && mid < 1.0,
            "ease out is past half way at half time"
        );
        assert_eq!(t.value(5.25), 1.0);
        assert_eq!(t.value(99.0), 1.0);
        assert!(t.done(5.25) && !t.done(5.1));
    }

    #[test]
    fn a_zero_duration_is_at_the_target_at_once() {
        let t = Tween::new(3.0, 9.0, 1.0, 0.0);
        assert_eq!(t.value(1.0), 9.0);
        assert!(t.done(0.0));
    }

    #[test]
    fn a_tween_retargets_from_where_it_is() {
        let mut t = Tween::new(0.0, 100.0, 0.0, 0.2);
        let mid = t.value(0.05);
        t.retarget(0.0, 0.05, 0.2);
        assert!((t.value(0.05) - mid).abs() < 1e-4, "no jump");
        assert_eq!(t.value(0.25), 0.0);
    }

    #[test]
    fn follow_snaps_on_first_sight_and_with_animations_off() {
        reset_for_test();
        begin_frame();
        assert_eq!(follow(1, 50.0), 50.0, "first sight");
        end_frame();
        begin_frame();
        assert_eq!(follow(1, 50.0), 50.0);
        assert!(!end_frame());
        set_enabled(false);
        begin_frame();
        assert_eq!(follow(1, 90.0), 90.0);
        assert_eq!(appear(2), 1.0);
        assert!(!end_frame());
        set_enabled(true);
    }

    #[test]
    fn the_ring_slides_from_the_old_card_and_then_sits_on_the_new_one() {
        reset_for_test();
        let a = Rect::new(0.0, 0.0, 100.0, 100.0);
        let b = Rect::new(200.0, 0.0, 100.0, 100.0);
        begin_frame();
        assert_eq!(ring(1, a), a);
        begin_frame();
        let first = ring(2, b);
        assert_eq!(first, a, "starts where the old ring was");
        assert!(active());
        for _ in 0..4 {
            std::thread::sleep(std::time::Duration::from_millis(40));
            begin_frame();
            let r = ring(2, b);
            assert!(r.x >= a.x && r.x <= b.x);
        }
        begin_frame();
        assert_eq!(ring(2, b), b, "after 120 ms it is on the card");
        assert!(!end_frame());
    }
}
