//! `jellybean-gl`: the renderer experiment (`spec/renderer.md`). An SDL3 window with an
//! OpenGL context, our own scene and focus, libmpv drawing into the same context.

mod anim;
mod app;
mod episode_list;
mod episodes;
mod gfx;
mod health;
mod hud;
mod images;
mod input;
mod listcard;
mod nav;
mod person;
mod picker;
mod player;
mod playinfo;
mod screens;
mod text;
mod theme;
mod title;
mod update;
mod widgets;

use app::{App, Srv};
use gfx::Gfx;
use gtk::glib;
use input::{Action, KeyMap, Stick};
use jellybean::{accounts, config, perf};
use sdl3::event::{Event, WindowEvent};
use std::os::raw::{c_char, c_void};
use std::time::{Duration, Instant};

const APP_ID: &str = "io.github.DisposableSoftware.Jellybean";
const ATLAS: i32 = 2048;

unsafe extern "C" fn proc_address(_: *mut c_void, name: *const c_char) -> *mut c_void {
    // SAFETY: SDL answers for any NUL-terminated name while a GL context is current.
    match unsafe { sdl3::sys::video::SDL_GL_GetProcAddress(name) } {
        Some(f) => f as *mut c_void,
        None => std::ptr::null_mut(),
    }
}

fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok())
        .map_or(0, |pages| pages * 4)
}

