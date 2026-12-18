//! The player screen (`PLAY-1` to `PLAY-4`): libmpv draws into a `GtkGLArea`, the
//! Jellyfin server says how to play, and the playback keys act on it.

use crate::accounts::Server;
use crate::jellyfin::{Error, Item, PlayInfo, Report, ReportKind};
use crate::mpv::{EndReason, Event, Mpv, Value, WatchGuard};
use crate::screens::{self, Nav};
use gtk::glib::translate::ToGlibPtr;
use gtk::{gdk, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How far `seek-back` and `seek-forward` jump (`PLAY-4`).
pub const SEEK_SECONDS: f64 = 10.0;
/// The overlay stays this long after the last key (`PLAY-4`).
pub const OVERLAY_MS: u64 = 4000;
/// Progress goes to the server this often (`PLAY-7`).
pub const PROGRESS_SECONDS: u64 = 10;
/// A saved position this close to the start counts as none (`PLAY-5`).
pub const RESUME_MIN_SECONDS: f64 = 10.0;
const TICKS: f64 = 10_000_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    PlayPause,
    SeekBack,
    SeekForward,
    Next,
    Previous,
    Accept,
    Options,
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<Player>>> = const { RefCell::new(None) };
}

/// Sends a key's action to the player on screen. False when no player is open, so the
/// key does its other job (`KEY-8`).
pub fn dispatch(action: Action) -> bool {
    let player = CURRENT.with(|c| c.borrow().clone());
    match player {
        Some(p) => {
            p.act(action);
            true
        }
        None => false,
    }
}

/// The options libmpv starts with (`PLAY-3`): hardware decoding on, and nothing of mpv's
/// own user interface, config, scripts or key handling.
pub fn mpv_options() -> Vec<(&'static str, &'static str)> {
    vec![
        ("config", "no"),
        ("load-scripts", "no"),
        ("osc", "no"),
        ("input-default-bindings", "no"),
        ("input-vo-keyboard", "no"),
        ("input-terminal", "no"),
        ("terminal", "no"),
        ("osd-level", "0"),
        ("ytdl", "no"),
        ("idle", "yes"),
        ("vo", "libmpv"),
        ("hwdec", "auto-safe"),
        ("sub-auto", "no"),
        ("audio-file-auto", "no"),
        ("audio-display", "no"),
    ]
}

/// Where `Resume` starts: the saved position of a title that is not watched, and nothing
/// for a position within 10 seconds of the start (`PLAY-5`).
pub fn start_position(item: &Item) -> f64 {
    let s = item.position_ticks as f64 / TICKS;
    if item.played || s < RESUME_MIN_SECONDS {
        0.0
    } else {
        s
    }
}

/// Whether a progress report is due: every 10 seconds (`PLAY-7`).
pub fn progress_due(since_last: Duration) -> bool {
    since_last >= Duration::from_secs(PROGRESS_SECONDS)
}

/// Runs `f`, and once more when it fails (`PLAY-7`: the `Stopped` report is tried again).
pub async fn retry_once<T, E, Fut: std::future::Future<Output = Result<T, E>>>(
    mut f: impl FnMut() -> Fut,
) -> Result<T, E> {
    match f().await {
        Ok(v) => Ok(v),
        Err(_) => f().await,
    }
}

