//! A small, hand-written binding to libmpv's client and OpenGL render API (`PLAY-3`).
//! The structs follow `mpv/client.h`, `render.h` and `render_gl.h` of libmpv 2.x.

use gtk::glib;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[repr(C)]
struct Handle {
    _private: [u8; 0],
}
#[repr(C)]
struct RenderCtx {
    _private: [u8; 0],
}

#[repr(C)]
struct RawEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}
#[repr(C)]
struct RawProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}
#[repr(C)]
struct RawEndFile {
    reason: c_int,
    error: c_int,
}
#[repr(C)]
struct Node {
    u: usize,
    format: c_int,
}
#[repr(C)]
struct NodeList {
    num: c_int,
    values: *mut Node,
    keys: *mut *mut c_char,
}
#[repr(C)]
struct RenderParam {
    kind: c_int,
    data: *mut c_void,
}
#[repr(C)]
struct OpenglInit {
    get_proc_address: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    ctx: *mut c_void,
}
#[repr(C)]
struct OpenglFbo {
    fbo: c_int,
    w: c_int,
    h: c_int,
    internal_format: c_int,
}

const FORMAT_FLAG: c_int = 3;
const FORMAT_INT64: c_int = 4;
const FORMAT_DOUBLE: c_int = 5;
const FORMAT_STRING: c_int = 1;
const FORMAT_NODE: c_int = 6;
const FORMAT_NODE_ARRAY: c_int = 7;

const EV_SHUTDOWN: c_int = 1;
const EV_COMMAND_REPLY: c_int = 5;
const EV_END_FILE: c_int = 7;
const EV_PLAYBACK_RESTART: c_int = 21;
const EV_FILE_LOADED: c_int = 8;
const EV_PROPERTY_CHANGE: c_int = 22;
const EV_NONE: c_int = 0;

const PARAM_API_TYPE: c_int = 1;
const PARAM_OPENGL_INIT: c_int = 2;
const PARAM_OPENGL_FBO: c_int = 3;
const PARAM_FLIP_Y: c_int = 4;
const PARAM_WL_DISPLAY: c_int = 9;

#[link(name = "mpv")]
unsafe extern "C" {
    fn mpv_create() -> *mut Handle;
    fn mpv_initialize(h: *mut Handle) -> c_int;
    fn mpv_terminate_destroy(h: *mut Handle);
    fn mpv_set_option_string(h: *mut Handle, name: *const c_char, data: *const c_char) -> c_int;
    fn mpv_set_property(
        h: *mut Handle,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int;
    fn mpv_set_property_string(h: *mut Handle, name: *const c_char, data: *const c_char) -> c_int;
    fn mpv_command(h: *mut Handle, args: *const *const c_char) -> c_int;
    fn mpv_command_async(h: *mut Handle, userdata: u64, args: *const *const c_char) -> c_int;
    fn mpv_observe_property(
        h: *mut Handle,
        userdata: u64,
        name: *const c_char,
        format: c_int,
    ) -> c_int;
    fn mpv_wait_event(h: *mut Handle, timeout: f64) -> *mut RawEvent;
    fn mpv_set_wakeup_callback(
        h: *mut Handle,
        cb: Option<unsafe extern "C" fn(*mut c_void)>,
        d: *mut c_void,
    );
    fn mpv_error_string(code: c_int) -> *const c_char;
    fn mpv_render_context_create(
        res: *mut *mut RenderCtx,
        h: *mut Handle,
        params: *mut RenderParam,
    ) -> c_int;
    fn mpv_render_context_render(ctx: *mut RenderCtx, params: *mut RenderParam) -> c_int;
    fn mpv_render_context_set_update_callback(
        ctx: *mut RenderCtx,
        cb: Option<unsafe extern "C" fn(*mut c_void)>,
        d: *mut c_void,
    );
    fn mpv_render_context_free(ctx: *mut RenderCtx);
}

#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetProcAddress(name: *const c_char) -> *mut c_void;
}