fn parse_size(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn main() {
    perf::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cfg = config::get();
    let fullscreen = fullscreen_wanted(&args, cfg.fullscreen, &|k| std::env::var(k).ok());
    let (lw, lh) = std::env::var("JELLYBEAN_GL_SIZE")
        .ok()
        .and_then(|s| parse_size(&s))
        .unwrap_or((cfg.width as u32, cfg.height as u32));
    if let Err(e) = run(fullscreen, lw, lh) {
        eprintln!("jellybean-gl: {e}");
        std::process::exit(1);
    }
}

fn run(fullscreen: bool, lw: u32, lh: u32) -> Result<(), String> {
    let ctx = glib::MainContext::default();
    let _acquired = ctx.acquire().map_err(|e| e.to_string())?;

    let shared = screens::Shared::load();
    perf::mark("start", "");

    sdl3::hint::set("SDL_APP_ID", APP_ID);
    sdl3::hint::set("SDL_VIDEO_WAYLAND_PREFER_LIBDECOR", "0");
    sdl3::hint::set("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1");
    let sdl = sdl3::init().map_err(|e| e.to_string())?;
    let video = sdl.video().map_err(|e| e.to_string())?;
    let pads = sdl.gamepad().map_err(|e| e.to_string())?;
    {
        let a = video.gl_attr();
        a.set_context_profile(sdl3::video::GLProfile::Core);
        a.set_context_version(3, 3);
        a.set_double_buffer(true);
        a.set_depth_size(0);
    }
    let mut builder = video.window("Jellybean", lw, lh);
    builder.opengl().resizable().high_pixel_density();
    if fullscreen {
        builder.fullscreen();
    }
    let mut window = builder.build().map_err(|e| e.to_string())?;
    let gl_ctx = window.gl_create_context().map_err(|e| e.to_string())?;
    window.gl_make_current(&gl_ctx).map_err(|e| e.to_string())?;
    let vsync = std::env::var("JELLYBEAN_GL_VSYNC").map_or(true, |v| v != "0");
    let _ = video.gl_set_swap_interval(if vsync {
        sdl3::video::SwapInterval::VSync
    } else {
        sdl3::video::SwapInterval::Immediate
    });
    let gl = unsafe {
        glow::Context::from_loader_function_cstr(|s| {
            proc_address(std::ptr::null_mut(), s.as_ptr()) as *const _
        })
    };
    anim::set_enabled(config::get().animations);
    let mut gfx = Gfx::new(gl, ATLAS)?;
    perf::mark("gl", &gfx.renderer());
    let mut text = text::Text::new(ATLAS);
    let keymap = KeyMap::new(&cfg_keybindings());

    let wl_display = unsafe {
        let props = sdl3::sys::video::SDL_GetWindowProperties(window.raw());
        sdl3::sys::properties::SDL_GetPointerProperty(
            props,
            sdl3::sys::video::SDL_PROP_WINDOW_WAYLAND_DISPLAY_POINTER,
            std::ptr::null_mut(),
        )
    };

    let (pw, ph) = window.size_in_pixels();
    let renderer = gfx.renderer();
    let mut app = match screens::start(&shared) {
        screens::Start::Home(srv) => App::new(srv, pw as i32, ph as i32, renderer),
        screens::Start::Page(page) => {
            let srv = Srv {
                name: String::new(),
                client: shared.client.clone(),
                address: String::new(),
                token: String::new(),
                user_id: String::new(),
            };
            App::first_page(srv, page, pw as i32, ph as i32, renderer)
        }
    };
    app.shared = Some(shared.clone());
    let text_input = video.text_input();
    let clipboard = video.clipboard();
    let mut text_on = false;

    let mut pump = sdl.event_pump().map_err(|e| e.to_string())?;
    let mut opened_pads = Vec::new();
    let mut stick = Stick::new(Instant::now());
    let frames_log = std::env::var_os("JELLYBEAN_GL_FRAMES").is_some();
    let finish = std::env::var_os("JELLYBEAN_GL_FINISH").is_some();
    let mut bench = Bench::from_env();
    let mut virtual_pad = VirtualPad::from_env();
    let mut first = true;
    let mut last_swap = Instant::now();
    let mut frame_no = 0u64;
    let mut last_sample = Instant::now();
    let mut key_at: Option<Instant> = None;
    let watchdog = health::Watchdog::start(wl_display, force_exit_log);
    let mut swap_errors = health::SwapErrors::default();
    let mut last_summary = Instant::now();

    'main: loop {
        watchdog.beat();
        if watchdog.lost() {
            perf::mark("display_lost", "");
            break;
        }
        let timeout: u64 = if app.dirty || app.animating() || bench.active() {
            0
        } else if virtual_pad.is_some() {
            2
        } else {
            6
        };
        let mut events = Vec::new();
        if timeout > 0
            && let Some(e) = pump.wait_event_timeout(Duration::from_millis(timeout))
        {
            events.push(e);
        }
        events.extend(pump.poll_iter());
        for ev in events {
            match ev {
                Event::Quit { .. } => break 'main,
                Event::Window {
                    win_event:
                        WindowEvent::PixelSizeChanged(..)
                        | WindowEvent::Resized(..)
                        | WindowEvent::Exposed,
                    ..
                } => {
                    let (w, h) = window.size_in_pixels();
                    app.width = w as i32;
                    app.height = h as i32;
                    app.dirty = true;
                }
                Event::KeyDown {
                    keycode,
                    keymod,
                    raw,
                    repeat,
                    ..
                } => {
                    if keycode == Some(sdl3::keyboard::Keycode::F3) {
                        app.hud.on = !app.hud.on;
                        app.dirty = true;
                    }
                    if app.wants_text() {
                        if let Some(k) = widgets::textfield::edit_key(keycode, keymod) {
                            let copied =
                                app.text_key(k, &|| clipboard.clipboard_text().unwrap_or_default());
                            if let Some(c) = copied {
                                let _ = clipboard.set_clipboard_text(&c);
                            }
                            continue;
                        }
                        if keycode == Some(sdl3::keyboard::Keycode::Tab) {
                            app.act(Action::Move(nav::Dir::Down));
                            continue;
                        }
                        if !widgets::textfield::navigation_key(keycode) {
                            continue;
                        }
                    }
                    if let Some(a) = keymap.lookup(keycode, raw, keymod) {
                        let _ = repeat;
                        app.act(a);
                        key_at.get_or_insert_with(Instant::now);
                    }
                }
                Event::TextInput { text, .. } => app.text_input(&text),
                Event::TextEditing { text, .. } => app.text_composition(&text),
                Event::GamepadAdded { which, .. } => {
                    if let Ok(p) = pads.open(which) {
                        perf::mark("gamepad", &p.name().unwrap_or_default());
                        opened_pads.push(p);
                    }
                }
                Event::GamepadButtonDown { button, .. } => {
                    if button == sdl3::gamepad::Button::Back {
                        app.hud.on = !app.hud.on;
                        app.dirty = true;
                    }
                    perf::mark("pad_button", &format!("{button:?}"));
                    if let Some(a) = input::button_action(button) {
                        app.act(a);
                        key_at.get_or_insert_with(Instant::now);
                    }
                }
                Event::GamepadAxisMotion { axis, value, .. } => {
                    perf::mark("pad_axis", &format!("{axis:?} {value}"));
                    if let Some(d) = stick.axis(axis, value, Instant::now()) {
                        app.act(Action::Move(d));
                    }
                }
                _ => {}
            }
        }
        if let Some(d) = stick.repeat(Instant::now()) {
            app.act(Action::Move(d));
        }
        if let Some(v) = &mut virtual_pad {
            v.tick();
        }
        let want = app.wants_text();
        if want != text_on {
            text_on = want;
            if want {
                text_input.start(&window);
            } else {
                text_input.stop(&window);
            }
            perf::mark("text_input", if want { "on" } else { "off" });
        }
        if want && let Some((x, y, w, h)) = app.text_area() {
            let k = window.size().0 as f32 / window.size_in_pixels().0.max(1) as f32;
            let r = sdl3::rect::Rect::new(
                (x as f32 * k) as i32,
                (y as f32 * k) as i32,
                (w as f32 * k) as u32,
                (h as f32 * k) as u32,
            );
            text_input.set_rect(&window, r, 0);
        }
        bench.step(&mut app);
        let mut woke = false;
        while ctx.iteration(false) {
            woke = true;
        }
        app.update();
        if let Some(f) = app.shell.take_fullscreen() {
            let _ = window.set_fullscreen(config::should_fullscreen(f, &|k| std::env::var(k).ok()));
        }
        app.tick_player();
        if let Some((answer, item)) = app.take_play() {
            let made = answer.and_then(|info| {
                let header = app.srv.client.auth_header(Some(&app.srv.token));
                player::Player::start(
                    &info,
                    &header,
                    item.position_ticks as f64 / 1e7,
                    proc_address,
                    wl_display,
                )
            });
            app.set_player(made);
        }
        if let Some(p) = &mut app.player
            && p.poll()
        {
            app.close_player();
        }
        if app.quit {
            break;
        }
        let mut changed = app.images_pump(&gfx);
        if text.full {
            changed = true;
        }
        if !frame_due(woke, app.dirty, changed, app.animating(), bench.active()) {
            continue;
        }
        let t0 = Instant::now();
        app.draw(&mut gfx, &mut text);
        gfx.end();
        if finish {
            unsafe { glow::HasContext::finish(&gfx.gl) };
        }
        let cpu = t0.elapsed();
        let key_submit = key_at.take().map(|k| k.elapsed());
        let swapped = unsafe { sdl3::sys::video::SDL_GL_SwapWindow(window.raw()) };
        if swap_errors.record(swapped, Instant::now()) {
            eprintln!(
                "jellybean-gl: swapping buffers keeps failing: {}",
                sdl3::get_error()
            );
            perf::mark("display_lost", "swap");
            break;
        }
        let now = Instant::now();
        let interval = now - last_swap;
        last_swap = now;
        app.hud
            .record(interval.as_secs_f32() * 1000.0, cpu.as_secs_f32() * 1000.0);
        frame_no += 1;
        app.dirty = false;
        if let Some(k) = key_submit {
            perf::mark("key_to_frame", &format!("{:.1}", k.as_secs_f64() * 1000.0));
        }
        if first {
            first = false;
            perf::mark("first_frame", "");
        }
        if frames_log && perf::enabled() {
            perf::mark(
                "frame",
                &format!(
                    "{:.2} {:.2} {} {}",
                    interval.as_secs_f64() * 1000.0,
                    cpu.as_secs_f64() * 1000.0,
                    gfx.last_calls,
                    gfx.last_quads
                ),
            );
        }
        if perf::enabled() && last_sample.elapsed() > Duration::from_millis(500) {
            last_sample = Instant::now();
            perf::mark(
                "sample",
                &format!(
                    "rss_kb={} textures={} glyphs={}",
                    rss_kb(),
                    app.images.texture_count(),
                    text.glyphs_cached()
                ),
            );
        }
        if last_summary.elapsed() > Duration::from_secs(5) {
            last_summary = Instant::now();
            if let Some(l) = perf_line(&app, (app.width, app.height)) {
                watchdog.set_summary(l);
            }
        }
        if bench.done() {
            perf::mark("rss", &rss_kb().to_string());
            if bench.exit {
                break;
            }
            bench.finish_once();
        }
        let _ = frame_no;
    }
    if app.player.is_some() {
        app.close_player();
    }
    let until = Instant::now() + Duration::from_millis(600);
    while app.reports_pending() > 0 && Instant::now() < until {
        ctx.iteration(false);
        std::thread::sleep(Duration::from_millis(5));
    }
    write_perf_log(&app, (app.width, app.height));
    Ok(())
}