/// `1:02:03`, or `2:05` under an hour.
pub fn format_time(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Where a seek of `delta` from `pos` lands, kept inside the file (`PLAY-4`).
pub fn seek_target(pos: f64, delta: f64, duration: f64) -> f64 {
    let end = if duration > 0.0 { duration } else { f64::MAX };
    (pos + delta).clamp(0.0, end)
}

/// Whether the overlay shows (`PLAY-4`): while paused, and for 4 s after a key.
pub fn overlay_visible(paused: bool, since_key: Option<Duration>) -> bool {
    paused || since_key.is_some_and(|d| d < Duration::from_millis(OVERLAY_MS))
}

/// Makes every request libmpv sends carry the session header (`PLAY-2`).
/// A string list set from nodes keeps the header whole: as text, mpv would split it at
/// every comma, and the header has commas.
pub fn set_auth_header(mpv: &Mpv, header: &str) -> Result<(), String> {
    mpv.set_string_list("http-header-fields", &[&format!("Authorization: {header}")])
}

pub struct Player {
    mpv: RefCell<Mpv>,
    area: gtk::GLArea,
    overlay: gtk::Box,
    bar: gtk::ProgressBar,
    times: gtk::Label,
    state: gtk::Label,
    note: gtk::Label,
    position: Cell<f64>,
    duration: Cell<f64>,
    paused: Cell<bool>,
    last_key: Cell<Option<Instant>>,
    guard: RefCell<Option<WatchGuard>>,
    info: RefCell<Option<PlayInfo>>,
    started: Cell<bool>,
    ended: Cell<bool>,
    failed: Cell<bool>,
    last_report: Cell<Instant>,
    audio: Cell<Option<i64>>,
    subtitle: Cell<Option<i64>>,
    on_close: RefCell<Option<Box<dyn FnOnce()>>>,
    nav: Rc<Nav>,
    server: Server,
}

unsafe extern "C" {
    fn gdk_wayland_display_get_wl_display(d: *mut gdk::ffi::GdkDisplay) -> *mut c_void;
}

fn wl_display(display: &gdk::Display) -> *mut c_void {
    if display.type_().name() == "GdkWaylandDisplay" {
        // SAFETY: the display is a live GdkWaylandDisplay, checked by its type name.
        unsafe { gdk_wayland_display_get_wl_display(display.to_glib_none().0) }
    } else {
        std::ptr::null_mut()
    }
}

/// Opens the player on `item` from `start_seconds` (`PLAY-1`). `on_close` runs once the
/// server has been told playback stopped, so the screen below can show the new state.
pub fn play(
    nav: &Rc<Nav>,
    server: &Server,
    item: &Item,
    start_seconds: f64,
    on_close: impl FnOnce() + 'static,
) {
    let area = gtk::GLArea::builder()
        .hexpand(true)
        .vexpand(true)
        .has_depth_buffer(false)
        .build();
    let title = gtk::Label::builder()
        .label(&item.name)
        .halign(gtk::Align::Start)
        .css_classes(["player-title"])
        .build();
    let bar = gtk::ProgressBar::new();
    let times = gtk::Label::builder()
        .label("0:00 / 0:00")
        .halign(gtk::Align::Start)
        .hexpand(true)
        .build();
    let state = gtk::Label::builder().halign(gtk::Align::End).build();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.append(&times);
    row.append(&state);
    let note = gtk::Label::builder()
        .halign(gtk::Align::Start)
        .css_classes(["dim-label"])
        .build();
    let overlay = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .valign(gtk::Align::End)
        .css_classes(["player-overlay"])
        .build();
    for w in [
        title.upcast_ref::<gtk::Widget>(),
        bar.upcast_ref(),
        row.upcast_ref(),
        note.upcast_ref(),
    ] {
        overlay.append(w);
    }
    let layers = gtk::Overlay::builder()
        .child(&area)
        .css_classes(["player"])
        .build();
    layers.add_overlay(&overlay);

    let mpv = match Mpv::new(&mpv_options()) {
        Ok(m) => m,
        Err(e) => {
            note.set_label(&e);
            nav.push(&layers, Vec::new(), Vec::new(), None);
            return;
        }
    };
    let player = Rc::new(Player {
        mpv: RefCell::new(mpv),
        area: area.clone(),
        overlay,
        bar,
        times,
        state,
        note,
        position: Cell::new(0.0),
        duration: Cell::new(0.0),
        paused: Cell::new(false),
        last_key: Cell::new(None),
        guard: RefCell::new(None),
        info: RefCell::new(None),
        started: Cell::new(false),
        ended: Cell::new(false),
        failed: Cell::new(false),
        last_report: Cell::new(Instant::now()),
        audio: Cell::new(None),
        subtitle: Cell::new(None),
        on_close: RefCell::new(Some(Box::new(on_close))),
        nav: nav.clone(),
        server: server.clone(),
    });
    for name in ["time-pos", "duration", "pause"] {
        player.mpv.borrow().observe(name, 1);
    }
    let weak = Rc::downgrade(&player);
    *player.guard.borrow_mut() = Some(crate::mpv::watch({
        let weak = weak.clone();
        move || {
            if let Some(p) = weak.upgrade() {
                p.wake();
            }
        }
    }));

    area.connect_realize({
        let weak = weak.clone();
        move |area| {
            area.make_current();
            if let Some(e) = area.error() {
                if let Some(p) = weak.upgrade() {
                    p.fail(&format!("No video output: {e}"));
                }
                return;
            }
            let Some(p) = weak.upgrade() else { return };
            let display = gdk::Display::default().map_or(std::ptr::null_mut(), |d| wl_display(&d));
            if let Err(e) = p.mpv.borrow_mut().create_render(display) {
                p.fail(&e);
            }
        }
    });
    area.connect_render({
        let weak = weak.clone();
        move |area, _| {
            if let Some(p) = weak.upgrade() {
                let scale = area.scale_factor();
                p.mpv
                    .borrow()
                    .render(area.width() * scale, area.height() * scale);
            }
            glib::Propagation::Stop
        }
    });
    area.connect_unrealize({
        let weak = weak.clone();
        move |area| {
            if let Some(p) = weak.upgrade() {
                area.make_current();
                p.mpv.borrow_mut().free_render();
                CURRENT.with(|c| *c.borrow_mut() = None);
                p.close();
            }
        }
    });

    CURRENT.with(|c| *c.borrow_mut() = Some(player.clone()));
    nav.push(&layers, Vec::new(), Vec::new(), None);
    let item = item.clone();
    nav.spawn_on_top(glib::clone!(
        #[strong]
        player,
        #[strong]
        item,
        async move {
            player.start(&item, start_seconds).await;
        }
    ));
    nav.spawn_on_top(glib::clone!(
        #[weak]
        player,
        async move {
            loop {
                glib::timeout_future(Duration::from_millis(250)).await;
                player.refresh_overlay();
                player.tick();
            }
        }
    ));
}

impl Player {
    async fn start(self: &Rc<Self>, item: &Item, start_seconds: f64) {
        let Some(session) = self.server.session.clone() else {
            return;
        };
        let client = &self.nav.shared.client;
        let ticks = (start_seconds * 10_000_000.0) as i64;
        let info = client
            .playback_info(
                &self.server.address,
                &session.token,
                &session.user_id,
                &item.id,
                ticks,
            )
            .await;
        match info {
            Ok(info) => {
                let header = client.auth_header(Some(&session.token));
                self.audio.set(info.default_audio);
                self.subtitle.set(info.default_subtitle);
                let loaded = self.load(&info, &header, start_seconds);
                *self.info.borrow_mut() = Some(info);
                if let Err(e) = loaded {
                    self.fail(&e);
                }
            }
            Err(Error::Unauthorized) => screens::session_ended(&self.nav, &self.server),
            Err(e) => self.fail(&e.describe(&self.server.name)),
        }
    }

    fn load(&self, info: &PlayInfo, header: &str, start_seconds: f64) -> Result<(), String> {
        let mpv = self.mpv.borrow();
        set_auth_header(&mpv, header)?;
        let start = format!("start={start_seconds:.3}");
        let opts = if start_seconds > 0.0 {
            start.as_str()
        } else {
            ""
        };
        mpv.command(&["loadfile", &info.url, "replace", "-1", opts])
    }

    fn fail(&self, text: &str) {
        self.note.set_label(text);
        self.show_overlay();
    }

    fn wake(self: &Rc<Self>) {
        loop {
            let ev = self.mpv.borrow().poll();
            let Some(ev) = ev else { break };
            match ev {
                Event::Property(name, value) => self.property(&name, value),
                Event::FileLoaded => {
                    self.started.set(true);
                    self.report(ReportKind::Start);
                }
                Event::EndFile(EndReason::Eof) => {
                    self.ended.set(true);
                    self.nav.back();
                }
                Event::EndFile(EndReason::Error(code)) => {
                    self.fail(&format!(
                        "Can't play this: {}",
                        crate::mpv::error_text(code)
                    ));
                }
                _ => {}
            }
        }
        if self
            .mpv
            .borrow()
            .waker
            .render_dirty
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            self.area.queue_render();
        }
    }

    fn property(&self, name: &str, value: Value) {
        match (name, value) {
            ("time-pos", Value::Double(v)) => self.position.set(v),
            ("duration", Value::Double(v)) => self.duration.set(v),
            ("pause", Value::Flag(p)) => {
                let changed = self.paused.replace(p) != p;
                self.state.set_label(if p { "Paused" } else { "" });
                self.refresh_overlay();
                if changed {
                    self.report(ReportKind::Progress);
                }
            }
            _ => return,
        }
        self.times.set_label(&format!(
            "{} / {}",
            format_time(self.position.get()),
            format_time(self.duration.get())
        ));
        let d = self.duration.get();
        self.bar.set_fraction(if d > 0.0 {
            (self.position.get() / d).clamp(0.0, 1.0)
        } else {
            0.0
        });
    }

    fn report_for(&self, failed: bool, position: f64) -> Option<Report> {
        let info = self.info.borrow();
        let info = info.as_ref()?;
        Some(Report {
            item_id: info.item_id.clone(),
            media_source_id: info.media_source_id.clone(),
            play_session_id: info.play_session_id.clone(),
            position_ticks: (position * TICKS) as i64,
            paused: self.paused.get(),
            audio: self.audio.get(),
            subtitle: self.subtitle.get(),
            method: info.method,
            failed,
        })
    }

    /// Tells the server (`PLAY-7`); an answer that fails changes nothing on screen.
    fn report(&self, kind: ReportKind) {
        if !self.started.get() {
            return;
        }
        let Some(report) = self.report_for(false, self.position.get()) else {
            return;
        };
        self.last_report.set(Instant::now());
        let (shared, server) = (self.nav.shared.clone(), self.server.clone());
        glib::spawn_future_local(async move {
            if let Some(s) = &server.session {
                let _ = shared
                    .client
                    .report(&server.address, &s.token, kind, &report)
                    .await;
            }
        });
    }

    fn tick(&self) {
        if self.started.get() && progress_due(self.last_report.get().elapsed()) {
            self.report(ReportKind::Progress);
        }
    }

    /// The screen is gone: tell the server playback stopped, twice if the first try
    /// fails, then let the screen below refresh (`PLAY-7`).
    fn close(&self) {
        let on_close = self.on_close.borrow_mut().take();
        let position = if self.ended.get() {
            self.duration.get()
        } else {
            self.position.get()
        };
        let report = if self.started.get() {
            self.report_for(self.failed.get(), position)
        } else {
            None
        };
        let (shared, server) = (self.nav.shared.clone(), self.server.clone());
        glib::spawn_future_local(async move {
            if let (Some(report), Some(s)) = (report, &server.session) {
                let _ = retry_once(|| {
                    shared
                        .client
                        .report(&server.address, &s.token, ReportKind::Stopped, &report)
                })
                .await;
            }
            if let Some(f) = on_close {
                f();
            }
        });
    }

    fn show_overlay(&self) {
        self.last_key.set(Some(Instant::now()));
        self.refresh_overlay();
    }

    fn refresh_overlay(&self) {
        let since = self.last_key.get().map(|t| t.elapsed());
        self.overlay
            .set_visible(overlay_visible(self.paused.get(), since));
    }

    fn act(&self, action: Action) {
        let mpv = self.mpv.borrow();
        match action {
            Action::PlayPause => {
                let _ = mpv.command(&["cycle", "pause"]);
                self.show_overlay();
            }
            Action::SeekBack | Action::SeekForward => {
                let delta = if action == Action::SeekBack {
                    -SEEK_SECONDS
                } else {
                    SEEK_SECONDS
                };
                let target = seek_target(self.position.get(), delta, self.duration.get());
                let _ = mpv.command(&["seek", &format!("{target:.3}"), "absolute"]);
                self.position.set(target);
                self.show_overlay();
                self.report(ReportKind::Progress);
            }
            Action::Accept => {
                if self.overlay.is_visible() && !self.paused.get() {
                    self.last_key.set(None);
                    self.refresh_overlay();
                } else {
                    self.show_overlay();
                }
            }
            Action::Next | Action::Previous | Action::Options => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_as_clock_values() {
        assert_eq!(format_time(0.0), "0:00");
        assert_eq!(format_time(125.4), "2:05");
        assert_eq!(format_time(3723.0), "1:02:03");
        assert_eq!(format_time(-5.0), "0:00");
    }

    #[test]
    fn a_seek_stays_inside_the_file() {
        assert_eq!(seek_target(100.0, 10.0, 600.0), 110.0);
        assert_eq!(seek_target(100.0, -10.0, 600.0), 90.0);
        assert_eq!(seek_target(4.0, -10.0, 600.0), 0.0);
        assert_eq!(seek_target(595.0, 10.0, 600.0), 600.0);
        assert_eq!(seek_target(5.0, 10.0, 0.0), 15.0);
    }

    #[test]
    fn the_overlay_hides_four_seconds_after_a_key_and_stays_while_paused() {
        let ms = Duration::from_millis;
        assert!(overlay_visible(false, Some(ms(0))));
        assert!(overlay_visible(false, Some(ms(3999))));
        assert!(!overlay_visible(false, Some(ms(4000))));
        assert!(!overlay_visible(false, None));
        assert!(overlay_visible(true, None));
        assert!(overlay_visible(true, Some(ms(60_000))));
    }

    #[test]
    fn resume_starts_at_the_saved_position_unless_watched_or_near_the_start() {
        let mut item = Item {
            position_ticks: 37_230_000_000,
            ..Item::default()
        };
        assert_eq!(start_position(&item), 3723.0);
        item.played = true;
        assert_eq!(start_position(&item), 0.0, "a watched title starts over");
        item.played = false;
        item.position_ticks = 99_000_000;
        assert_eq!(start_position(&item), 0.0, "9.9 s is no position");
        item.position_ticks = 100_000_000;
        assert_eq!(start_position(&item), 10.0);
        assert_eq!(start_position(&Item::default()), 0.0);
    }

    #[test]
    fn progress_is_due_every_ten_seconds() {
        assert!(!progress_due(Duration::from_millis(9_999)));
        assert!(progress_due(Duration::from_secs(10)));
    }

    #[test]
    fn a_failed_stopped_report_is_tried_once_more_and_no_more() {
        let calls = Cell::new(0);
        let ok = glib::MainContext::new().block_on(retry_once(|| {
            calls.set(calls.get() + 1);
            let n = calls.get();
            async move { if n == 1 { Err("down") } else { Ok(n) } }
        }));
        assert_eq!(ok, Ok(2));
        calls.set(0);
        let bad: Result<i32, &str> = glib::MainContext::new().block_on(retry_once(|| {
            calls.set(calls.get() + 1);
            async { Err("down") }
        }));
        assert_eq!(bad, Err("down"));
        assert_eq!(calls.get(), 2, "one try and one retry");
    }

    #[test]
    fn mpv_is_set_up_without_its_own_interface_and_with_hardware_decoding() {
        let o = mpv_options();
        for (k, v) in [
            ("config", "no"),
            ("load-scripts", "no"),
            ("osc", "no"),
            ("input-default-bindings", "no"),
            ("input-vo-keyboard", "no"),
            ("hwdec", "auto-safe"),
            ("vo", "libmpv"),
        ] {
            assert!(o.contains(&(k, v)), "{k}={v}");
        }
        assert!(Mpv::new(&o).is_ok(), "libmpv accepts every option");
    }
}

#[cfg(test)]
mod header_tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn libmpv_sends_the_token_in_a_header_and_not_in_the_url() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let got = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            String::from_utf8_lossy(&buf[..n]).into_owned()
        });
        let mut o = mpv_options();
        o.retain(|(k, _)| *k != "vo");
        o.push(("vo", "null"));
        o.push(("ao", "null"));
        let mpv = Mpv::new(&o).unwrap();
        let header = "MediaBrowser Client=\"Jellybean\", Device=\"d\", Token=\"secret\"";
        set_auth_header(&mpv, header).unwrap();
        mpv.command(&[
            "loadfile",
            &format!("http://127.0.0.1:{port}/Videos/x/stream"),
            "replace",
            "-1",
            "",
        ])
        .unwrap();
        let req = got.join().unwrap();
        assert!(req.starts_with("GET /Videos/x/stream "), "{req}");
        assert!(req.contains(&format!("Authorization: {header}")), "{req}");
    }
}
