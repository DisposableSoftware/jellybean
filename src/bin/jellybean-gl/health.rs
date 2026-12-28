//! Notices a display that went away (`GL-111`). A dead Wayland connection can leave the loop
//! spinning inside the driver's swap, where no event ever reaches it, so a watchdog thread
//! watches the connection's socket and a beat the loop keeps.

use std::ffi::{c_char, c_int, c_long, c_short, c_void};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const MAX_SWAP_FAILS: u32 = 30;
pub const MAX_SWAP_ERROR_SPAN: Duration = Duration::from_secs(2);
pub const STALL: Duration = Duration::from_secs(1);
const POLLERR: c_short = 0x8;
const POLLHUP: c_short = 0x10;
const POLLNVAL: c_short = 0x20;

/// Counts swaps that failed in a row; gives up after `MAX_SWAP_FAILS` of them or
/// `MAX_SWAP_ERROR_SPAN` of failing.
#[derive(Default)]
pub struct SwapErrors {
    fails: u32,
    since: Option<Instant>,
}

impl SwapErrors {
    /// Records a swap; true when the app should stop.
    pub fn record(&mut self, ok: bool, now: Instant) -> bool {
        if ok {
            self.fails = 0;
            self.since = None;
            return false;
        }
        self.fails += 1;
        let since = *self.since.get_or_insert(now);
        self.fails >= MAX_SWAP_FAILS || now.duration_since(since) >= MAX_SWAP_ERROR_SPAN
    }
}

pub fn hung_up(revents: c_short) -> bool {
    revents & (POLLERR | POLLHUP | POLLNVAL) != 0
}

/// The loop is stuck when its last beat is `STALL` old and the connection is gone.
pub fn should_force_exit(beat_age: Duration, connection_gone: bool) -> bool {
    connection_gone && beat_age >= STALL
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: c_short,
    revents: c_short,
}

unsafe extern "C" {
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn poll(fds: *mut PollFd, n: c_long, timeout: c_int) -> c_int;
}

/// The fd of the Wayland connection, from libwayland-client as the driver and SDL loaded it.
fn display_fd(wl_display: *mut c_void) -> Option<c_int> {
    if wl_display.is_null() {
        return None;
    }
    let f = unsafe { dlsym(std::ptr::null_mut(), c"wl_display_get_fd".as_ptr()) };
    if f.is_null() {
        return None;
    }
    let f: unsafe extern "C" fn(*mut c_void) -> c_int = unsafe { std::mem::transmute(f) };
    let fd = unsafe { f(wl_display) };
    (fd >= 0).then_some(fd)
}

fn connection_gone(fd: c_int) -> bool {
    let mut p = PollFd {
        fd,
        events: 0,
        revents: 0,
    };
    unsafe { poll(&mut p, 1, 0) > 0 && hung_up(p.revents) }
}

pub struct Watchdog {
    beat: Arc<AtomicU64>,
    lost: Arc<AtomicBool>,
    summary: Arc<Mutex<Option<String>>>,
    start: Instant,
}

impl Watchdog {
    /// Starts watching `wl_display`'s connection; `on_force` runs on the watchdog thread
    /// with the last summary line, then the process exits with status 1.
    pub fn start(wl_display: *mut c_void, on_force: fn(Option<String>)) -> Self {
        let w = Self {
            beat: Arc::new(AtomicU64::new(0)),
            lost: Arc::new(AtomicBool::new(false)),
            summary: Arc::new(Mutex::new(None)),
            start: Instant::now(),
        };
        if let Some(fd) = display_fd(wl_display) {
            let (beat, lost, summary, start) =
                (w.beat.clone(), w.lost.clone(), w.summary.clone(), w.start);
            let _ = std::thread::Builder::new()
                .name("display-watch".into())
                .spawn(move || {
                    loop {
                        std::thread::sleep(Duration::from_millis(250));
                        if !connection_gone(fd) {
                            continue;
                        }
                        lost.store(true, Ordering::Relaxed);
                        let age = start
                            .elapsed()
                            .saturating_sub(Duration::from_millis(beat.load(Ordering::Relaxed)));
                        if should_force_exit(age, true) {
                            eprintln!("jellybean-gl: the display went away; exiting");
                            let line = summary.lock().ok().and_then(|s| s.clone());
                            on_force(line);
                            std::process::exit(1);
                        }
                    }
                });
        }
        w
    }

    pub fn beat(&self) {
        self.beat
            .store(self.start.elapsed().as_millis() as u64, Ordering::Relaxed);
    }

    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    pub fn set_summary(&self, line: String) {
        if let Ok(mut s) = self.summary.lock() {
            *s = Some(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swap_failures_in_a_row_stop_the_app_and_a_success_resets_them() {
        let t = Instant::now();
        let mut e = SwapErrors::default();
        for i in 0..MAX_SWAP_FAILS - 1 {
            assert!(!e.record(false, t + Duration::from_micros(i as u64)));
        }
        assert!(!e.record(true, t));
        for _ in 0..MAX_SWAP_FAILS - 1 {
            assert!(!e.record(false, t));
        }
        assert!(e.record(false, t));
    }

    #[test]
    fn a_few_slow_failures_stop_the_app_after_two_seconds() {
        let t = Instant::now();
        let mut e = SwapErrors::default();
        assert!(!e.record(false, t));
        assert!(!e.record(false, t + Duration::from_millis(1900)));
        assert!(e.record(false, t + Duration::from_millis(2000)));
    }

    #[test]
    fn only_a_gone_connection_and_a_stalled_loop_force_an_exit() {
        assert!(hung_up(POLLHUP));
        assert!(hung_up(POLLERR | 1));
        assert!(!hung_up(1));
        assert!(!should_force_exit(Duration::from_secs(5), false));
        assert!(!should_force_exit(Duration::from_millis(200), true));
        assert!(should_force_exit(STALL, true));
    }
}