/// `--fullscreen` and `--windowed` win; else `[window] fullscreen` and Game Mode (`GL-13`).
fn fullscreen_wanted(
    args: &[String],
    setting: config::Fullscreen,
    env: &dyn Fn(&str) -> Option<String>,
) -> bool {
    if args.iter().any(|a| a == "--windowed") {
        return false;
    }
    args.iter().any(|a| a == "--fullscreen") || config::should_fullscreen(setting, env)
}

/// Appends the session's numbers to `$XDG_STATE_HOME/jellybean/gl-perf.log` (`GL-19`).
fn write_perf_log(app: &App, size: (i32, i32)) {
    if let Some(line) = perf_line(app, size) {
        append_perf_line(&line);
    }
}

fn perf_line(app: &App, size: (i32, i32)) -> Option<String> {
    if app.hud.frames() == 0 {
        return None;
    }
    let when = gtk::glib::DateTime::now_local()
        .ok()
        .and_then(|d| d.format_iso8601().ok())
        .map_or_else(String::new, |s| s.to_string());
    Some(app.hud.summary(size, app.scale(), &when))
}

fn append_perf_line(line: &str) {
    use std::io::Write;
    let dir = accounts::dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("gl-perf.log"))
    {
        let _ = writeln!(f, "{line}");
    }
}