unsafe extern "C" {
    fn setlocale(category: c_int, locale: *const c_char) -> *mut c_char;
}

const LC_NUMERIC: c_int = 1;

pub fn error_text(code: c_int) -> String {
    // SAFETY: mpv_error_string returns a static string.
    unsafe { CStr::from_ptr(mpv_error_string(code)) }
        .to_string_lossy()
        .into_owned()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EndReason {
    Eof,
    Stop,
    Quit,
    Error(i32),
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Flag(bool),
    Int(i64),
    Double(f64),
    Text(String),
    None,
}

#[derive(Debug, PartialEq)]
pub enum Event {
    FileLoaded,
    /// Playback (re)started after a load or a seek: the first frame is ready.
    PlaybackRestart,
    /// The answer to a `command_async` made with this id: 0 or an error code.
    Reply(u64, i32),
    EndFile(EndReason),
    Property(String, Value),
    Shutdown,
    Other,
}

/// Wakes the main loop from libmpv's threads. The closure that crosses threads holds only
/// the `Arc<Waker>`; the handler lives in a thread-local on the main thread (`watch`).
pub struct Waker {
    pending: AtomicBool,
    pub render_dirty: AtomicBool,
}

thread_local! {
    static HANDLER: std::cell::RefCell<Option<std::rc::Rc<dyn Fn()>>> =
        const { std::cell::RefCell::new(None) };
}

impl Waker {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            pending: AtomicBool::new(false),
            render_dirty: AtomicBool::new(false),
        })
    }

    fn wake(self: &Arc<Self>) {
        if self.pending.swap(true, Ordering::SeqCst) {
            return;
        }
        let w = self.clone();
        glib::MainContext::default().invoke(move || {
            w.pending.store(false, Ordering::SeqCst);
            let handler = HANDLER.with(|h| h.borrow().clone());
            if let Some(f) = handler {
                f();
            }
        });
    }
}

/// Borrows the `Arc` behind a raw pointer made with `Arc::as_ptr`.
///
/// # Safety
/// `d` must come from `Arc::as_ptr` of an `Arc<Waker>` that is still alive.
unsafe fn waker_from(d: *mut c_void) -> Arc<Waker> {
    // SAFETY: the caller promises d is a live Arc's pointer; the count is raised before
    // the new Arc takes ownership of one reference.
    unsafe {
        Arc::increment_strong_count(d as *const Waker);
        Arc::from_raw(d as *const Waker)
    }
}

unsafe extern "C" fn on_wakeup(d: *mut c_void) {
    // SAFETY: d is `Arc::as_ptr` of the Waker kept alive by the owning `Mpv`.
    unsafe { waker_from(d) }.wake();
}

unsafe extern "C" fn on_render_update(d: *mut c_void) {
    // SAFETY: as in `on_wakeup`.
    let w = unsafe { waker_from(d) };
    w.render_dirty.store(true, Ordering::SeqCst);
    w.wake();
}

pub struct Mpv {
    h: *mut Handle,
    render: *mut RenderCtx,
    pub waker: Arc<Waker>,
}

fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

