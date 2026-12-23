//! Playback proof (`GL-11`): libmpv draws into the window's own framebuffer through its
//! OpenGL render API, and the renderer draws the overlay over the same frame.

use crate::app::{SIDE, fmt_time};
use crate::gfx::{Gfx, Rect};
use crate::input::Action;
use crate::text::Text;
use crate::theme::*;
use jellybean::jellyfin::Item;
use jellybean::mpv::{EndReason, Event, Mpv, Value};
use std::os::raw::{c_char, c_void};
use std::time::{Duration, Instant};

pub type ProcAddress = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;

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
}

const OPTIONS: &[(&str, &str)] = &[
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
    ("sub-auto", "no"),
    ("audio-display", "no"),
    ("network-timeout", "10"),
    ("keep-open", "no"),
];

impl Player {
    pub fn pending(item: Item) -> Self {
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
        }
    }

    /// Starts libmpv and its render context. The GL context must be current.
    pub fn start(
        url: &str,
        header: &str,
        start: f64,
        proc_address: ProcAddress,
        wl_display: *mut c_void,
    ) -> Result<Self, String> {
        let mut opts: Vec<(String, String)> = OPTIONS
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        if let Ok(ao) = std::env::var("JELLYBEAN_MPV_AO") {
            opts.push(("ao".into(), ao));
        }
        if let Ok(hw) = std::env::var("JELLYBEAN_MPV_HWDEC") {
            opts.push(("hwdec".into(), hw));
        }
        let refs: Vec<(&str, &str)> = opts.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let mut mpv = Mpv::new(&refs)?;
        mpv.create_render_with(proc_address, wl_display)?;
        mpv.set_string_list("http-header-fields", &[&format!("Authorization: {header}")])?;
        mpv.observe("time-pos", 1);
        mpv.observe("duration", 2);
        mpv.observe("pause", 3);
        let mut args = vec!["loadfile", url];
        let start_opt;
        if start > 1.0 {
            start_opt = format!("start={start:.1}");
            args.extend(["replace", "-1", &start_opt]);
        }
        mpv.command(&args)?;
        Ok(Self {
            item: Item::default(),
            mpv: Some(mpv),
            rendering: true,
            pos: start,
            dur: 0.0,
            paused: false,
            error: None,
            shown_until: Instant::now() + Duration::from_secs(4),
            frames: 0,
        })
    }

    pub fn has_video(&self) -> bool {
        self.rendering
    }

    /// True when the player should close.
    pub fn act(&mut self, a: Action) -> bool {
        self.shown_until = Instant::now() + Duration::from_secs(4);
        match a {
            Action::Back => return true,
            Action::PlayPause | Action::Accept => {
                if let Some(m) = &self.mpv {
                    let _ = m.command(&["cycle", "pause"]);
                }
            }
            Action::SeekBack | Action::Move(crate::nav::Dir::Left) => self.seek(-10.0),
            Action::SeekForward | Action::Move(crate::nav::Dir::Right) => self.seek(10.0),
            _ => {}
        }
        false
    }

    fn seek(&self, by: f64) {
        if let Some(m) = &self.mpv {
            let _ = m.command(&["seek", &by.to_string(), "relative"]);
        }
    }

    /// Reads libmpv's events. True when the file ended.
    pub fn poll(&mut self) -> bool {
        let Some(m) = &self.mpv else { return false };
        let mut ended = false;
        while let Some(ev) = m.poll() {
            match ev {
                Event::Property(name, v) => match (name.as_str(), v) {
                    ("time-pos", Value::Double(d)) => self.pos = d,
                    ("duration", Value::Double(d)) => self.dur = d,
                    ("pause", Value::Flag(p)) => self.paused = p,
                    _ => {}
                },
                Event::EndFile(EndReason::Error(e)) => {
                    self.error = Some(format!("libmpv: {}", jellybean::mpv::error_text(e)));
                }
                Event::EndFile(r) => {
                    jellybean::perf::mark("mpv_end", &format!("{r:?}"));
                    ended = true;
                }
                Event::Shutdown => ended = true,
                _ => {}
            }
        }
        ended
    }

    pub fn close(&mut self) {
        if let Some(mut m) = self.mpv.take() {
            let _ = m.command(&["stop"]);
            m.free_render();
        }
        self.rendering = false;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, g: &mut Gfx, t: &mut Text, s: f32, w: f32, h: f32, pw: i32, ph: i32) {
        self.frames += 1;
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
        let shown = self.paused
            || self.error.is_some()
            || self.mpv.is_none()
            || Instant::now() < self.shown_until;
        if !shown {
            return;
        }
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