/// What the watchdog does when the loop is stuck on a dead display: the last summary goes to
/// `gl-perf.log` and a mark to the perf log, as a normal exit would have written them.
fn force_exit_log(summary: Option<String>) {
    use std::io::Write;
    if let Some(l) = summary {
        append_perf_line(&l);
    }
    if let Some(p) = std::env::var_os("JELLYBEAN_PERF")
        && let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
    {
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let _ = writeln!(f, "{epoch} display_lost watchdog");
    }
}

fn cfg_keybindings() -> std::collections::HashMap<String, Vec<String>> {
    config::get().keybindings.clone()
}

/// `JELLYBEAN_GL_BENCH=scroll`: opens the first library and moves down to its last item and
/// back up, one move every few frames, drawing every frame (`GL-P1`).
struct Bench {
    mode: bool,
    exit: bool,
    step: Duration,
    phase: u8,
    since: Instant,
    finished: bool,
}

impl Bench {
    fn from_env() -> Self {
        Self {
            mode: std::env::var("JELLYBEAN_GL_BENCH").is_ok_and(|v| v == "scroll"),
            exit: std::env::var_os("JELLYBEAN_GL_BENCH_EXIT").is_some(),
            step: Duration::from_millis(
                std::env::var("JELLYBEAN_GL_BENCH_STEP_MS")
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(67),
            ),
            phase: 0,
            since: Instant::now(),
            finished: false,
        }
    }

