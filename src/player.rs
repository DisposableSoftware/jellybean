//! The player screen (`PLAY-1` to `PLAY-11`): libmpv draws into a `GtkGLArea`, the
//! Jellyfin server says how to play, and the playback keys act on it.

use crate::accounts::Server;
use crate::jellyfin::{Error, Item, PlayInfo, Report, ReportKind, StreamKind};
use crate::mpv::{EndReason, Event, Mpv, Value, WatchGuard};
use crate::screens::{self, Nav};
use crate::{keys, tracks};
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

/// The overlay fades out this long before it is hidden (`LOOK-20`).
const FADE_MS: u64 = 150;
/// Progress goes to the server this often (`PLAY-7`).
pub const PROGRESS_SECONDS: u64 = 10;
/// A saved position this close to the start counts as none (`PLAY-5`).
pub const RESUME_MIN_SECONDS: f64 = 10.0;
const TICKS: f64 = 10_000_000.0;
/// The id of the `loadfile` command, to read its answer.
const LOAD: u64 = 1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    PlayPause,
    SeekBack,
    SeekForward,
    Next,
    Previous,
    Accept,
    Back,
    Options,
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<Player>>> = const { RefCell::new(None) };
}

/// Sends a key's action to the player on screen. False when no player is open, or when the
/// player leaves the key to its usual job (`accept` on a button, `back` out of the
/// screen), so the other keys do nothing elsewhere (`KEY-8`).
pub fn dispatch(action: Action) -> bool {
    let player = CURRENT.with(|c| c.borrow().clone());
    player.is_some_and(|p| p.act(action))
}

/// The options libmpv starts with (`PLAY-3`): hardware decoding on, and nothing of mpv's
/// own user interface, config, scripts or key handling.
pub fn mpv_options() -> Vec<(&'static str, &'static str)> {
    vec![
        ("config", "no"),
        ("load-scripts", "no"),
        ("load-stats-overlay", "no"),
        ("load-console", "no"),
        ("load-commands", "no"),
        ("load-select", "no"),
        ("load-positioning", "no"),
        ("load-context-menu", "no"),
        ("load-auto-profiles", "no"),
        ("osc", "no"),
        ("input-default-bindings", "no"),
        ("input-vo-keyboard", "no"),
        ("input-terminal", "no"),
        ("terminal", "no"),
        ("osd-level", "0"),
        ("ytdl", "no"),
        ("idle", "yes"),
        ("vo", "libmpv"),
        ("hwdec", "vaapi,vaapi-copy"),
        ("sub-auto", "no"),
        ("audio-file-auto", "no"),
        ("audio-display", "no"),
    ]
}

/// `mpv_options` plus what tests set in the environment: `JELLYBEAN_MPV_AO` is mpv's `ao`, for a
/// machine with no sound server, and `JELLYBEAN_MPV_LOG` (`v`, `info`, `warn`) makes libmpv log to
/// stderr at that level.
pub fn mpv_options_with(env: &dyn Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let mut o: Vec<(String, String)> = mpv_options()
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    if let Some(ao) = env("JELLYBEAN_MPV_AO").filter(|v| !v.is_empty()) {
        o.push(("ao".into(), ao));
    }
    if let Some(level) = env("JELLYBEAN_MPV_LOG").filter(|v| !v.is_empty()) {
        o.retain(|(k, _)| k != "terminal");
        o.push(("terminal".into(), "yes".into()));
        o.push(("msg-level".into(), format!("all={level}")));
    }
    o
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

/// What the overlay and the error screen call a title: an episode with its series.
pub fn display_title(item: &Item) -> String {
    if item.kind == "Episode" && !item.series_name.is_empty() {
        format!("{}  ·  {}", item.series_name, item.name)
    } else {
        item.name.clone()
    }
}

/// The episode `step` away from `current` in the series' order, across seasons (`PLAY-8`).
pub fn neighbour<'a>(episodes: &'a [Item], current: &str, step: i64) -> Option<&'a Item> {
    let at = episodes.iter().position(|e| e.id == current)? as i64;
    usize::try_from(at + step)
        .ok()
        .and_then(|i| episodes.get(i))
}

