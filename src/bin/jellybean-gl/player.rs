//! Playback (`GL-11`, `GL-17`, `GL-43` to `GL-45`): libmpv draws into the window's own
//! framebuffer through its OpenGL render API, and the renderer draws the overlay over the same
//! frame. Tracks, the finder and restarts live here; the lists are in `picker.rs`.

use crate::app::{SIDE, Srv, fmt_time};
use crate::gfx::{Gfx, Rect};
use crate::input::Action;
use crate::listcard;
use crate::picker::{Finder, Pick, Picker, nothing_found, search_failure};
use crate::playinfo;
use crate::text::Text;
use crate::theme::*;
use gtk::glib;
use jellybean::jellyfin::{
    Account, Error, Item, PlayInfo, PlayMethod, PlaybackRequest, Report, ReportKind, StreamKind,
};
use jellybean::mpv::{EndReason, Event, Mpv, Value};
use jellybean::tracks;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::os::raw::{c_char, c_void};
use std::rc::Rc;
use std::time::{Duration, Instant};

const PROGRESS_EVERY: Duration = Duration::from_secs(10);
const SUB_ADD: u64 = 7;
const LISTING_ASKS: u32 = 10;
const LISTING_WAIT: Duration = Duration::from_secs(1);
const NOTE_FOR: Duration = Duration::from_secs(2);

pub type ProcAddress = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;

/// What the network tasks of the player leave for the main loop.
#[derive(Default)]
struct Net {
    account: Option<Account>,
    search: Option<(u32, Finder)>,
    note: Option<(u32, Option<&'static str>)>,
    download: Option<(u32, Result<i64, String>)>,
    reloaded: Option<Result<PlayInfo, String>>,
}

pub struct Player {
    pub item: Item,
    mpv: Option<Mpv>,
    rendering: bool,
    pos: f64,
    dur: f64,
    paused: bool,
    pub error: Option<String>,
    shown_until: Instant,
    pub frames: u64,
    meta: Option<Meta>,
    pub hwdec: String,
    loaded: bool,
    start_reported: bool,
    next_progress: Instant,
    pause_changed: bool,
    srv: Option<Rc<Srv>>,
    info: Option<PlayInfo>,
    audio: Option<i64>,
    subtitle: Option<i64>,
    pending_subs: VecDeque<String>,
    pub picker: Option<Picker>,
    net: Rc<RefCell<Net>>,
    gen_: Rc<Cell<u32>>,
    reloading: bool,
    outbox: Vec<(ReportKind, Report)>,
    /// `Some(1)` or `Some(-1)`: the app is to play the next or previous episode (`GL-45`).
    pub want_step: Option<i64>,
    /// The file ended on its own.
    pub eof: bool,
    pub note: Option<(String, Instant)>,
}

/// What the reports to the server carry (`GL-17`).
struct Meta {
    item_id: String,
    media_source_id: String,
    play_session_id: String,
    method: PlayMethod,
}

impl Meta {
    fn of(info: &PlayInfo) -> Self {
        Self {
            item_id: info.item_id.clone(),
            media_source_id: info.media_source_id.clone(),
            play_session_id: info.play_session_id.clone(),
            method: info.method,
        }
    }
}

impl Player {
    fn blank(item: Item) -> Self {
        Self {
            item,
            mpv: None,
            rendering: false,
            pos: 0.0,
            dur: 0.0,
            paused: false,
            error: None,
            shown_until: Instant::now() + Duration::from_secs(4),
            frames: 0,
            meta: None,
            hwdec: String::new(),
            loaded: false,
            start_reported: false,
            next_progress: Instant::now(),
            pause_changed: false,
            srv: None,
            info: None,
            audio: None,
            subtitle: None,
            pending_subs: VecDeque::new(),
            picker: None,
            net: Rc::default(),
            gen_: Rc::default(),
            reloading: false,
            outbox: Vec::new(),
            want_step: None,
            eof: false,
            note: None,
        }
    }

