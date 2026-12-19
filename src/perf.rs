//! Timing marks for `scripts/manual/perf.sh` (`PERF-1`). Off unless `JELLYBEAN_PERF` names a
//! file; then each line is `<epoch ms> <event> <detail>`.

use gtk::{glib, prelude::*};
use std::cell::RefCell;
use std::io::Write;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct State {
    out: std::fs::File,
    key: Option<Instant>,
    last_tick: Instant,
    max_stall: Duration,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

const TICK: Duration = Duration::from_millis(5);

/// Opens the log. Call once on the main thread, before GTK runs.
pub fn init() {
    let Some(path) = std::env::var_os("JELLYBEAN_PERF") else {
        return;
    };
    let Ok(out) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    else {
        return;
    };
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            out,
            key: None,
            last_tick: Instant::now(),
            max_stall: Duration::ZERO,
        });
    });
    mark("main", "");
}

pub fn enabled() -> bool {
    STATE.with(|s| s.borrow().is_some())
}

/// A named moment, for example `home_content`. Main thread only.
pub fn mark(event: &str, detail: &str) {
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            let epoch = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis());
            let _ = writeln!(st.out, "{epoch} {event} {detail}");
        }
    });
}

fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok())
        .map_or(0, |pages| pages * 4)
}

/// Hooks the window: the first frame, the time from a key press to the next frame, and a
/// sample every half second with the longest time the main loop did not run, and memory.
pub fn attach(window: &gtk::ApplicationWindow) {
    if !enabled() {
        return;
    }
    fn hook(w: &gtk::ApplicationWindow) {
        let Some(clock) = w.frame_clock() else { return };
        let first = std::cell::Cell::new(true);
        clock.connect_after_paint(move |_| {
            if first.replace(false) {
                mark("first_frame", "");
            }
            let took = STATE.with(|s| {
                s.borrow_mut()
                    .as_mut()
                    .and_then(|st| st.key.take())
                    .map(|k| k.elapsed())
            });
            if let Some(d) = took {
                mark("key_to_frame", &format!("{:.1}", d.as_secs_f64() * 1000.0));
            }
        });
    }
    if window.is_realized() {
        hook(window);
    } else {
        window.connect_realize(hook);
    }
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(|_, _, _, _| {
        STATE.with(|s| {
            if let Some(st) = s.borrow_mut().as_mut() {
                st.key.get_or_insert_with(Instant::now);
            }
        });
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            st.last_tick = Instant::now();
        }
    });
    glib::timeout_add_local(TICK, || {
        STATE.with(|s| {
            if let Some(st) = s.borrow_mut().as_mut() {
                let late = st.last_tick.elapsed().saturating_sub(TICK);
                st.last_tick = Instant::now();
                st.max_stall = st.max_stall.max(late);
            }
        });
        glib::ControlFlow::Continue
    });
    glib::timeout_add_local(Duration::from_millis(500), || {
        let stall = STATE.with(|s| {
            s.borrow_mut()
                .as_mut()
                .map_or(Duration::ZERO, |st| std::mem::take(&mut st.max_stall))
        });
        mark(
            "sample",
            &format!(
                "rss_kb={} stall_ms={:.1}",
                rss_kb(),
                stall.as_secs_f64() * 1000.0
            ),
        );
        glib::ControlFlow::Continue
    });
}