/// The session is asked not to idle only while the video runs (`PLAY-9`).
pub fn should_inhibit(started: bool, paused: bool, closed: bool) -> bool {
    started && !paused && !closed
}

/// A string list set from nodes keeps the header whole: as text, mpv would split it at
/// every comma, and the header has commas.
pub fn set_auth_header(mpv: &Mpv, header: &str) -> Result<(), String> {
    mpv.set_string_list("http-header-fields", &[&format!("Authorization: {header}")])
}

/// What the error screen says when libmpv fails (`PLAY-10`).
pub fn mpv_failure_reason(code: i32) -> String {
    match code {
        -13 => "The file couldn't be opened".into(),
        -14 => "There is no sound output".into(),
        -15 => "There is no video output".into(),
        -16 | -17 => "The player doesn't know this file's format".into(),
        _ => crate::mpv::error_text(code),
    }
}

/// The hint line of the overlay (`PLAY-11`): the keys bound now, and what they do.
pub fn hint_texts(label: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let keyed = |names: &[&str], text: &str| {
        let found: Vec<String> = names.iter().filter_map(|n| label(n)).collect();
        if found.is_empty() {
            text.to_owned()
        } else {
            format!("{}  {text}", found.join(" / "))
        }
    };
    vec![
        keyed(&["play-pause"], "Play/Pause"),
        keyed(&["seek-back", "seek-forward"], "Seek"),
        keyed(&["options"], "Audio & subtitles"),
        keyed(&["back"], "Back"),
    ]
}

pub struct Player {
    mpv: RefCell<Mpv>,
    area: gtk::GLArea,
    layers: gtk::Overlay,
    overlay: gtk::Box,
    bar: gtk::ProgressBar,
    times: gtk::Label,
    state: gtk::Label,
    picker: RefCell<Option<gtk::ScrolledWindow>>,
    error: RefCell<Option<gtk::Box>>,
    item: RefCell<Item>,
    start_seconds: Cell<f64>,
    title: gtk::Label,
    note: gtk::Label,
    episodes: RefCell<Option<Vec<Item>>>,
    switching: Cell<bool>,
    position: Cell<f64>,
    duration: Cell<f64>,
    paused: Cell<bool>,
    last_key: Cell<Option<Instant>>,
    guard: RefCell<Option<WatchGuard>>,
    info: RefCell<Option<PlayInfo>>,
    started: Cell<bool>,
    ended: Cell<bool>,
    closed: Cell<bool>,
    inhibit: Cell<u32>,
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

fn focus_later(w: &impl IsA<gtk::Widget>) {
    let w = w.clone().upcast::<gtk::Widget>();
    glib::idle_add_local_once(move || screens::focus_visibly(&w));
}

/// `Can't play <title>`, the reason, and `Try again` (when there is something to retry) and
/// `Back` (`PLAY-10`).
fn error_box(nav: &Rc<Nav>, title: &str, reason: &str, retry: Option<Box<dyn Fn()>>) -> gtk::Box {
    let b = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .css_classes(["player-picker"])
        .build();
    b.append(
        &gtk::Label::builder()
            .label(format!("Can't play {title}"))
            .css_classes(["title-2"])
            .build(),
    );
    if !reason.is_empty() {
        b.append(
            &gtk::Label::builder()
                .label(reason)
                .wrap(true)
                .max_width_chars(50)
                .css_classes(["dim-label"])
                .build(),
        );
    }
    let back = gtk::Button::with_label("Back");
    back.connect_clicked({
        let nav = nav.clone();
        move |_| nav.back()
    });
    let first: gtk::Button = match retry {
        Some(retry) => {
            let again = gtk::Button::with_label("Try again");
            again.connect_clicked(move |_| retry());
            b.append(&again);
            again
        }
        None => back.clone(),
    };
    b.append(&back);
    focus_later(&first);
    b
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
        .label(display_title(item))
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
    let hints = gtk::Box::builder()
        .spacing(24)
        .halign(gtk::Align::Center)
        .css_classes(["hint-bar"])
        .build();
    for text in hint_texts(&keys::label) {
        hints.append(
            &gtk::Label::builder()
                .label(text)
                .css_classes(["dim-label"])
                .build(),
        );
    }
    let overlay = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .valign(gtk::Align::End)
        .css_classes(["player-overlay"])
        .build();
    for w in [
        title.clone().upcast_ref::<gtk::Widget>(),
        bar.upcast_ref(),
        row.upcast_ref(),
        hints.upcast_ref(),
    ] {
        overlay.append(w);
    }
    let layers = gtk::Overlay::builder()
        .child(&area)
        .css_classes(["player"])
        .build();
    layers.add_overlay(&overlay);
    let note = gtk::Label::builder()
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Start)
        .visible(false)
        .css_classes(["player-overlay", "player-note"])
        .build();
    layers.add_overlay(&note);