    pub fn pending(item: Item) -> Self {
        Self::blank(item)
    }

    /// Starts libmpv and its render context. The GL context must be current.
    pub fn start(
        info: &PlayInfo,
        header: &str,
        start: f64,
        proc_address: ProcAddress,
        wl_display: *mut c_void,
    ) -> Result<Self, String> {
        let opts = jellybean::mpv::mpv_options_with(&|k| std::env::var(k).ok());
        let refs: Vec<(&str, &str)> = opts.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let mut mpv = Mpv::new(&refs)?;
        mpv.create_render_with(proc_address, wl_display)?;
        mpv.set_string_list("http-header-fields", &[&format!("Authorization: {header}")])?;
        mpv.observe("time-pos", 1);
        mpv.observe("duration", 2);
        mpv.observe("pause", 3);
        mpv.observe("hwdec-current", 4);
        mpv.observe("seeking", 5);
        let mut args = vec!["loadfile", info.url.as_str()];
        let start_opt;
        if start > 1.0 {
            start_opt = format!("start={start:.1}");
            args.extend(["replace", "-1", &start_opt]);
        }
        mpv.command(&args)?;
        let (audio, subtitle) =
            tracks::first_choice_with(info, &crate::screens::settings::track_prefs());
        let mut p = Self::blank(Item::default());
        p.mpv = Some(mpv);
        p.rendering = true;
        p.pos = start;
        p.meta = Some(Meta::of(info));
        p.info = Some(info.clone());
        p.audio = audio;
        p.subtitle = subtitle;
        p.next_progress = Instant::now() + PROGRESS_EVERY;
        Ok(p)
    }

    /// Joins the player to the server it plays from, and asks what the account may do (`PLAY-14`).
    pub fn attach(&mut self, srv: Rc<Srv>, note: Option<(String, Instant)>) {
        self.note = note;
        let net = self.net.clone();
        let s = srv.clone();
        glib::MainContext::default().spawn_local(async move {
            if let Ok(a) = s.client.account(&s.address, &s.token).await {
                net.borrow_mut().account = Some(a);
            }
        });
        self.srv = Some(srv);
    }

    pub fn has_video(&self) -> bool {
        self.rendering
    }

    /// True when the player should close.
    pub fn act(&mut self, a: Action) -> bool {
        self.shown_until = Instant::now() + Duration::from_secs(4);
        if let Some(p) = &mut self.picker {
            let pick = p.act(a);
            self.apply_pick(pick);
            return false;
        }
        match a {
            Action::Back => return true,
            Action::PlayPause | Action::Accept => {
                if let Some(m) = &self.mpv {
                    let _ = m.command(&["cycle", "pause"]);
                }
            }
            Action::SeekBack | Action::Move(crate::nav::Dir::Left) => self.seek(-10.0),
            Action::SeekForward | Action::Move(crate::nav::Dir::Right) => self.seek(10.0),
            Action::Options => self.open_picker(),
            Action::Next => self.want_step = Some(1),
            Action::Previous => self.want_step = Some(-1),
            _ => {}
        }
        false
    }

    fn seek(&self, by: f64) {
        if let Some(m) = &self.mpv {
            let _ = m.command(&["seek", &by.to_string(), "relative"]);
        }
    }

    fn can_find(&self) -> bool {
        self.net
            .borrow()
            .account
            .is_none_or(|a| a.manages_subtitles)
    }

    fn open_picker(&mut self) {
        let Some(info) = &self.info else { return };
        if self.error.is_some() || self.reloading {
            return;
        }
        self.picker = Some(Picker::tracks(
            info,
            self.audio,
            self.subtitle,
            self.can_find(),
        ));
    }

    fn close_picker(&mut self) {
        self.picker = None;
        self.gen_.set(self.gen_.get() + 1);
    }