    fn active(&self) -> bool {
        self.mode && !self.finished
    }

    fn done(&self) -> bool {
        self.mode && self.phase == 4 && !self.finished
    }

    fn finish_once(&mut self) {
        self.finished = true;
    }

    fn step(&mut self, app: &mut App) {
        if !self.active() {
            return;
        }
        let waited = self.since.elapsed();
        match self.phase {
            0 => {
                if app.home.is_some()
                    && waited > Duration::from_millis(500)
                    && app.bench_open_library()
                {
                    self.phase = 1;
                    self.since = Instant::now();
                }
            }
            1 => {
                if let Some((_, total)) = app.lib_state()
                    && total > 0
                    && waited > Duration::from_millis(1500)
                {
                    perf::mark("bench_start", &total.to_string());
                    self.phase = 2;
                    self.since = Instant::now();
                }
            }
            2 | 3 if waited >= self.step => {
                self.since = Instant::now();
                let (card, _) = app.lib_state().unwrap_or((0, 0));
                let down = self.phase == 2;
                app.act(Action::Move(if down {
                    nav::Dir::Down
                } else {
                    nav::Dir::Up
                }));
                let (now, _) = app.lib_state().unwrap_or((0, 0));
                if now == card {
                    if down {
                        self.phase = 3;
                    } else {
                        perf::mark("bench_end", "");
                        self.phase = 4;
                    }
                }
            }
            _ => {}
        }
    }
}

/// `JELLYBEAN_GL_PAD=down,down,a,b`: a virtual SDL gamepad pressing these buttons, one every
/// 400 ms after a pause, so the gamepad path (SDL mapping, events, actions) runs without a
/// real device (`GL-P9`).
struct VirtualPad {
    joy: *mut sdl3::sys::joystick::SDL_Joystick,
    script: Vec<String>,
    next: usize,
    at: Instant,
    release: Option<(i32, Instant)>,
}

impl VirtualPad {
    fn from_env() -> Option<Self> {
        use sdl3::sys::joystick::*;
        let script = std::env::var("JELLYBEAN_GL_PAD").ok()?;
        let script: Vec<String> = script.split(',').map(|s| s.trim().to_owned()).collect();
        // SAFETY: plain SDL calls on the main thread after SDL is initialised.
        unsafe {
            let mut desc: SDL_VirtualJoystickDesc = std::mem::zeroed();
            desc.version = std::mem::size_of::<SDL_VirtualJoystickDesc>() as u32;
            desc.r#type = SDL_JOYSTICK_TYPE_GAMEPAD.0 as u16;
            desc.naxes = 6;
            desc.nbuttons = 15;
            desc.name = c"Virtual pad".as_ptr();
            let id = SDL_AttachVirtualJoystick(&desc);
            if id.0 == 0 {
                eprintln!("jellybean-gl: no virtual gamepad: {}", sdl3::get_error());
                return None;
            }
            let mut buf = [0 as c_char; 33];
            sdl3::sys::guid::SDL_GUIDToString(SDL_GetJoystickGUIDForID(id), buf.as_mut_ptr(), 33);
            let guid = std::ffi::CStr::from_ptr(buf.as_ptr())
                .to_string_lossy()
                .into_owned();
            let mapping = std::ffi::CString::new(format!(
                "{guid},Virtual pad,a:b0,b:b1,x:b2,y:b3,back:b4,guide:b5,start:b6,leftstick:b7,rightstick:b8,leftshoulder:b9,rightshoulder:b10,dpup:b11,dpdown:b12,dpleft:b13,dpright:b14,leftx:a0,lefty:a1,rightx:a2,righty:a3,lefttrigger:a4,righttrigger:a5"
            ))
            .unwrap_or_default();
            sdl3::sys::gamepad::SDL_SetGamepadMapping(id, mapping.as_ptr());
            let joy = SDL_OpenJoystick(id);
            let delay = std::env::var("JELLYBEAN_GL_PAD_DELAY")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(2500);
            Some(Self {
                joy,
                script,
                next: 0,
                at: Instant::now() + Duration::from_millis(delay),
                release: None,
            })
        }
    }