impl Mpv {
    /// Creates and initialises a player with `options` (name, value) set first.
    pub fn new(options: &[(&str, &str)]) -> Result<Self, String> {
        // GTK has set the user's locale, and mpv refuses to start unless numbers use ".".
        // SAFETY: a plain libc call on the main thread, before mpv_create.
        unsafe { setlocale(LC_NUMERIC, c"C".as_ptr()) };
        let waker = Waker::new();
        // SAFETY: mpv_create has no preconditions here.
        let h = unsafe { mpv_create() };
        if h.is_null() {
            return Err("libmpv could not start".into());
        }
        let mpv = Self {
            h,
            render: std::ptr::null_mut(),
            waker,
        };
        for (k, v) in options {
            // SAFETY: h is a live handle and both strings are NUL-terminated.
            let r = unsafe { mpv_set_option_string(mpv.h, c(k).as_ptr(), c(v).as_ptr()) };
            if r < 0 {
                return Err(format!("libmpv refused {k}: {}", error_text(r)));
            }
        }
        // SAFETY: the Waker outlives the handle: Drop destroys the handle first.
        unsafe {
            mpv_set_wakeup_callback(
                mpv.h,
                Some(on_wakeup),
                Arc::as_ptr(&mpv.waker) as *mut c_void,
            );
        }
        // SAFETY: h is live and not yet initialised.
        let r = unsafe { mpv_initialize(mpv.h) };
        if r < 0 {
            return Err(format!("libmpv could not start: {}", error_text(r)));
        }
        Ok(mpv)
    }

    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args.iter().map(|a| c(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        // SAFETY: a NULL-terminated array of NUL-terminated strings that outlive the call.
        let r = unsafe { mpv_command(self.h, ptrs.as_ptr()) };
        if r < 0 { Err(error_text(r)) } else { Ok(()) }
    }

    /// Starts a command and returns at once, so the main loop never waits on libmpv's core
    /// thread (it can sit in an audio device's start-up). The answer is `Event::Reply(id, _)`.
    pub fn command_async(&self, id: u64, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args.iter().map(|a| c(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        // SAFETY: as in `command`; mpv copies the arguments before it returns.
        let r = unsafe { mpv_command_async(self.h, id, ptrs.as_ptr()) };
        if r < 0 { Err(error_text(r)) } else { Ok(()) }
    }

    /// Sets a list of strings, each one whole: no splitting at commas, no escapes.
    pub fn set_string_list(&self, name: &str, items: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = items.iter().map(|s| c(s)).collect();
        let mut values: Vec<Node> = owned
            .iter()
            .map(|s| Node {
                u: s.as_ptr() as usize,
                format: FORMAT_STRING,
            })
            .collect();
        let mut list = NodeList {
            num: values.len() as c_int,
            values: values.as_mut_ptr(),
            keys: std::ptr::null_mut(),
        };
        let mut node = Node {
            u: (&raw mut list) as usize,
            format: FORMAT_NODE_ARRAY,
        };
        // SAFETY: a node array of NUL-terminated strings that outlive the call; mpv copies.
        let r = unsafe {
            mpv_set_property(
                self.h,
                c(name).as_ptr(),
                FORMAT_NODE,
                (&raw mut node).cast(),
            )
        };
        if r < 0 { Err(error_text(r)) } else { Ok(()) }
    }

    pub fn set(&self, name: &str, value: &str) -> Result<(), String> {
        // SAFETY: live handle, NUL-terminated strings.
        let r = unsafe { mpv_set_property_string(self.h, c(name).as_ptr(), c(value).as_ptr()) };
        if r < 0 { Err(error_text(r)) } else { Ok(()) }
    }

    pub fn observe(&self, name: &str, id: u64) {
        let format = match name {
            "pause" | "paused-for-cache" | "eof-reached" | "vo-configured" | "seeking"
            | "core-idle" => FORMAT_FLAG,
            "track-list/count" | "cache-buffering-state" => FORMAT_INT64,
            "time-pos" | "duration" => FORMAT_DOUBLE,
            _ => FORMAT_STRING,
        };
        // SAFETY: live handle, NUL-terminated name.
        unsafe { mpv_observe_property(self.h, id, c(name).as_ptr(), format) };
    }

    /// The next event, or `None` when the queue is empty. Never blocks.
    pub fn poll(&self) -> Option<Event> {
        // SAFETY: a zero timeout never blocks; the event is valid until the next call.
        let ev = unsafe { &*mpv_wait_event(self.h, 0.0) };
        Some(match ev.event_id {
            EV_NONE => return None,
            EV_SHUTDOWN => Event::Shutdown,
            EV_FILE_LOADED => Event::FileLoaded,
            EV_PLAYBACK_RESTART => Event::PlaybackRestart,
            EV_COMMAND_REPLY => Event::Reply(ev.reply_userdata, ev.error),
            EV_END_FILE => {
                // SAFETY: an end-file event carries an mpv_event_end_file.
                let e = unsafe { &*(ev.data as *const RawEndFile) };
                Event::EndFile(match e.reason {
                    0 => EndReason::Eof,
                    2 => EndReason::Stop,
                    3 => EndReason::Quit,
                    4 => EndReason::Error(e.error),
                    _ => EndReason::Other,
                })
            }
            EV_PROPERTY_CHANGE => {
                // SAFETY: a property-change event carries an mpv_event_property.
                let p = unsafe { &*(ev.data as *const RawProperty) };
                let name = unsafe { CStr::from_ptr(p.name) }
                    .to_string_lossy()
                    .into_owned();
                let value = if p.data.is_null() {
                    Value::None
                } else {
                    // SAFETY: the data matches the format given to mpv_observe_property.
                    unsafe {
                        match p.format {
                            FORMAT_FLAG => Value::Flag(*(p.data as *const c_int) != 0),
                            FORMAT_INT64 => Value::Int(*(p.data as *const i64)),
                            FORMAT_DOUBLE => Value::Double(*(p.data as *const f64)),
                            FORMAT_STRING => Value::Text(
                                CStr::from_ptr(*(p.data as *const *const c_char))
                                    .to_string_lossy()
                                    .into_owned(),
                            ),
                            _ => Value::None,
                        }
                    }
                };
                Event::Property(name, value)
            }
            _ => Event::Other,
        })
    }

    /// Makes the render context. The GL context must be current (`GtkGLArea::realize`).
    pub fn create_render(&mut self, wl_display: *mut c_void) -> Result<(), String> {
        unsafe extern "C" fn proc_address(_: *mut c_void, name: *const c_char) -> *mut c_void {
            // SAFETY: EGL answers for any NUL-terminated name.
            unsafe { eglGetProcAddress(name) }
        }
        self.create_render_with(proc_address, wl_display)
    }

    /// `create_render` with the caller's own GL loader (the SDL window's).
    pub fn create_render_with(
        &mut self,
        proc_address: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
        wl_display: *mut c_void,
    ) -> Result<(), String> {
        let mut init = OpenglInit {
            get_proc_address: proc_address,
            ctx: std::ptr::null_mut(),
        };
        let mut params = [
            RenderParam {
                kind: PARAM_API_TYPE,
                data: c"opengl".as_ptr() as *mut c_void,
            },
            RenderParam {
                kind: PARAM_OPENGL_INIT,
                data: (&raw mut init).cast(),
            },
            RenderParam {
                kind: PARAM_WL_DISPLAY,
                data: wl_display,
            },
            RenderParam {
                kind: 0,
                data: std::ptr::null_mut(),
            },
        ];
        let mut ctx = std::ptr::null_mut();
        // SAFETY: the params are a zero-terminated array of live values.
        let r = unsafe { mpv_render_context_create(&mut ctx, self.h, params.as_mut_ptr()) };
        if r < 0 {
            return Err(format!("libmpv can't draw: {}", error_text(r)));
        }
        self.render = ctx;
        // SAFETY: the Waker outlives the render context (freed before it in `free_render`).
        unsafe {
            mpv_render_context_set_update_callback(
                ctx,
                Some(on_render_update),
                Arc::as_ptr(&self.waker) as *mut c_void,
            );
        }
        Ok(())
    }

    /// Draws the current frame into the framebuffer bound in the current GL context.
    pub fn render(&self, width: i32, height: i32) {
        if self.render.is_null() {
            return;
        }
        let mut fbo_id: c_int = 0;
        // SAFETY: glGetIntegerv(GL_FRAMEBUFFER_BINDING) writes one int.
        unsafe {
            let p = eglGetProcAddress(c"glGetIntegerv".as_ptr());
            if !p.is_null() {
                let f: unsafe extern "C" fn(c_int, *mut c_int) = std::mem::transmute(p);
                f(0x8CA6, &mut fbo_id);
            }
        }
        self.render_to(fbo_id, width, height);
    }

    /// Draws the current frame into framebuffer `fbo_id` (0 is the window).
    pub fn render_to(&self, fbo_id: i32, width: i32, height: i32) {
        if self.render.is_null() {
            return;
        }
        let mut fbo = OpenglFbo {
            fbo: fbo_id,
            w: width,
            h: height,
            internal_format: 0,
        };
        let mut flip: c_int = 1;
        let mut params = [
            RenderParam {
                kind: PARAM_OPENGL_FBO,
                data: (&raw mut fbo).cast(),
            },
            RenderParam {
                kind: PARAM_FLIP_Y,
                data: (&raw mut flip).cast(),
            },
            RenderParam {
                kind: 0,
                data: std::ptr::null_mut(),
            },
        ];
        // SAFETY: a live render context and a zero-terminated parameter array.
        unsafe { mpv_render_context_render(self.render, params.as_mut_ptr()) };
    }

    /// Frees the render context. The GL context must be current.
    pub fn free_render(&mut self) {
        if !self.render.is_null() {
            // SAFETY: the context is live and freed once.
            unsafe {
                mpv_render_context_set_update_callback(self.render, None, std::ptr::null_mut());
                mpv_render_context_free(self.render);
            }
            self.render = std::ptr::null_mut();
        }
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        // SAFETY: the render context (if any) must have been freed with its GL context
        // current; the callbacks are removed before the handle goes.
        unsafe { mpv_set_wakeup_callback(self.h, None, std::ptr::null_mut()) };
        // Shutting down waits for the core thread, which can be inside an audio device;
        // a thread waits instead of the main loop. A libmpv handle may be used from any
        // thread.
        let h = self.h as usize;
        std::thread::spawn(move || {
            // SAFETY: the handle is destroyed once, here.
            unsafe { mpv_terminate_destroy(h as *mut Handle) }
        });
    }
}

/// Runs `f` on the main thread whenever libmpv has events or a frame ready. Dropping the
/// guard stops it.
pub fn watch(f: impl Fn() + 'static) -> WatchGuard {
    HANDLER.with(|h| *h.borrow_mut() = Some(std::rc::Rc::new(f)));
    WatchGuard
}

pub struct WatchGuard;

impl Drop for WatchGuard {
    fn drop(&mut self) {
        HANDLER.with(|h| *h.borrow_mut() = None);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_starts_takes_properties_and_reports_events() {
        let mpv = Mpv::new(&[("config", "no"), ("vo", "null"), ("ao", "null")]).unwrap();
        mpv.set("pause", "yes").unwrap();
        assert!(mpv.set("no-such-property", "1").is_err());
        mpv.observe("pause", 1);
        let mut seen = false;
        for _ in 0..50 {
            while let Some(ev) = mpv.poll() {
                if ev == Event::Property("pause".into(), Value::Flag(true)) {
                    seen = true;
                }
            }
            if seen {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(seen, "no property-change event");
        assert!(Mpv::new(&[("no-such-option", "1")]).is_err());
    }

    #[test]
    fn a_bad_file_ends_with_an_error() {
        let mpv = Mpv::new(&[("config", "no"), ("vo", "null"), ("ao", "null")]).unwrap();
        mpv.command(&["loadfile", "/nonexistent/file.mkv"]).unwrap();
        let mut reason = None;
        for _ in 0..200 {
            while let Some(ev) = mpv.poll() {
                if let Event::EndFile(r) = ev {
                    reason = Some(r);
                }
            }
            if reason.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(matches!(reason, Some(EndReason::Error(_))), "{reason:?}");
    }
}