    fn apply_pick(&mut self, pick: Pick) {
        match pick {
            Pick::None => {}
            Pick::Close => self.close_picker(),
            Pick::Audio(i) => {
                self.audio = Some(i);
                self.chosen();
            }
            Pick::Subtitle(s) => {
                self.subtitle = s;
                self.chosen();
            }
            Pick::OpenFinder => self.open_finder(),
            Pick::NextLanguage => {
                if let Some(p) = &mut self.picker {
                    p.language = tracks::next_search_language(&p.language);
                }
                self.gen_.set(self.gen_.get() + 1);
                self.search();
            }
            Pick::Download(i) => self.download(i),
        }
    }

    /// A track was picked: it plays at once, or from a new stream in a transcode (`STRM-7`).
    fn chosen(&mut self) {
        self.close_picker();
        if self
            .info
            .as_ref()
            .is_some_and(|i| i.method == PlayMethod::Transcode)
        {
            self.reload();
        } else {
            self.apply_tracks();
            self.pause_changed = true;
        }
    }

    fn open_finder(&mut self) {
        let wanted = crate::screens::settings::track_prefs().subtitle_language;
        let language = tracks::search_language(&wanted);
        self.gen_.set(self.gen_.get() + 1);
        if let Some(p) = &mut self.picker {
            p.language = language;
            p.save_note = None;
        }
        let admin = self.net.borrow().account.is_some_and(|a| a.is_admin);
        if admin && let (Some(srv), Some(info)) = (self.srv.clone(), self.info.clone()) {
            let (net, gen_, mine) = (self.net.clone(), self.gen_.clone(), self.gen_.get());
            glib::MainContext::default().spawn_local(async move {
                let Ok(folders) = srv.client.virtual_folders(&srv.address, &srv.token).await else {
                    return;
                };
                let note = jellybean::jellyfin::save_with_media(&folders, &info.path)
                    .and_then(|on| tracks::save_note(Some(on)));
                if gen_.get() == mine && note.is_some() {
                    net.borrow_mut().note = Some((mine, note));
                }
            });
        }
        self.search();
    }

    fn search(&mut self) {
        let Some(srv) = self.srv.clone() else { return };
        let Some(p) = &mut self.picker else { return };
        p.set_finder(Finder::Searching);
        let language = p.language.clone();
        let (net, mine, id) = (self.net.clone(), self.gen_.get(), self.item.id.clone());
        glib::MainContext::default().spawn_local(async move {
            let r = srv
                .client
                .search_subtitles(&srv.address, &srv.token, &id, &language)
                .await;
            let state = match r {
                Ok(list) if list.is_empty() => Finder::Message(nothing_found(&language)),
                Ok(list) => Finder::Results(list),
                Err(Error::Status(403)) => Finder::Message(search_failure(Some(403), "")),
                Err(e) => Finder::Message(search_failure(None, &e.describe(&srv.name))),
            };
            net.borrow_mut().search = Some((mine, state));
        });
    }

    /// `accept` on a result (`PLAY-16`): download, then ask once a second for the new file.
    fn download(&mut self, i: usize) {
        let Some(srv) = self.srv.clone() else { return };
        let Some(p) = &mut self.picker else { return };
        let Some(Finder::Results(list)) = &p.finder else {
            return;
        };
        let Some(sub) = list.get(i).cloned() else {
            return;
        };
        p.set_finder(Finder::Downloading);
        let before = self
            .info
            .as_ref()
            .map(|i| i.streams.clone())
            .unwrap_or_default();
        let (net, gen_, mine) = (self.net.clone(), self.gen_.clone(), self.gen_.get());
        let (id, transcode) = (
            self.item.id.clone(),
            self.info
                .as_ref()
                .is_some_and(|i| i.method == PlayMethod::Transcode),
        );
        glib::MainContext::default().spawn_local(async move {
            let done = srv
                .client
                .download_subtitle(&srv.address, &srv.token, &id, &sub.id)
                .await;
            let fail = |m: String| net.borrow_mut().download = Some((mine, Err(m)));
            if let Err(e) = done {
                return fail(format!(
                    "Can't download the subtitles: {}",
                    e.describe(&srv.name)
                ));
            }
            for attempt in 0..LISTING_ASKS {
                if attempt > 0 {
                    glib::timeout_future(LISTING_WAIT).await;
                }
                if gen_.get() != mine {
                    return;
                }
                let req = PlaybackRequest {
                    transcode,
                    ..PlaybackRequest::default()
                };
                let Ok(info) = playinfo::ask(&srv, &id, req, true).await else {
                    continue;
                };
                if let Some(index) = tracks::new_subtitle(&before, &info.streams, &sub.language) {
                    net.borrow_mut().download = Some((mine, Ok(index)));
                    return;
                }
            }
            fail("The server saved the subtitles but has not listed them yet; pick them from the list in a moment".into());
        });
    }

