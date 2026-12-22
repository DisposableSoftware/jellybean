//! The player screen (`PLAY-1` to `PLAY-11`): libmpv draws into a `GtkGLArea`, the
//! Jellyfin server says how to play, and the playback keys act on it.

use crate::accounts::Server;
use crate::jellyfin::{
    Error, Item, PlayInfo, PlayMethod, PlaybackRequest, Report, ReportKind, StreamKind,
    is_bitmap_subtitle,
};
use crate::mpv::{EndReason, Event, Mpv, Value, WatchGuard};
use crate::screens::{self, Nav};
use crate::{keys, tracks};
use gtk::glib::translate::ToGlibPtr;
use gtk::{gdk, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How often the server is asked for the new subtitle file, and the wait between (`PLAY-16`).
const LISTING_ASKS: u32 = 10;
const LISTING_WAIT: Duration = Duration::from_secs(1);

/// What the subtitle finder shows under its language row (`PLAY-15`).
enum Finder {
    Line(&'static str),
    Message(String),
    Results(Vec<crate::jellyfin::RemoteSubtitle>),
    Downloading,
}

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
const SUB_ADD: u64 = 2;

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

/// Whether a player screen is open: `menu` and `show-help` leave it alone (`PLAY-11`).
pub fn is_open() -> bool {
    CURRENT.with(|c| c.borrow().is_some())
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
        // The network and the cache (`STRM-3`, `STRM-9`).
        ("network-timeout", "10"),
        (
            "stream-lavf-o",
            "reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,reconnect_delay_max=4",
        ),
        ("cache", "yes"),
        ("demuxer-readahead-secs", "30"),
        ("demuxer-max-bytes", "150MiB"),
        ("demuxer-max-back-bytes", "50MiB"),
        ("cache-pause-wait", "3"),
        ("video-sync", "audio"),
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
    // `JELLYBEAN_MPV_OPTS="name=value;name=value"`: more options, for trying settings.
    if let Some(more) = env("JELLYBEAN_MPV_OPTS") {
        for pair in more.split(';') {
            if let Some((k, v)) = pair.split_once('=') {
                o.push((k.trim().to_owned(), v.trim().to_owned()));
            }
        }
    }
    o
}

/// How many times a lost connection is retried, and how long to wait between tries
/// (`STRM-4`).
pub const RETRIES: u32 = 3;
pub const RETRY_DELAY: Duration = Duration::from_secs(2);
/// Waiting with no data for this long counts as a lost connection (`STRM-4`).
pub const STALL_LIMIT: Duration = Duration::from_secs(20);
/// A seek that has not landed after this long shows `Buffering` (`STRM-2`).
pub const SEEK_BUFFERING: Duration = Duration::from_millis(400);
/// Seek keys closer together than this jump by keyframes, so the video follows (`STRM-5`).
pub const SEEK_BURST: Duration = Duration::from_millis(500);

/// What the player is waiting for, and so what the line over the video says (`STRM-2`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wait {
    pub reconnecting: bool,
    /// A frame has been ready since the last load.
    pub frame_ready: bool,
    /// The load is the new stream of a track change, not the start of a title.
    pub reloading: bool,
    pub paused_for_cache: bool,
    pub cache_percent: Option<i64>,
    /// How long the last seek has been waiting to land.
    pub seeking_for: Option<Duration>,
    pub failed: bool,
}

pub fn wait_line(w: &Wait) -> Option<String> {
    if w.failed {
        None
    } else if w.reconnecting {
        Some("Reconnecting…".into())
    } else if !w.frame_ready {
        Some(
            if w.reloading {
                "Buffering"
            } else {
                "Starting…"
            }
            .into(),
        )
    } else if w.paused_for_cache {
        Some(match w.cache_percent {
            Some(p) if (0..100).contains(&p) => format!("Buffering {p}%"),
            _ => "Buffering".into(),
        })
    } else if w.seeking_for.is_some_and(|d| d >= SEEK_BUFFERING) {
        Some("Buffering".into())
    } else {
        None
    }
}

/// Whether the wait has gone on long enough to count as a lost connection (`STRM-4`).
pub fn stalled(waiting_for: Option<Duration>) -> bool {
    waiting_for.is_some_and(|d| d >= STALL_LIMIT)
}

/// A file that ends this long before its length was cut off by the network, not finished
/// (`STRM-4`).
pub const EARLY_END_SECONDS: f64 = 30.0;

pub fn ended_early(position: f64, duration: f64) -> bool {
    duration > 0.0 && position + EARLY_END_SECONDS < duration
}

/// Whether a failure is the network's, so a retry can help (`STRM-4`); the others (no sound
/// or video output, an unknown format) end at the error screen.
pub fn worth_retrying(code: i32) -> bool {
    !matches!(code, -17..=-14)
}

/// `[playback] max_bitrate` in bits per second for `PlaybackInfo`; none for no limit
/// (`STRM-6`).
pub fn max_bitrate_bps(mbps: u32) -> Option<i64> {
    (mbps > 0).then(|| i64::from(mbps) * 1_000_000)
}

/// Whether a track change needs a new stream from the server: a transcode has only the
/// tracks the server put in it (`STRM-7`).
pub fn track_change_reloads(method: PlayMethod) -> bool {
    method == PlayMethod::Transcode
}

/// Where a seek key aims: from the target of an earlier key that has not landed, else from
/// the position (`STRM-5`).
pub fn seek_base(pending: Option<f64>, position: f64) -> f64 {
    pending.unwrap_or(position)
}

/// A seek in a quick burst of keys jumps to keyframes (`STRM-5`).
pub fn seek_mode(since_last_seek: Option<Duration>) -> &'static str {
    if since_last_seek.is_some_and(|d| d < SEEK_BURST) {
        "absolute+keyframes"
    } else {
        "absolute"
    }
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

/// The `JELLYBEAN_TIMING` test hook (`STRM-1`): `timing <event> <ms since Play>` on stderr.
struct Timing {
    on: bool,
    t0: Cell<Instant>,
    frame: Cell<bool>,
}

impl Timing {
    fn new() -> Self {
        Self {
            on: std::env::var_os("JELLYBEAN_TIMING").is_some_and(|v| !v.is_empty()),
            t0: Cell::new(Instant::now()),
            frame: Cell::new(false),
        }
    }

    fn restart(&self) {
        self.t0.set(Instant::now());
        self.frame.set(false);
    }

    fn mark(&self, what: &str) {
        if self.on {
            eprintln!("timing {what} {}", self.t0.get().elapsed().as_millis());
        }
    }

    fn first(&self, what: &str) {
        if !self.frame.replace(true) {
            self.mark(what);
        }
    }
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
    finder_note: RefCell<Option<gtk::Label>>,
    /// The account's rights (`PLAY-14`), known once `GET /Users/Me` answers.
    account: Cell<Option<crate::jellyfin::Account>>,
    /// The language of the subtitle finder (`PLAY-15`).
    finder_language: RefCell<String>,
    /// Where the server keeps a download (`PLAY-17`).
    save_note: RefCell<Option<&'static str>>,
    /// Counts finder screens, so an answer for a closed one is dropped.
    finder_gen: Cell<u32>,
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
    /// Subtitle files still to add, one at a time: mpv numbers a track when its `sub-add`
    /// finishes, so parallel adds can swap the ids (found against a real Jellyfin).
    pending_subs: RefCell<std::collections::VecDeque<String>>,
    ended: Cell<bool>,
    closed: Cell<bool>,
    inhibit: Cell<u32>,
    screensaver: crate::screensaver::ScreenSaver,
    last_report: Cell<Instant>,
    timing: Timing,
    busy: gtk::Box,
    busy_label: gtk::Label,
    spinner: gtk::Spinner,
    wait: Cell<Wait>,
    waiting_since: Cell<Option<Instant>>,
    seeking_since: Cell<Option<Instant>>,
    seek_target: Cell<Option<f64>>,
    last_seek: Cell<Option<Instant>>,
    seek_report_due: Cell<Option<Instant>>,
    retries: Cell<u32>,
    retry_from: Cell<f64>,
    handled: Cell<bool>,
    transcoding: Cell<bool>,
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
    let spinner = gtk::Spinner::builder().spinning(true).build();
    let busy_label = gtk::Label::new(None);
    let busy = gtk::Box::builder()
        .spacing(14)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .can_target(false)
        .css_classes(["player-overlay", "player-note"])
        .build();
    busy.append(&spinner);
    busy.append(&busy_label);
    layers.add_overlay(&busy);

    let options = mpv_options_with(&|k| std::env::var(k).ok());
    let options: Vec<(&str, &str)> = options
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let init_started = Instant::now();
    let mpv = match Mpv::new(&options) {
        Ok(m) => {
            if std::env::var_os("JELLYBEAN_TIMING").is_some_and(|v| !v.is_empty()) {
                eprintln!("timing mpv-init {}", init_started.elapsed().as_millis());
            }
            m
        }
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
        finder_note: RefCell::new(None),
        account: Cell::new(None),
        finder_language: RefCell::new(String::new()),
        save_note: RefCell::new(None),
        finder_gen: Cell::new(0),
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
        pending_subs: RefCell::new(Default::default()),
        ended: Cell::new(false),
        closed: Cell::new(false),
        inhibit: Cell::new(0),
        screensaver: crate::screensaver::ScreenSaver::new(),
        last_report: Cell::new(Instant::now()),
        timing: Timing::new(),
        busy,
        busy_label,
        spinner,
        wait: Cell::new(Wait::default()),
        waiting_since: Cell::new(None),
        seeking_since: Cell::new(None),
        seek_target: Cell::new(None),
        last_seek: Cell::new(None),
        seek_report_due: Cell::new(None),
        retries: Cell::new(0),
        retry_from: Cell::new(0.0),
        handled: Cell::new(false),
        transcoding: Cell::new(false),
        audio: Cell::new(None),
        subtitle: Cell::new(None),
        on_close: RefCell::new(Some(Box::new(on_close))),
        nav: nav.clone(),
        server: server.clone(),
    });
    for name in [
        "time-pos",
        "duration",
        "pause",
        "track-list/count",
        "paused-for-cache",
        "cache-buffering-state",
    ] {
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
    player.update_wait();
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
            player.learn_account().await;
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
        self.start_with(start_seconds, false).await;
    }

    /// Asks the server how to play, then loads it. `keep_tracks` keeps the audio and
    /// subtitle choice (a retry, a track change) instead of taking the server's.
    async fn start_with(self: &Rc<Self>, start_seconds: f64, keep_tracks: bool) {
        let Some(session) = self.server.session.clone() else {
            return;
        };
        self.timing.restart();
        self.handled.set(false);
        self.seek_target.set(None);
        self.seeking_since.set(None);
        self.set_wait(|w| {
            w.frame_ready = false;
            w.paused_for_cache = false;
            w.cache_percent = None;
        });
        self.update_wait();
        let client = &self.nav.shared.client;
        let item_id = self.item.borrow().id.clone();
        let mut req = PlaybackRequest {
            start_ticks: (start_seconds * TICKS) as i64,
            max_bitrate: max_bitrate_bps(crate::settings::live().max_bitrate_mbps),
            audio: keep_tracks.then(|| self.audio.get()).flatten(),
            subtitle: keep_tracks.then(|| self.subtitle.get()),
            transcode: keep_tracks && self.transcoding.get(),
        };
        let mut result = self.ask(&session, &item_id, &req).await;
        if let Ok(info) = &result
            && info.method == PlayMethod::Transcode
            && !req.transcode
        {
            // A bitmap subtitle cannot be switched on inside a transcode: ask again so the
            // server burns it into the picture (`STRM-8`).
            let (audio, subtitle) = if keep_tracks {
                (self.audio.get(), self.subtitle.get())
            } else {
                tracks::first_choice(info)
            };
            let bitmap = subtitle
                .and_then(|i| info.streams.iter().find(|s| s.index == i))
                .is_some_and(|s| is_bitmap_subtitle(&s.codec));
            if bitmap {
                req.transcode = true;
                req.audio = audio;
                req.subtitle = Some(subtitle);
                result = self.ask(&session, &item_id, &req).await;
            }
        }
        match result {
            Ok(info) => {
                self.timing.mark("info");
                let header = client.auth_header(Some(&session.token));
                if !keep_tracks {
                    let (audio, subtitle) = tracks::first_choice(&info);
                    self.audio.set(audio);
                    self.subtitle.set(subtitle);
                }
                self.transcoding.set(info.method == PlayMethod::Transcode);
                let loaded = self.load(&info, &header, start_seconds);
                *self.info.borrow_mut() = Some(info);
                if let Err(e) = loaded {
                    self.fail(&e);
                }
            }
            Err(Error::Unauthorized) => screens::session_ended(&self.nav, &self.server),
            Err(e) => {
                let reason = e.describe(&self.server.name);
                if self.wait.get().reconnecting {
                    self.lost();
                } else {
                    self.fail(&reason);
                }
            }
        }
    }

    fn load(&self, info: &PlayInfo, header: &str, start_seconds: f64) -> Result<(), String> {
        let mpv = self.mpv.borrow();
        set_auth_header(&mpv, header)?;
        let mut opts = Vec::new();
        if start_seconds > 0.0 {
            opts.push(format!("start={start_seconds:.3}"));
        }
        if self.paused.get() {
            opts.push("pause=yes".to_owned());
        }
        self.timing.mark("loadfile");
        mpv.command_async(
            LOAD,
            &["loadfile", &info.url, "replace", "-1", &opts.join(",")],
        )
    }

    async fn ask(
        &self,
        session: &crate::accounts::Session,
        item_id: &str,
        req: &PlaybackRequest,
    ) -> Result<PlayInfo, Error> {
        self.nav
            .shared
            .client
            .playback_info_for(
                &self.server.address,
                &session.token,
                &session.user_id,
                item_id,
                req,
            )
            .await
    }

    fn set_wait(&self, f: impl FnOnce(&mut Wait)) {
        let mut w = self.wait.get();
        f(&mut w);
        self.wait.set(w);
    }

    /// Shows or hides the spinner and its line (`STRM-2`), and times how long the wait has
    /// gone on (`STRM-4`).
    fn update_wait(&self) {
        let mut w = self.wait.get();
        w.seeking_for = self.seeking_since.get().map(|t| t.elapsed());
        w.failed = self.error.borrow().is_some();
        match wait_line(&w) {
            Some(line) => {
                if self.busy_label.label() != line {
                    self.timing.mark(&format!("line:{line}"));
                }
                self.busy_label.set_label(&line);
                self.busy.set_visible(true);
                self.spinner.set_spinning(true);
                if w.reconnecting {
                    self.waiting_since.set(None);
                } else if self.waiting_since.get().is_none() {
                    self.waiting_since.set(Some(Instant::now()));
                }
            }
            None => {
                self.busy.set_visible(false);
                self.spinner.set_spinning(false);
                self.waiting_since.set(None);
            }
        }
    }

    /// libmpv failed with `code` (`STRM-4`): a network failure after the video started is
    /// retried; the rest goes to the error screen (`PLAY-10`).
    fn trouble(self: &Rc<Self>, code: i32) {
        if self.handled.replace(true) {
            return;
        }
        if worth_retrying(code) && (self.started.get() || self.wait.get().reconnecting) {
            self.lost();
        } else {
            self.fail(&mpv_failure_reason(code));
        }
    }

    /// The connection is gone: tell the server, wait, and ask again from where the video
    /// was, up to `RETRIES` times; then the error screen (`STRM-4`).
    fn lost(self: &Rc<Self>) {
        let tried = self.retries.get();
        if tried >= RETRIES {
            self.fail(&format!("The connection to {} was lost", self.server.name));
            return;
        }
        self.timing.mark("lost");
        self.retries.set(tried + 1);
        let from = seek_base(self.seek_target.get(), self.position.get());
        self.retry_from.set(from);
        if self.started.replace(false)
            && let Some(report) = self.report_for(false, from)
        {
            self.send_stopped(report, None);
        }
        let _ = self.mpv.borrow().command_async(0, &["stop"]);
        *self.info.borrow_mut() = None;
        self.update_inhibit();
        self.set_wait(|w| {
            w.reconnecting = true;
            w.frame_ready = false;
        });
        self.update_wait();
        let me = self.clone();
        self.nav.spawn_on_top(async move {
            glib::timeout_future(RETRY_DELAY).await;
            if me.closed.get() || me.error.borrow().is_some() {
                return;
            }
            me.start_with(from, true).await;
        });
    }

    /// A track change in a transcode: the server makes a new stream with the chosen audio
    /// and subtitles, from where the video is (`STRM-7`).
    fn reload(self: &Rc<Self>) {
        let from = seek_base(self.seek_target.get(), self.position.get());
        if self.started.replace(false)
            && let Some(report) = self.report_for(false, from)
        {
            self.send_stopped(report, None);
        }
        self.update_inhibit();
        *self.info.borrow_mut() = None;
        self.set_wait(|w| w.reloading = true);
        let me = self.clone();
        self.nav.spawn_on_top(async move {
            me.start_with(from, true).await;
        });
    }

    /// The error screen (`PLAY-10`). The server hears that playback failed when it had
    /// started, and a retry keeps the position.
    fn fail(self: &Rc<Self>, reason: &str) {
        if self.error.borrow().is_some() {
            return;
        }
        self.timing.mark("fail");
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
        self.set_wait(|w| w.reconnecting = false);
        self.update_wait();
    }

    fn retry(self: &Rc<Self>) {
        if let Some(b) = self.error.borrow_mut().take() {
            self.layers.remove_overlay(&b);
        }
        self.retries.set(0);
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
                    self.timing.mark("loaded");
                    self.started.set(true);
                    self.add_external_subtitles();
                    self.apply_tracks();
                    self.update_inhibit();
                    self.report(ReportKind::Start);
                }
                Event::PlaybackRestart => {
                    self.timing.mark("restart");
                    self.set_wait(|w| {
                        w.frame_ready = true;
                        w.reconnecting = false;
                        w.reloading = false;
                    });
                    self.seeking_since.set(None);
                    self.seek_target.set(None);
                    self.update_wait();
                }
                Event::Reply(LOAD, code) if code < 0 => self.trouble(code),
                Event::Reply(SUB_ADD, _) => self.add_next_subtitle(),
                Event::EndFile(EndReason::Eof)
                    if ended_early(self.position.get(), self.duration.get()) =>
                {
                    self.trouble(-13);
                }
                Event::EndFile(EndReason::Eof) => {
                    self.ended.set(true);
                    self.go(1, true);
                }
                Event::EndFile(EndReason::Error(code)) => self.trouble(code),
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
            if self.wait.get().frame_ready {
                self.timing.first("first-frame");
            }
            self.area.queue_render();
        }
    }

    fn property(&self, name: &str, value: Value) {
        match (name, value) {
            ("time-pos", Value::Double(v)) => {
                if self.seek_target.get().is_none() {
                    self.position.set(v);
                }
                if self.retries.get() > 0 && v > self.retry_from.get() + 5.0 {
                    self.retries.set(0);
                }
            }
            ("duration", Value::Double(v)) => self.duration.set(v),
            ("track-list/count", _) => {
                self.apply_tracks();
                return;
            }
            ("paused-for-cache", Value::Flag(on)) => {
                self.set_wait(|w| w.paused_for_cache = on);
                self.update_wait();
                return;
            }
            ("cache-buffering-state", Value::Int(p)) => {
                self.set_wait(|w| w.cache_percent = Some(p));
                self.update_wait();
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
        self.show_times();
    }

    fn show_times(&self) {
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
        {
            let info = self.info.borrow();
            let Some(info) = info.as_ref() else { return };
            *self.pending_subs.borrow_mut() =
                tracks::in_mpv_order(&info.streams, StreamKind::Subtitle)
                    .into_iter()
                    .filter_map(|s| s.external_url.clone())
                    .collect();
        }
        self.add_next_subtitle();
    }

    fn add_next_subtitle(&self) {
        let next = self.pending_subs.borrow_mut().pop_front();
        if let Some(url) = next {
            let _ = self
                .mpv
                .borrow()
                .command_async(SUB_ADD, &["sub-add", &url, "auto"]);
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
        let transcode = info.method == PlayMethod::Transcode;
        // A transcode holds the one audio track the server chose.
        if !transcode
            && let Some(id) = self
                .audio
                .get()
                .and_then(|i| tracks::mpv_id(&info.streams, StreamKind::Audio, i))
        {
            let _ = mpv.command_async(0, &["set", "aid", &id.to_string()]);
        }
        match self
            .subtitle
            .get()
            .and_then(|i| tracks::mpv_subtitle_id(info, i))
        {
            Some(id) => {
                let _ = mpv.command_async(0, &["set", "sid", &id.to_string()]);
            }
            // Off, or in a transcode burnt into the picture.
            None if self.subtitle.get().is_none() || transcode => {
                let _ = mpv.command_async(0, &["set", "sid", "no"]);
            }
            None => {}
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
        if self.account.get().is_none_or(|a| a.manages_subtitles) {
            let b = Self::choice_button("Find subtitles", false);
            let weak = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                if let Some(p) = weak.upgrade() {
                    p.open_finder();
                }
            });
            list.append(&b);
        }
        self.present(&list, focus);
    }

    /// Puts a list in the picker's place (`PLAY-6`, `PLAY-15`).
    fn present(&self, list: &gtk::Box, focus: Option<gtk::Button>) {
        if let Some(old) = self.picker.borrow_mut().take() {
            self.layers.remove_overlay(&old);
        }
        let max = (self.layers.height() * 8 / 10).max(200);
        let scroller = gtk::ScrolledWindow::builder()
            .child(list)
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

    async fn learn_account(self: &Rc<Self>) {
        let Some(s) = self.server.session.clone() else {
            return;
        };
        if let Ok(a) = self
            .nav
            .shared
            .client
            .account(&self.server.address, &s.token)
            .await
        {
            self.account.set(Some(a));
        }
    }

    /// `Find subtitles` (`PLAY-14`, `PLAY-15`, `PLAY-17`).
    fn open_finder(self: &Rc<Self>) {
        let wanted = crate::settings::track_prefs().subtitle_language;
        *self.finder_language.borrow_mut() = tracks::search_language(&wanted);
        *self.save_note.borrow_mut() = None;
        self.finder_gen.set(self.finder_gen.get() + 1);
        let gen_ = self.finder_gen.get();
        if self.account.get().is_some_and(|a| a.is_admin)
            && let Some(s) = self.server.session.clone()
        {
            let me = self.clone();
            glib::spawn_future_local(async move {
                let client = &me.nav.shared.client;
                let Ok(folders) = client.virtual_folders(&me.server.address, &s.token).await else {
                    return;
                };
                let path = me.info.borrow().as_ref().map(|i| i.path.clone());
                let note = path
                    .and_then(|p| crate::jellyfin::save_with_media(&folders, &p))
                    .and_then(|on| tracks::save_note(Some(on)));
                if me.finder_gen.get() == gen_ && note.is_some() {
                    *me.save_note.borrow_mut() = note;
                    me.refresh_finder_note();
                }
            });
        }
        self.search_subtitles();
    }

    fn refresh_finder_note(self: &Rc<Self>) {
        if let Some(l) = self.finder_note.borrow().as_ref() {
            l.set_label(self.save_note.borrow().unwrap_or_default());
            l.set_visible(self.save_note.borrow().is_some());
        }
    }

    fn search_subtitles(self: &Rc<Self>) {
        self.show_finder(Finder::Line("Searching..."));
        let gen_ = self.finder_gen.get();
        let me = self.clone();
        glib::spawn_future_local(async move {
            let Some(s) = me.server.session.clone() else {
                return;
            };
            let language = me.finder_language.borrow().clone();
            let item_id = me.item.borrow().id.clone();
            let found = me
                .nav
                .shared
                .client
                .search_subtitles(&me.server.address, &s.token, &item_id, &language)
                .await;
            if me.finder_gen.get() != gen_ {
                return;
            }
            let name = tracks::language_name(&language);
            match found {
                Ok(list) if list.is_empty() => me.show_finder(Finder::Message(format!(
                    "No subtitles found for {name}. If the server has no subtitle provider, it answers the same; an administrator adds one in the server's plugins."
                ))),
                Ok(list) => me.show_finder(Finder::Results(list)),
                Err(Error::Unauthorized) => screens::session_ended(&me.nav, &me.server),
                Err(Error::Status(403)) => me.show_finder(Finder::Message(
                    "This account may not search for subtitles".into(),
                )),
                Err(e) => me.show_finder(Finder::Message(format!(
                    "Can't search for subtitles: {}",
                    e.describe(&me.server.name)
                ))),
            }
        });
    }

    fn show_finder(self: &Rc<Self>, view: Finder) {
        let list = gtk::Box::new(gtk::Orientation::Vertical, 8);
        list.append(
            &gtk::Label::builder()
                .label("Find subtitles")
                .halign(gtk::Align::Start)
                .css_classes(["heading", "dim-label"])
                .build(),
        );
        let note = gtk::Label::builder()
            .halign(gtk::Align::Start)
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(60)
            .css_classes(["dim-label"])
            .label(self.save_note.borrow().unwrap_or_default())
            .visible(self.save_note.borrow().is_some())
            .build();
        list.append(&note);
        *self.finder_note.borrow_mut() = Some(note);
        let mut focus: Option<gtk::Button> = None;
        let language = Self::choice_button(
            &format!(
                "Language: {}",
                tracks::language_name(&self.finder_language.borrow())
            ),
            false,
        );
        language.set_sensitive(!matches!(view, Finder::Downloading));
        let weak = Rc::downgrade(self);
        language.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                let next = tracks::next_search_language(&p.finder_language.borrow());
                *p.finder_language.borrow_mut() = next;
                p.finder_gen.set(p.finder_gen.get() + 1);
                p.search_subtitles();
            }
        });
        list.append(&language);
        match view {
            Finder::Line(text) => list.append(&Self::finder_text(text)),
            Finder::Downloading => list.append(&Self::finder_text("Downloading...")),
            Finder::Message(text) => {
                list.append(&Self::finder_text(&text));
                let back = Self::choice_button("Back", false);
                let weak = Rc::downgrade(self);
                back.connect_clicked(move |_| {
                    if let Some(p) = weak.upgrade() {
                        p.close_picker();
                    }
                });
                list.append(&back);
                focus = Some(back);
            }
            Finder::Results(results) => {
                for r in results {
                    let b = Self::choice_button(&tracks::remote_label(&r), false);
                    let weak = Rc::downgrade(self);
                    b.connect_clicked(move |_| {
                        if let Some(p) = weak.upgrade() {
                            p.download_subtitle(r.clone());
                        }
                    });
                    if focus.is_none() {
                        focus = Some(b.clone());
                    }
                    list.append(&b);
                }
            }
        }
        self.present(&list, focus.or(Some(language)));
    }

    fn finder_text(text: &str) -> gtk::Label {
        gtk::Label::builder()
            .label(text)
            .halign(gtk::Align::Start)
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(60)
            .build()
    }

    /// Downloads one result, waits for the server to list the new file, and plays with it
    /// (`PLAY-16`).
    fn download_subtitle(self: &Rc<Self>, sub: crate::jellyfin::RemoteSubtitle) {
        self.show_finder(Finder::Downloading);
        let gen_ = self.finder_gen.get();
        let me = self.clone();
        glib::spawn_future_local(async move {
            let Some(s) = me.server.session.clone() else {
                return;
            };
            let item_id = me.item.borrow().id.clone();
            let before = me
                .info
                .borrow()
                .as_ref()
                .map(|i| i.streams.clone())
                .unwrap_or_default();
            let done = me
                .nav
                .shared
                .client
                .download_subtitle(&me.server.address, &s.token, &item_id, &sub.id)
                .await;
            match done {
                Ok(()) => {}
                Err(Error::Unauthorized) => {
                    screens::session_ended(&me.nav, &me.server);
                    return;
                }
                Err(e) => {
                    if me.finder_gen.get() == gen_ {
                        me.show_finder(Finder::Message(format!(
                            "Can't download the subtitles: {}",
                            e.describe(&me.server.name)
                        )));
                    }
                    return;
                }
            }
            for attempt in 0..LISTING_ASKS {
                if attempt > 0 {
                    glib::timeout_future(LISTING_WAIT).await;
                }
                if me.finder_gen.get() != gen_ || me.closed.get() {
                    return;
                }
                let req = PlaybackRequest {
                    max_bitrate: max_bitrate_bps(crate::settings::live().max_bitrate_mbps),
                    transcode: me.transcoding.get(),
                    ..PlaybackRequest::default()
                };
                let Ok(info) = me.ask(&s, &item_id, &req).await else {
                    continue;
                };
                if let Some(index) = tracks::new_subtitle(&before, &info.streams, &sub.language) {
                    me.close_picker();
                    me.subtitle.set(Some(index));
                    me.reload();
                    return;
                }
            }
            if me.finder_gen.get() == gen_ {
                me.show_finder(Finder::Message(
                    "The server saved the subtitles but has not listed them yet; pick them from the list in a moment".into(),
                ));
            }
        });
    }

    fn close_picker(&self) {
        self.finder_gen.set(self.finder_gen.get() + 1);
        if let Some(p) = self.picker.borrow_mut().take() {
            self.layers.remove_overlay(&p);
        }
    }

    /// A track was picked: it plays at once, the server hears, the list closes.
    fn chosen(self: &Rc<Self>) {
        self.close_picker();
        let reloads = self
            .info
            .borrow()
            .as_ref()
            .is_some_and(|i| track_change_reloads(i.method));
        if reloads {
            self.reload();
        } else {
            self.apply_tracks();
            self.report(ReportKind::Progress);
        }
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

    fn tick(self: &Rc<Self>) {
        if self.started.get() && progress_due(self.last_report.get().elapsed()) {
            self.report(ReportKind::Progress);
        }
        if self
            .seek_report_due
            .get()
            .is_some_and(|t| Instant::now() >= t)
        {
            self.seek_report_due.set(None);
            self.report(ReportKind::Progress);
        }
        if self
            .last_seek
            .get()
            .is_some_and(|t| t.elapsed() > Duration::from_secs(10))
        {
            self.seek_target.set(None);
        }
        self.update_wait();
        if stalled(self.waiting_since.get().map(|t| t.elapsed())) {
            self.waiting_since.set(None);
            self.handled.set(true);
            self.lost();
        }
    }

    /// Asks the session not to idle while the video runs (`PLAY-9`).
    fn update_inhibit(&self) {
        let want = should_inhibit(self.started.get(), self.paused.get(), self.closed.get());
        self.screensaver.set(want);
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
        self.retries.set(0);
        self.transcoding.set(false);
        self.set_wait(|w| *w = Wait::default());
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
                let base = seek_base(self.seek_target.get(), self.position.get());
                let target = seek_target(base, delta, self.duration.get());
                let mode = seek_mode(self.last_seek.get().map(|t| t.elapsed()));
                let _ = self
                    .mpv
                    .borrow()
                    .command_async(0, &["seek", &format!("{target:.3}"), mode]);
                let now = Instant::now();
                self.seek_target.set(Some(target));
                self.last_seek.set(Some(now));
                self.seeking_since.set(Some(now));
                self.seek_report_due.set(Some(now + SEEK_BURST));
                self.position.set(target);
                self.show_times();
                self.show_overlay();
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

#[cfg(test)]
mod streaming_tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn the_line_over_the_video_follows_what_the_player_waits_for() {
        let ready = Wait {
            frame_ready: true,
            ..Wait::default()
        };
        assert_eq!(wait_line(&Wait::default()).as_deref(), Some("Starting…"));
        assert_eq!(
            wait_line(&Wait {
                reloading: true,
                ..Wait::default()
            })
            .as_deref(),
            Some("Buffering"),
            "a new stream for a track change"
        );
        assert_eq!(wait_line(&ready), None, "playing shows nothing");
        let dry = Wait {
            paused_for_cache: true,
            ..ready
        };
        assert_eq!(wait_line(&dry).as_deref(), Some("Buffering"));
        assert_eq!(
            wait_line(&Wait {
                cache_percent: Some(40),
                ..dry
            })
            .as_deref(),
            Some("Buffering 40%")
        );
        assert_eq!(
            wait_line(&Wait {
                reconnecting: true,
                ..ready
            })
            .as_deref(),
            Some("Reconnecting…")
        );
        assert_eq!(
            wait_line(&Wait {
                seeking_for: Some(ms(100)),
                ..ready
            }),
            None,
            "a seek that lands at once flashes nothing"
        );
        assert_eq!(
            wait_line(&Wait {
                seeking_for: Some(ms(400)),
                ..ready
            })
            .as_deref(),
            Some("Buffering")
        );
        assert_eq!(
            wait_line(&Wait {
                failed: true,
                ..Wait::default()
            }),
            None,
            "the error screen speaks for itself"
        );
    }

    #[test]
    fn a_user_pause_is_not_a_wait() {
        let paused = Wait {
            frame_ready: true,
            ..Wait::default()
        };
        assert_eq!(wait_line(&paused), None);
    }

    #[test]
    fn twenty_seconds_without_data_is_a_lost_connection() {
        assert!(!stalled(None));
        assert!(!stalled(Some(Duration::from_secs(19))));
        assert!(stalled(Some(STALL_LIMIT)));
    }

    #[test]
    fn only_the_networks_failures_are_retried() {
        assert!(worth_retrying(-13), "loading failed");
        assert!(worth_retrying(-18));
        for code in [-14, -15, -16, -17] {
            assert!(!worth_retrying(code), "{code}");
        }
        assert_eq!((RETRIES, RETRY_DELAY), (3, Duration::from_secs(2)));
    }

    #[test]
    fn a_file_that_ends_far_from_its_length_was_cut_off() {
        assert!(ended_early(60.0, 3600.0));
        assert!(
            !ended_early(3590.0, 3600.0),
            "the credits end a little early"
        );
        assert!(!ended_early(3570.0, 3600.0), "30 s counts as the end");
        assert!(ended_early(3569.0, 3600.0));
        assert!(!ended_early(5.0, 0.0), "no length known, no judgement");
    }

    #[test]
    fn the_network_options_are_set() {
        let o = mpv_options();
        let get = |k: &str| o.iter().find(|(n, _)| *n == k).map(|(_, v)| *v);
        assert_eq!(get("network-timeout"), Some("10"));
        let lavf = get("stream-lavf-o").unwrap();
        for part in [
            "reconnect=1",
            "reconnect_streamed=1",
            "reconnect_on_network_error=1",
            "reconnect_delay_max=4",
        ] {
            assert!(lavf.contains(part), "{part}");
        }
    }

    #[test]
    fn the_cache_options_are_set() {
        let o = mpv_options();
        let get = |k: &str| o.iter().find(|(n, _)| *n == k).map(|(_, v)| *v);
        assert_eq!(get("demuxer-readahead-secs"), Some("30"));
        assert_eq!(get("demuxer-max-bytes"), Some("150MiB"));
        assert_eq!(get("video-sync"), Some("audio"));
        assert_eq!(get("hwdec"), Some("vaapi,vaapi-copy"), "PLAY-3 stays");
    }

    #[test]
    fn a_test_can_add_mpv_options_from_the_environment() {
        let o = mpv_options_with(&|k| {
            (k == "JELLYBEAN_MPV_OPTS").then(|| "cache-secs=5; demuxer-readahead-secs = 2".into())
        });
        assert!(o.contains(&("cache-secs".into(), "5".into())));
        assert_eq!(
            o.last(),
            Some(&("demuxer-readahead-secs".into(), "2".into())),
            "added last, so it wins"
        );
    }

    #[test]
    fn the_cap_is_sent_in_bits_per_second_and_zero_is_none() {
        assert_eq!(max_bitrate_bps(0), None);
        assert_eq!(max_bitrate_bps(8), Some(8_000_000));
        assert_eq!(max_bitrate_bps(1000), Some(1_000_000_000));
    }

    #[test]
    fn seeks_add_up_from_the_target_not_from_the_position() {
        // Three presses of seek-forward from 100 s, before libmpv reports anything new.
        let mut pending = None;
        for _ in 0..3 {
            let base = seek_base(pending, 100.0);
            pending = Some(seek_target(base, SEEK_SECONDS, 600.0));
        }
        assert_eq!(pending, Some(130.0));
        assert_eq!(seek_base(None, 100.0), 100.0);
        let mut pending = Some(5.0);
        let base = seek_base(pending, 100.0);
        pending = Some(seek_target(base, -SEEK_SECONDS, 600.0));
        assert_eq!(pending, Some(0.0), "clamped at the start");
    }

    #[test]
    fn keys_in_a_quick_burst_jump_by_keyframes() {
        assert_eq!(seek_mode(None), "absolute");
        assert_eq!(seek_mode(Some(ms(100))), "absolute+keyframes");
        assert_eq!(seek_mode(Some(ms(499))), "absolute+keyframes");
        assert_eq!(seek_mode(Some(ms(500))), "absolute");
    }

    #[test]
    fn a_track_change_reloads_only_for_a_transcode() {
        assert!(track_change_reloads(PlayMethod::Transcode));
        assert!(!track_change_reloads(PlayMethod::DirectPlay));
        assert!(!track_change_reloads(PlayMethod::DirectStream));
    }
}