    let options = mpv_options_with(&|k| std::env::var(k).ok());
    let options: Vec<(&str, &str)> = options
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let mpv = match Mpv::new(&options) {
        Ok(m) => m,
        Err(e) => {
            layers.add_overlay(&error_box(nav, &display_title(item), &e, None));
            nav.push(&layers, Vec::new(), Vec::new(), None);
            return;
        }
    };
    let player = Rc::new(Player {
        mpv: RefCell::new(mpv),
        area: area.clone(),
        layers: layers.clone(),
        overlay,
        bar,
        times,
        state,
        picker: RefCell::new(None),
        error: RefCell::new(None),
        item: RefCell::new(item.clone()),
        start_seconds: Cell::new(start_seconds),
        title,
        note,
        episodes: RefCell::new(None),
        switching: Cell::new(false),
        position: Cell::new(0.0),
        duration: Cell::new(0.0),
        paused: Cell::new(false),
        last_key: Cell::new(None),
        guard: RefCell::new(None),
        info: RefCell::new(None),
        started: Cell::new(false),
        ended: Cell::new(false),
        closed: Cell::new(false),
        inhibit: Cell::new(0),
        last_report: Cell::new(Instant::now()),
        audio: Cell::new(None),
        subtitle: Cell::new(None),
        on_close: RefCell::new(Some(Box::new(on_close))),
        nav: nav.clone(),
        server: server.clone(),
    });
    for name in ["time-pos", "duration", "pause", "track-list/count"] {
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
    nav.shared.updater.set_playing(true);
    nav.push(&layers, Vec::new(), Vec::new(), None);
    nav.spawn_on_top(glib::clone!(
        #[strong]
        player,
        async move {
            player.start(start_seconds).await;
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
    async fn start(self: &Rc<Self>, start_seconds: f64) {
        let Some(session) = self.server.session.clone() else {
            return;
        };
        let client = &self.nav.shared.client;
        let ticks = (start_seconds * TICKS) as i64;
        let item_id = self.item.borrow().id.clone();
        let info = client
            .playback_info(
                &self.server.address,
                &session.token,
                &session.user_id,
                &item_id,
                ticks,
            )
            .await;
        match info {
            Ok(info) => {
                let header = client.auth_header(Some(&session.token));
                let (audio, subtitle) = tracks::first_choice(&info);
                self.audio.set(audio);
                self.subtitle.set(subtitle);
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
        mpv.command_async(LOAD, &["loadfile", &info.url, "replace", "-1", opts])
    }

    /// The error screen (`PLAY-10`). The server hears that playback failed when it had
    /// started, and a retry keeps the position.
    fn fail(self: &Rc<Self>, reason: &str) {
        if self.error.borrow().is_some() {
            return;
        }
        if self.started.replace(false)
            && let Some(report) = self.report_for(true, self.position.get())
        {
            self.send_stopped(report, None);
        }
        let _ = self.mpv.borrow().command_async(0, &["stop"]);
        self.update_inhibit();
        self.close_picker();
        let weak = Rc::downgrade(self);
        let retry: Box<dyn Fn()> = Box::new(move || {
            if let Some(p) = weak.upgrade() {
                p.retry();
            }
        });
        let b = error_box(
            &self.nav,
            &display_title(&self.item.borrow()),
            reason,
            Some(retry),
        );
        self.layers.add_overlay(&b);
        *self.error.borrow_mut() = Some(b);
    }

    fn retry(self: &Rc<Self>) {
        if let Some(b) = self.error.borrow_mut().take() {
            self.layers.remove_overlay(&b);
        }
        let from = if self.position.get() >= RESUME_MIN_SECONDS {
            self.position.get()
        } else {
            self.start_seconds.get()
        };
        *self.info.borrow_mut() = None;
        let me = self.clone();
        self.nav.spawn_on_top(async move {
            me.start(from).await;
        });
    }

    fn wake(self: &Rc<Self>) {
        loop {
            let ev = self.mpv.borrow().poll();
            let Some(ev) = ev else { break };
            match ev {
                Event::Property(name, value) => self.property(&name, value),
                Event::FileLoaded => {
                    self.started.set(true);
                    self.add_external_subtitles();
                    self.apply_tracks();
                    self.update_inhibit();
                    self.report(ReportKind::Start);
                }
                Event::Reply(LOAD, code) if code < 0 => {
                    self.fail(&mpv_failure_reason(code));
                }
                Event::EndFile(EndReason::Eof) => {
                    self.ended.set(true);
                    self.go(1, true);
                }
                Event::EndFile(EndReason::Error(code)) => {
                    self.fail(&mpv_failure_reason(code));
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
            ("track-list/count", _) => {
                self.apply_tracks();
                return;
            }
            ("pause", Value::Flag(p)) => {
                let changed = self.paused.replace(p) != p;
                self.state.set_label(if p { "Paused" } else { "" });
                self.refresh_overlay();
                self.update_inhibit();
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

    /// External subtitle files, added in the background after the file's own tracks
    /// (`PLAY-6`); the choice is applied when their tracks appear.
    fn add_external_subtitles(&self) {
        let info = self.info.borrow();
        let Some(info) = info.as_ref() else { return };
        let mpv = self.mpv.borrow();
        for s in tracks::in_mpv_order(&info.streams, StreamKind::Subtitle) {
            if let Some(url) = &s.external_url {
                let _ = mpv.command_async(0, &["sub-add", url, "auto"]);
            }
        }
    }

    /// Plays the chosen audio track and subtitles (`PLAY-6`).
    fn apply_tracks(&self) {
        if !self.started.get() {
            return;
        }
        let info = self.info.borrow();
        let Some(info) = info.as_ref() else { return };
        let mpv = self.mpv.borrow();
        if let Some(id) = self
            .audio
            .get()
            .and_then(|i| tracks::mpv_id(&info.streams, StreamKind::Audio, i))
        {
            let _ = mpv.command_async(0, &["set", "aid", &id.to_string()]);
        }
        match self.subtitle.get() {
            None => {
                let _ = mpv.command_async(0, &["set", "sid", "no"]);
            }
            Some(i) => {
                if let Some(id) = tracks::mpv_id(&info.streams, StreamKind::Subtitle, i) {
                    let _ = mpv.command_async(0, &["set", "sid", &id.to_string()]);
                }
            }
        }
    }

    fn choice_button(label: &str, current: bool) -> gtk::Button {
        let b = gtk::Button::with_label(&format!("{} {label}", if current { "•" } else { " " }));
        if let Some(l) = b.child().and_downcast::<gtk::Label>() {
            l.set_xalign(0.0);
        }
        b
    }

    /// The audio and subtitle lists (`PLAY-6`).
    fn open_picker(self: &Rc<Self>) {
        let info = self.info.borrow().clone();
        let Some(info) = info else { return };
        let list = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let mut focus: Option<gtk::Button> = None;
        let heading = |t: &str| {
            gtk::Label::builder()
                .label(t)
                .halign(gtk::Align::Start)
                .css_classes(["heading", "dim-label"])
                .build()
        };
        list.append(&heading("Audio"));
        for s in tracks::in_mpv_order(&info.streams, StreamKind::Audio) {
            let current = self.audio.get() == Some(s.index);
            let b = Self::choice_button(&tracks::label(s), current);
            let (weak, index) = (Rc::downgrade(self), s.index);
            b.connect_clicked(move |_| {
                if let Some(p) = weak.upgrade() {
                    p.audio.set(Some(index));
                    p.chosen();
                }
            });
            if current || focus.is_none() {
                focus = Some(b.clone());
            }
            list.append(&b);
        }
        list.append(&heading("Subtitles"));
        let mut entries: Vec<(String, Option<i64>)> = vec![("Off".to_owned(), None)];
        entries.extend(
            tracks::in_mpv_order(&info.streams, StreamKind::Subtitle)
                .into_iter()
                .map(|s| (tracks::label(s), Some(s.index))),
        );
        for (text, index) in entries {
            let current = self.subtitle.get() == index;
            let b = Self::choice_button(&text, current);
            let weak = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                if let Some(p) = weak.upgrade() {
                    p.subtitle.set(index);
                    p.chosen();
                }
            });
            if current && self.subtitle.get().is_some() {
                focus = Some(b.clone());
            }
            list.append(&b);
        }
        let max = (self.layers.height() * 8 / 10).max(200);
        let scroller = gtk::ScrolledWindow::builder()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .propagate_natural_width(true)
            .max_content_height(max)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .css_classes(["player-picker"])
            .build();
        self.layers.add_overlay(&scroller);
        *self.picker.borrow_mut() = Some(scroller);
        if let Some(f) = focus {
            focus_later(&f);
        }
    }

    fn close_picker(&self) {
        if let Some(p) = self.picker.borrow_mut().take() {
            self.layers.remove_overlay(&p);
        }
    }

    /// A track was picked: it plays at once, the server hears, the list closes.
    fn chosen(&self) {
        self.apply_tracks();
        self.report(ReportKind::Progress);
        self.close_picker();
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

    /// `Stopped`, tried twice (`PLAY-7`), then `then`.
    fn send_stopped(&self, report: Report, then: Option<Box<dyn FnOnce()>>) {
        let (shared, server) = (self.nav.shared.clone(), self.server.clone());
        glib::spawn_future_local(async move {
            if let Some(s) = &server.session {
                let _ = retry_once(|| {
                    shared
                        .client
                        .report(&server.address, &s.token, ReportKind::Stopped, &report)
                })
                .await;
            }
            if let Some(f) = then {
                f();
            }
        });
    }

    fn tick(&self) {
        if self.started.get() && progress_due(self.last_report.get().elapsed()) {
            self.report(ReportKind::Progress);
        }
    }

    /// Asks the session not to idle while the video runs (`PLAY-9`).
    fn update_inhibit(&self) {
        let want = should_inhibit(self.started.get(), self.paused.get(), self.closed.get());
        let Some(app) = self.nav.window().and_then(|w| w.application()) else {
            return;
        };
        let cookie = self.inhibit.get();
        if want && cookie == 0 {
            let c = app.inhibit(
                self.nav.window().as_ref(),
                gtk::ApplicationInhibitFlags::IDLE,
                Some("Playing a video"),
            );
            self.inhibit.set(c);
        } else if !want && cookie != 0 {
            app.uninhibit(cookie);
            self.inhibit.set(0);
        }
    }

    /// The screen is gone: tell the server playback stopped, then let the screen below
    /// refresh (`PLAY-7`).
    fn close(&self) {
        self.closed.set(true);
        self.nav.shared.updater.set_playing(false);
        self.update_inhibit();
        let on_close = self.on_close.borrow_mut().take();
        let position = if self.ended.get() {
            self.duration.get()
        } else {
            self.position.get()
        };
        let report = if self.started.get() {
            self.report_for(false, position)
        } else {
            None
        };
        match report {
            Some(r) => self.send_stopped(r, on_close),
            None => {
                if let Some(f) = on_close {
                    f();
                }
            }
        }
    }

    /// The episode `step` away, with the series' list read once (`PLAY-8`).
    async fn neighbour_episode(self: &Rc<Self>, step: i64) -> Option<Item> {
        let current = self.item.borrow().clone();
        let series = current
            .series_id
            .clone()
            .filter(|_| current.kind == "Episode")?;
        if self.episodes.borrow().is_none() {
            let session = self.server.session.clone()?;
            let list = self
                .nav
                .shared
                .client
                .episodes(
                    &self.server.address,
                    &session.token,
                    &session.user_id,
                    &series,
                    None,
                )
                .await
                .ok()?;
            *self.episodes.borrow_mut() = Some(list);
        }
        let list = self.episodes.borrow();
        neighbour(list.as_deref()?, &current.id, step).cloned()
    }

    /// `next`, `previous` and the end of an episode (`PLAY-8`): the neighbouring episode
    /// plays at once; at the end of the series, or for anything that is not an episode,
    /// the key does nothing and the end of the file closes the player.
    fn go(self: &Rc<Self>, step: i64, at_end: bool) {
        if self.switching.replace(true) {
            return;
        }
        let me = self.clone();
        self.nav.spawn_on_top(async move {
            match me.neighbour_episode(step).await {
                Some(next) => me.switch_to(next, at_end),
                None if at_end => me.nav.back(),
                None => {}
            }
            me.switching.set(false);
        });
    }

    fn switch_to(self: &Rc<Self>, next: Item, announce: bool) {
        if self.started.replace(false) {
            let position = if self.ended.get() {
                self.duration.get()
            } else {
                self.position.get()
            };
            if let Some(report) = self.report_for(false, position) {
                self.send_stopped(report, None);
            }
        }
        self.update_inhibit();
        self.close_picker();
        self.ended.set(false);
        self.position.set(0.0);
        self.duration.set(0.0);
        *self.info.borrow_mut() = None;
        let from = start_position(&next);
        self.start_seconds.set(from);
        self.title.set_label(&display_title(&next));
        if announce {
            self.note.set_label(&format!("Next: {}", next.name));
            self.note.set_visible(true);
            let note = self.note.clone();
            glib::timeout_add_local_once(Duration::from_secs(2), move || note.set_visible(false));
        }
        *self.item.borrow_mut() = next;
        self.show_overlay();
        let me = self.clone();
        self.nav.spawn_on_top(async move {
            me.start(from).await;
        });
    }

    fn show_overlay(&self) {
        self.last_key.set(Some(Instant::now()));
        self.refresh_overlay();
    }

    fn refresh_overlay(&self) {
        let since = self.last_key.get().map(|t| t.elapsed());
        if overlay_visible(self.paused.get(), since) {
            self.overlay.set_visible(true);
            self.overlay.remove_css_class("faded");
        } else if self.overlay.is_visible() && !self.overlay.has_css_class("faded") {
            // `LOOK-20`: fade out, then hide, so the video area is not covered by a clear bar.
            self.overlay.add_css_class("faded");
            let weak = self.overlay.downgrade();
            glib::timeout_add_local_once(Duration::from_millis(FADE_MS), move || {
                if let Some(o) = weak.upgrade()
                    && o.has_css_class("faded")
                {
                    o.set_visible(false);
                }
            });
        }
    }

    /// True when the key was used here (`dispatch`).
    fn act(self: &Rc<Self>, action: Action) -> bool {
        let list_open = self.picker.borrow().is_some();
        let failed = self.error.borrow().is_some();
        match action {
            Action::Accept => {
                if list_open || failed {
                    return false;
                }
                if self.overlay.is_visible() && !self.paused.get() {
                    self.last_key.set(None);
                    self.refresh_overlay();
                } else {
                    self.show_overlay();
                }
                true
            }
            Action::Back => {
                if list_open {
                    self.close_picker();
                    true
                } else {
                    false
                }
            }
            _ if failed => true,
            Action::Options => {
                if list_open {
                    self.close_picker();
                } else {
                    self.open_picker();
                }
                true
            }
            Action::PlayPause => {
                let _ = self.mpv.borrow().command_async(0, &["cycle", "pause"]);
                self.show_overlay();
                true
            }
            Action::SeekBack | Action::SeekForward => {
                let delta = if action == Action::SeekBack {
                    -SEEK_SECONDS
                } else {
                    SEEK_SECONDS
                };
                let target = seek_target(self.position.get(), delta, self.duration.get());
                let _ = self
                    .mpv
                    .borrow()
                    .command_async(0, &["seek", &format!("{target:.3}"), "absolute"]);
                self.position.set(target);
                self.show_overlay();
                self.report(ReportKind::Progress);
                true
            }
            Action::Next => {
                self.go(1, false);
                true
            }
            Action::Previous => {
                self.go(-1, false);
                true
            }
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
            ("load-stats-overlay", "no"),
            ("load-console", "no"),
            ("load-commands", "no"),
            ("load-select", "no"),
            ("load-positioning", "no"),
            ("load-context-menu", "no"),
            ("hwdec", "vaapi,vaapi-copy"),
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

#[cfg(test)]
mod screen_tests {
    use super::*;

    #[test]
    fn a_test_can_pick_the_audio_output_through_the_environment() {
        let none = mpv_options_with(&|_| None);
        assert!(
            none.iter().all(|(k, _)| k != "ao"),
            "the default is mpv's own choice"
        );
        let null = mpv_options_with(&|k| (k == "JELLYBEAN_MPV_AO").then(|| "null".to_owned()));
        assert!(null.contains(&("ao".to_owned(), "null".to_owned())));
        assert!(
            mpv_options_with(&|_| Some(String::new()))
                .iter()
                .all(|(k, _)| k != "ao")
        );
    }

    #[test]
    fn the_player_keys_do_nothing_when_no_player_is_open() {
        for a in [
            Action::PlayPause,
            Action::SeekBack,
            Action::SeekForward,
            Action::Next,
            Action::Previous,
            Action::Accept,
            Action::Back,
            Action::Options,
        ] {
            assert!(!dispatch(a), "{a:?}");
        }
    }

    #[test]
    fn the_neighbouring_episode_crosses_seasons_and_stops_at_the_ends() {
        let ep = |id: &str| Item {
            id: id.into(),
            kind: "Episode".into(),
            ..Item::default()
        };
        let list = vec![ep("a"), ep("b"), ep("c")];
        assert_eq!(neighbour(&list, "a", 1).map(|e| e.id.as_str()), Some("b"));
        assert_eq!(neighbour(&list, "c", -1).map(|e| e.id.as_str()), Some("b"));
        assert!(
            neighbour(&list, "a", -1).is_none(),
            "the first has no previous"
        );
        assert!(neighbour(&list, "c", 1).is_none(), "the last has no next");
        assert!(neighbour(&list, "zz", 1).is_none(), "not in the list");
    }

    #[test]
    fn an_episode_is_shown_with_its_series() {
        let e = Item {
            kind: "Episode".into(),
            series_name: "Show".into(),
            name: "Pilot".into(),
            ..Item::default()
        };
        assert_eq!(display_title(&e), "Show  ·  Pilot");
        let m = Item {
            name: "Alien".into(),
            ..Item::default()
        };
        assert_eq!(display_title(&m), "Alien");
    }

    #[test]
    fn the_session_may_idle_unless_the_video_runs() {
        assert!(should_inhibit(true, false, false));
        assert!(!should_inhibit(false, false, false), "nothing loaded");
        assert!(!should_inhibit(true, true, false), "paused");
        assert!(!should_inhibit(true, false, true), "the screen is gone");
    }

    #[test]
    fn the_failures_read_in_plain_words() {
        assert_eq!(mpv_failure_reason(-13), "The file couldn't be opened");
        assert_eq!(mpv_failure_reason(-14), "There is no sound output");
        assert_eq!(
            crate::jellyfin::Error::NotPlayable.describe("Fake"),
            "The server can't play this file"
        );
        assert_eq!(
            crate::jellyfin::Error::Unreachable.describe("Fake"),
            "Can't reach Fake"
        );
        assert!(!mpv_failure_reason(-20).is_empty());
    }

    #[test]
    fn the_hint_line_names_what_the_keys_do() {
        let with = |n: &str| match n {
            "play-pause" => Some("Space".to_owned()),
            "seek-back" => Some("Ctrl+Left".to_owned()),
            "seek-forward" => Some("Ctrl+Right".to_owned()),
            "options" => Some("O".to_owned()),
            "back" => Some("Esc".to_owned()),
            _ => None,
        };
        assert_eq!(
            hint_texts(&with),
            [
                "Space  Play/Pause",
                "Ctrl+Left / Ctrl+Right  Seek",
                "O  Audio & subtitles",
                "Esc  Back"
            ]
        );
        assert_eq!(
            hint_texts(&|_| None),
            ["Play/Pause", "Seek", "Audio & subtitles", "Back"],
            "a key with no label still has its words"
        );
    }
}