    /// Plays again from where it is with the chosen tracks: the old session is reported
    /// stopped and the server is asked for a new one (`STRM-7`, `PLAY-16`).
    fn reload(&mut self) {
        let Some(srv) = self.srv.clone() else { return };
        if self.start_reported
            && let Some(r) = self.report()
        {
            self.outbox.push((ReportKind::Stopped, r));
        }
        self.start_reported = false;
        self.loaded = false;
        self.reloading = true;
        let req = PlaybackRequest {
            start_ticks: (self.pos * 1e7) as i64,
            audio: self.audio,
            subtitle: Some(self.subtitle),
            transcode: self
                .info
                .as_ref()
                .is_some_and(|i| i.method == PlayMethod::Transcode),
            ..PlaybackRequest::default()
        };
        let (net, id) = (self.net.clone(), self.item.id.clone());
        glib::MainContext::default().spawn_local(async move {
            let r = playinfo::ask(&srv, &id, req, true).await;
            net.borrow_mut().reloaded = Some(r.map_err(|e| e.describe(&srv.name)));
        });
    }

    fn apply_reload(&mut self, info: PlayInfo) {
        let Some(srv) = self.srv.clone() else { return };
        let header = srv.client.auth_header(Some(&srv.token));
        if let Some(m) = &self.mpv {
            let _ = m.set_string_list("http-header-fields", &[&format!("Authorization: {header}")]);
            let mut opts = vec![format!("start={:.3}", self.pos)];
            if self.paused {
                opts.push("pause=yes".to_owned());
            }
            if let Err(e) = m.command(&["loadfile", &info.url, "replace", "-1", &opts.join(",")]) {
                self.error = Some(e);
            }
        }
        self.meta = Some(Meta::of(&info));
        self.pending_subs.clear();
        self.info = Some(info);
    }

    /// Takes what the player's network tasks left (`GL-43`, `GL-44`).
    fn pump(&mut self) {
        let mut n = self.net.borrow_mut();
        let search = n.search.take();
        let note = n.note.take();
        let download = n.download.take();
        let reloaded = n.reloaded.take();
        drop(n);
        let now = self.gen_.get();
        if let Some((g, state)) = search
            && g == now
            && let Some(p) = &mut self.picker
        {
            p.set_finder(state);
        }
        if let Some((g, note)) = note
            && g == now
            && let Some(p) = &mut self.picker
        {
            p.save_note = note;
            if let Some(f) = p.finder.clone() {
                p.set_finder(f);
            }
        }
        if let Some((g, r)) = download
            && g == now
        {
            match r {
                Ok(index) => {
                    self.close_picker();
                    self.subtitle = Some(index);
                    self.reload();
                }
                Err(m) => {
                    if let Some(p) = &mut self.picker {
                        p.set_finder(Finder::Message(m));
                    }
                }
            }
        }
        match reloaded {
            Some(Ok(info)) => self.apply_reload(info),
            Some(Err(e)) => {
                self.reloading = false;
                self.error = Some(e);
            }
            None => {}
        }
    }