    /// Presses the next scripted button when it is due, and releases the last.
    fn tick(&mut self) {
        use sdl3::sys::joystick::{SDL_SetJoystickVirtualAxis, SDL_SetJoystickVirtualButton};
        let now = Instant::now();
        // SAFETY: the joystick was opened by `from_env` and lives as long as `self`.
        unsafe {
            if let Some((b, t)) = self.release {
                if now >= t {
                    if b >= 0 {
                        SDL_SetJoystickVirtualButton(self.joy, b, false);
                    } else {
                        SDL_SetJoystickVirtualAxis(self.joy, 1, 0);
                    }
                    self.release = None;
                }
                return;
            }
            if now < self.at || self.next >= self.script.len() {
                return;
            }
            let name = self.script[self.next].clone();
            self.next += 1;
            self.at = now + Duration::from_millis(450);
            if let Some(b) = button_index(&name) {
                let ok = SDL_SetJoystickVirtualButton(self.joy, b, true);
                perf::mark("pad_script", &format!("{name} {b} {ok}"));
                self.release = Some((b, now + Duration::from_millis(80)));
            } else if name == "stickdown" {
                SDL_SetJoystickVirtualAxis(self.joy, 1, 30000);
                self.release = Some((-1, now + Duration::from_millis(900)));
            }
        }
    }
}

fn button_index(name: &str) -> Option<i32> {
    use sdl3::sys::gamepad::*;
    Some(match name {
        "a" => SDL_GAMEPAD_BUTTON_SOUTH.0,
        "b" => SDL_GAMEPAD_BUTTON_EAST.0,
        "x" => SDL_GAMEPAD_BUTTON_WEST.0,
        "start" => SDL_GAMEPAD_BUTTON_START.0,
        "up" => SDL_GAMEPAD_BUTTON_DPAD_UP.0,
        "down" => SDL_GAMEPAD_BUTTON_DPAD_DOWN.0,
        "left" => SDL_GAMEPAD_BUTTON_DPAD_LEFT.0,
        "right" => SDL_GAMEPAD_BUTTON_DPAD_RIGHT.0,
        "lb" => SDL_GAMEPAD_BUTTON_LEFT_SHOULDER.0,
        "rb" => SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER.0,
        _ => return None,
    })
}

/// Whether the loop draws now. `woke` is a glib source that ran this turn (an answer from the
/// server, a picture fetched or decoded): what it brought has to reach the screen without an
/// input event (`GL-104`).
fn frame_due(woke: bool, dirty: bool, changed: bool, animating: bool, bench: bool) -> bool {
    woke || dirty || changed || animating || bench
}

#[cfg(test)]
mod tests {
    use super::*;
    use config::Fullscreen;

    #[test]
    fn an_answer_from_the_server_draws_a_frame_and_idle_does_not() {
        assert!(frame_due(true, false, false, false, false));
        assert!(frame_due(false, false, true, false, false));
        assert!(!frame_due(false, false, false, false, false));
    }

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    #[test]
    fn fullscreen_follows_the_flags_then_the_config_then_game_mode() {
        let none: &[String] = &[];
        let a = |s: &str| vec![s.to_owned()];
        assert!(!fullscreen_wanted(none, Fullscreen::Auto, &env(&[])));
        assert!(fullscreen_wanted(
            none,
            Fullscreen::Auto,
            &env(&[("SteamGameId", "1")])
        ));
        assert!(fullscreen_wanted(none, Fullscreen::Always, &env(&[])));
        assert!(!fullscreen_wanted(
            none,
            Fullscreen::Never,
            &env(&[("SteamGameId", "1")])
        ));
        assert!(fullscreen_wanted(
            &a("--fullscreen"),
            Fullscreen::Never,
            &env(&[])
        ));
        assert!(!fullscreen_wanted(
            &a("--windowed"),
            Fullscreen::Always,
            &env(&[("SteamGameId", "1")])
        ));
    }
}