    fn add_external_subtitles(&mut self) {
        let Some(info) = &self.info else { return };
        self.pending_subs = tracks::in_mpv_order(&info.streams, StreamKind::Subtitle)
            .into_iter()
            .filter_map(|s| s.external_url.clone())
            .collect();
        self.add_next_subtitle();
    }

    fn add_next_subtitle(&mut self) {
        if let Some(url) = self.pending_subs.pop_front()
            && let Some(m) = &self.mpv
        {
            let _ = m.command_async(SUB_ADD, &["sub-add", &url, "auto"]);
        }
    }

    /// Plays the chosen audio track and subtitles (`GL-43`).
    fn apply_tracks(&self) {
        let (Some(info), Some(mpv)) = (&self.info, &self.mpv) else {
            return;
        };
        let transcode = info.method == PlayMethod::Transcode;
        if !transcode
            && let Some(id) = self
                .audio
                .and_then(|i| tracks::mpv_id(&info.streams, StreamKind::Audio, i))
        {
            let _ = mpv.command_async(0, &["set", "aid", &id.to_string()]);
        }
        match self.subtitle.and_then(|i| tracks::mpv_subtitle_id(info, i)) {
            Some(id) => {
                let _ = mpv.command_async(0, &["set", "sid", &id.to_string()]);
            }
            None if self.subtitle.is_none() || transcode => {
                let _ = mpv.command_async(0, &["set", "sid", "no"]);
            }
            None => {}
        }
    }

    /// Reads libmpv's events. True when the player should close.
    pub fn poll(&mut self) -> bool {
        self.pump();
        let Some(m) = &self.mpv else { return false };
        let mut events = Vec::new();
        while let Some(ev) = m.poll() {
            events.push(ev);
        }
        let mut ended = false;
        for ev in events {
            match ev {
                Event::Property(name, v) => match (name.as_str(), v) {
                    ("time-pos", Value::Double(d)) => self.pos = d,
                    ("duration", Value::Double(d)) => self.dur = d,
                    ("pause", Value::Flag(p)) => {
                        self.paused = p;
                        self.pause_changed = true;
                    }
                    ("hwdec-current", Value::Text(t)) => self.hwdec = t,
                    _ => {}
                },
                Event::EndFile(EndReason::Error(e)) => {
                    self.error = Some(format!("libmpv: {}", jellybean::mpv::error_text(e)));
                }
                Event::EndFile(EndReason::Stop) if self.reloading => {}
                Event::EndFile(r) => {
                    jellybean::perf::mark("mpv_end", &format!("{r:?}"));
                    if r == EndReason::Eof && self.item.kind == "Episode" {
                        self.eof = true;
                        self.want_step = Some(1);
                    } else {
                        ended = true;
                    }
                }
                Event::FileLoaded => {
                    self.loaded = true;
                    self.reloading = false;
                    self.add_external_subtitles();
                    self.apply_tracks();
                }
                Event::Reply(SUB_ADD, _) => {
                    self.add_next_subtitle();
                    if self.pending_subs.is_empty() {
                        self.apply_tracks();
                    }
                }
                Event::Shutdown => ended = true,
                _ => {}
            }
        }
        ended
    }

    fn report(&self) -> Option<Report> {
        let m = self.meta.as_ref()?;
        Some(Report {
            item_id: m.item_id.clone(),
            media_source_id: m.media_source_id.clone(),
            play_session_id: m.play_session_id.clone(),
            position_ticks: (self.pos * 10_000_000.0) as i64,
            paused: self.paused,
            audio: self.audio,
            subtitle: self.subtitle,
            method: m.method,
            failed: self.error.is_some(),
        })
    }

    /// What the server is to be told now (`GL-17`): the start once the file is loaded, then
    /// progress every 10 s and when pause or a track changes.
    pub fn due_reports(&mut self) -> Vec<(ReportKind, Report)> {
        let mut out = std::mem::take(&mut self.outbox);
        if !self.loaded {
            return out;
        }
        let Some(r) = self.report() else { return out };
        if !self.start_reported {
            self.start_reported = true;
            self.pause_changed = false;
            self.next_progress = Instant::now() + PROGRESS_EVERY;
            out.push((ReportKind::Start, r));
        } else if self.pause_changed || Instant::now() >= self.next_progress {
            self.pause_changed = false;
            self.next_progress = Instant::now() + PROGRESS_EVERY;
            out.push((ReportKind::Progress, r));
        }
        out
    }

    /// The report when playback ends, if the server was told it began.
    pub fn stopped_report(&self) -> Option<Report> {
        if self.start_reported {
            self.report()
        } else {
            None
        }
    }

    pub fn close(&mut self) {
        self.gen_.set(self.gen_.get() + 1);
        if let Some(mut m) = self.mpv.take() {
            let _ = m.command(&["stop"]);
            m.free_render();
        }
        self.rendering = false;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32, pw: i32, ph: i32) {
        self.frames += 1;
        g.reset_state();
        if let Some(m) = &self.mpv {
            m.render_to(0, pw, ph);
        } else {
            g.rrect(
                Rect::new(0.0, 0.0, pw as f32, ph as f32),
                0.0,
                [0.0, 0.0, 0.0, 1.0],
                None,
            );
        }
        if let Some((text, at)) = &self.note
            && at.elapsed() < NOTE_FOR
        {
            let sh = t.shape(text, BODY * s, 700, Some((w - 2.0 * SIDE) * s), 1);
            let r = Rect::new(
                SIDE * s,
                24.0 * s,
                sh.width + 32.0 * s,
                sh.height + 16.0 * s,
            );
            g.rrect(r, 12.0 * s, alpha(MANTLE, 0.85), None);
            t.draw(g, &sh, r.x + 16.0 * s, r.y + 8.0 * s, TEXT);
        }
        let shown = self.paused
            || self.error.is_some()
            || self.mpv.is_none()
            || Instant::now() < self.shown_until;
        if shown {
            self.draw_bar(g, t, s, w, h);
        }
        if let Some(p) = &self.picker {
            listcard::draw(g, t, s, (w, h), p.title(), &p.rows, p.focus, true);
        }
    }

    fn draw_bar(&self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32) {
        let bar_h = 200.0;
        g.gradient(
            Rect::new(0.0, (h - bar_h) * s, w * s, bar_h * s),
            0.0,
            true,
            alpha(MANTLE, 0.0),
            alpha(MANTLE, 0.96),
        );
        let x = (SIDE + 16.0) * s;
        let title = t.shape(
            &self.item.name,
            32.0 * s,
            800,
            Some((w - 2.0 * (SIDE + 16.0)) * s),
            1,
        );
        t.draw(g, &title, x, (h - 150.0) * s, TEXT);
        let line = match (&self.error, self.mpv.is_some()) {
            (Some(e), _) => e.clone(),
            (None, false) => "Starting".to_owned(),
            (None, true) => format!(
                "{}  /  {}{}",
                fmt_time(self.pos),
                fmt_time(self.dur),
                if self.paused { "   Paused" } else { "" }
            ),
        };
        let st = t.shape(&line, BODY * s, 700, Some((w - 2.0 * (SIDE + 16.0)) * s), 1);
        t.draw(g, &st, x, (h - 100.0) * s, SUBTEXT0);
        let bar = Rect::new(x, (h - 56.0) * s, (w - 2.0 * (SIDE + 16.0)) * s, 6.0 * s);
        g.rrect(bar, 3.0 * s, SURFACE0, None);
        let frac = if self.dur > 0.0 {
            (self.pos / self.dur).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        if frac > 0.0 {
            g.rrect(
                Rect::new(bar.x, bar.y, (bar.w * frac).max(6.0 * s), bar.h),
                3.0 * s,
                MAUVE,
                None,
            );
        }
    }
}
