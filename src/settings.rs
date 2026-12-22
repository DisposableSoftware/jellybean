//! The settings screen (`SET-1` to `SET-10`): rows a controller can change, the values the
//! app reads while it runs, and the write-back to `config.ini`.

use crate::config::{self, Fullscreen, SubtitleMode};
use crate::screens::{self, Nav, OptionsFn};
use crate::{help, tracks, window};
use gtk::{gio, glib, prelude::*};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Mutex;

/// The settings as they are now: `config.ini` at start, then what the screen changed.
#[derive(Clone)]
pub struct Live {
    pub max_bitrate_mbps: u32,
    pub audio_language: String,
    pub subtitle_language: String,
    pub subtitles: SubtitleMode,
    pub fullscreen: Fullscreen,
    pub check_updates: bool,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<Live>> {
    LIVE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn live() -> Live {
    lock()
        .get_or_insert_with(|| {
            let c = config::get();
            Live {
                max_bitrate_mbps: c.max_bitrate_mbps,
                audio_language: c.audio_language.clone(),
                subtitle_language: c.subtitle_language.clone(),
                subtitles: c.subtitles,
                fullscreen: c.fullscreen,
                check_updates: c.check_updates,
            }
        })
        .clone()
}

pub fn track_prefs() -> tracks::Prefs {
    let l = live();
    tracks::Prefs {
        audio_language: l.audio_language,
        subtitle_language: l.subtitle_language,
        subtitles: l.subtitles,
    }
}

/// Stores `value` for `[section] key` in the live settings.
fn apply(key: &str, value: &str) {
    let mut l = live();
    match key {
        "max_bitrate" => l.max_bitrate_mbps = config::parse_max_bitrate(value),
        "audio_language" => l.audio_language = config::parse_language(value),
        "subtitle_language" => l.subtitle_language = config::parse_language(value),
        "subtitles" => {
            l.subtitles = match value {
                "off" => SubtitleMode::Off,
                "always" => SubtitleMode::Always,
                _ => SubtitleMode::Auto,
            }
        }
        "fullscreen" => {
            l.fullscreen = match value {
                "true" => Fullscreen::Always,
                "false" => Fullscreen::Never,
                _ => Fullscreen::Auto,
            }
        }
        "check" => l.check_updates = value == "true",
        _ => {}
    }
    *lock() = Some(l);
}

type Options = Vec<(String, String)>;

/// `options` with `current` as the selected one, added at the end when it is not in the list
/// (`SET-3`).
fn with_current(
    mut options: Options,
    current: &str,
    label: impl Fn(&str) -> String,
) -> (Options, usize) {
    let found = options
        .iter()
        .position(|(_, v)| v.eq_ignore_ascii_case(current));
    let idx = found.unwrap_or_else(|| {
        options.push((label(current), current.to_owned()));
        options.len() - 1
    });
    (options, idx)
}

fn pairs(list: &[(&str, &str)]) -> Options {
    list.iter()
        .map(|(l, v)| ((*l).to_owned(), (*v).to_owned()))
        .collect()
}

pub fn bitrate_options(current_mbps: u32) -> (Options, usize) {
    let mut o = vec![("Auto".to_owned(), "0".to_owned())];
    for n in [40, 20, 10, 8, 4, 2] {
        o.push((format!("{n} Mbps"), n.to_string()));
    }
    with_current(o, &current_mbps.to_string(), |v| format!("{v} Mbps"))
}

/// The languages the subtitle finder steps through (`PLAY-15`): Settings' list without `Server default`.
pub const SUBTITLE_SEARCH_LANGUAGES: [&str; 12] = [
    "eng", "fra", "deu", "spa", "ita", "por", "nld", "swe", "rus", "jpn", "kor", "zho",
];

pub fn language_options(current: &str) -> (Options, usize) {
    let mut o = vec![("Server default".to_owned(), "server".to_owned())];
    for code in SUBTITLE_SEARCH_LANGUAGES {
        o.push((tracks::language_name(code), code.to_owned()));
    }
    let current = if current.is_empty() {
        "server"
    } else {
        current
    };
    with_current(o, current, tracks::language_name)
}

pub fn subtitle_options(current: SubtitleMode) -> (Options, usize) {
    with_current(
        pairs(&[("Off", "off"), ("Auto", "auto"), ("Always", "always")]),
        current.as_str(),
        str::to_owned,
    )
}

pub fn fullscreen_options(current: Fullscreen) -> (Options, usize) {
    let v = match current {
        Fullscreen::Auto => "auto",
        Fullscreen::Always => "true",
        Fullscreen::Never => "false",
    };
    with_current(
        pairs(&[("Auto", "auto"), ("On", "true"), ("Off", "false")]),
        v,
        str::to_owned,
    )
}

pub fn on_off_options(current: bool) -> (Options, usize) {
    (
        pairs(&[("On", "true"), ("Off", "false")]),
        usize::from(!current),
    )
}

/// The index after moving `dir` places in a list of `len`, wrapping round (`SET-2`).
pub fn step(idx: usize, len: usize, dir: i32) -> usize {
    ((idx as i64 + i64::from(dir)).rem_euclid(len as i64)) as usize
}

type Adjust = Rc<dyn Fn(i32)>;

thread_local! {
    static ROWS: RefCell<Vec<(glib::WeakRef<gtk::Widget>, Adjust)>> = const { RefCell::new(Vec::new()) };
}

/// `left` and `right` on a focused settings row change its value (`SET-2`). False when the
/// focus is not on a row, so the key moves focus as usual.
pub fn adjust(focus: &gtk::Widget, dir: i32) -> bool {
    let found = ROWS.with(|rows| {
        let mut rows = rows.borrow_mut();
        rows.retain(|(w, _)| w.upgrade().is_some());
        rows.iter()
            .find(|(w, _)| w.upgrade().as_ref() == Some(focus))
            .map(|(_, f)| f.clone())
    });
    found.is_some_and(|f| {
        f(dir);
        true
    })
}

pub fn css(s: f64) -> String {
    let p = |n: f64| (n * s).round() as i32;
    format!(
        r#"
window.jellybean .settings-list {{ min-width: {w}px; }}
window.jellybean label.settings-heading {{ font-size: {t}px; font-weight: 800; color: @subtext0; margin-top: {g}px; margin-left: {room}px; }}
window.jellybean label.settings-line {{ color: @subtext0; margin: 0 {room}px; }}
window.jellybean button.setting-row {{ padding: 0 {bp}px; }}
window.jellybean button.setting-row label.setting-value {{ color: @subtext0; font-weight: 700; }}
window.jellybean button.setting-row.tv-focus label.setting-value {{ color: @text; }}
window.jellybean .help-group {{ margin-top: {g}px; }}
window.jellybean .help-row {{ padding: {cp}px {room}px; }}
window.jellybean label.help-keys {{ color: @subtext0; font-weight: 700; }}
window.jellybean scrolledwindow.tv-focus {{ outline: 0px solid transparent; box-shadow: none; }}
"#,
        w = p(760.0),
        t = p(20.0),
        g = p(16.0),
        room = p(16.0),
        bp = p(28.0),
        cp = p(8.0),
    )
}

fn open_here(nav: &Rc<Nav>) -> bool {
    nav.top_name().is_some_and(|n| n == "settings")
}

/// The settings screen on top of the others. Not twice, and not over the player (`SET-1`).
pub fn open(nav: &Rc<Nav>) {
    if nav.quit_open() || open_here(nav) || crate::player::is_open() {
        return;
    }
    let blocked = config::writable(&config::dir()).err();
    let status = gtk::Label::builder()
        .halign(gtk::Align::Start)
        .wrap(true)
        .max_width_chars(60)
        .css_classes(["settings-line"])
        .label(blocked.map(config::Blocked::reason).unwrap_or(""))
        .visible(blocked.is_some())
        .build();
    let list = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .css_classes(["focus-room", "settings-list"])
        .build();

    let row =
        |name: &str, section: &'static str, (options, idx): (Options, usize), key: &'static str| {
            setting_row(
                nav,
                &status,
                name,
                section,
                key,
                options,
                idx,
                blocked.is_none(),
            )
        };
    let heading = |text: &str| {
        list.append(
            &gtk::Label::builder()
                .label(text)
                .halign(gtk::Align::Start)
                .css_classes(["settings-heading"])
                .build(),
        )
    };
    let now = live();

    heading("Playback");
    list.append(&row(
        "Max bitrate",
        "playback",
        bitrate_options(now.max_bitrate_mbps),
        "max_bitrate",
    ));
    list.append(&row(
        "Audio language",
        "playback",
        language_options(&now.audio_language),
        "audio_language",
    ));
    list.append(&row(
        "Subtitle language",
        "playback",
        language_options(&now.subtitle_language),
        "subtitle_language",
    ));
    list.append(&row(
        "Subtitles",
        "playback",
        subtitle_options(now.subtitles),
        "subtitles",
    ));
    heading("Display");
    list.append(&row(
        "Fullscreen",
        "window",
        fullscreen_options(now.fullscreen),
        "fullscreen",
    ));
    heading("Help");
    let shortcuts = gtk::Button::builder()
        .css_classes(["setting-row"])
        .child(&name_value("Keyboard shortcuts", "", true))
        .build();
    shortcuts.connect_clicked(glib::clone!(
        #[strong]
        nav,
        move |_| help::open(&nav)
    ));
    list.append(&shortcuts);

    let any_server = !nav.shared.accounts.borrow().servers.is_empty();
    if any_server || nav.server().is_some() {
        heading("Account");
        let switch = action_row("Switch server");
        switch.connect_clicked(glib::clone!(
            #[strong]
            nav,
            move |_| nav.switch_server()
        ));
        list.append(&switch);
    }
    if nav.server().is_some() {
        let out = action_row("Sign out");
        out.connect_clicked(glib::clone!(
            #[strong]
            nav,
            move |_| if let Some(server) = nav.server() {
                screens::sign_out(&nav, &server);
            }
        ));
        list.append(&out);
    }

    heading("About");
    list.append(
        &gtk::Label::builder()
            .label(format!("Jellybean {}", env!("CARGO_PKG_VERSION")))
            .halign(gtk::Align::Start)
            .css_classes(["settings-line"])
            .build(),
    );
    list.append(&row(
        "Check for updates at start",
        "updates",
        on_off_options(now.check_updates),
        "check",
    ));
    list.append(&screens::update_row(nav));
    list.append(
        &gtk::Label::builder()
            .label("Colours: Catppuccin Mocha (catppuccin.com)")
            .halign(gtk::Align::Start)
            .css_classes(["settings-line"])
            .build(),
    );

    let scroller = gtk::ScrolledWindow::builder()
        .child(&list)
        .focusable(false)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    keep_in_view(list.upcast_ref(), &scroller.vadjustment(), &list);
    let page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .css_classes(["page-body"])
        .name("settings")
        .build();
    page.append(
        &gtk::Label::builder()
            .label("Settings")
            .halign(gtk::Align::Start)
            .css_classes(["title-2"])
            .build(),
    );
    page.append(&status);
    page.append(&scroller);
    nav.push(&page, Vec::new(), None);
    let focus = screens::first_focusable(page.upcast_ref());
    glib::idle_add_local_once(move || {
        if let Some(first) = focus {
            screens::focus_visibly(&first);
        }
    });
}

/// GTK scrolls a focused row just into view, which clips its outline and glow; keep 32 px
/// around it (`SET-10`).
fn keep_in_view(w: &gtk::Widget, adj: &gtk::Adjustment, list: &gtk::Box) {
    let mut child = w.first_child();
    while let Some(c) = child {
        if let Some(button) = c.downcast_ref::<gtk::Button>() {
            button.connect_has_focus_notify(glib::clone!(
                #[weak]
                adj,
                #[weak]
                list,
                move |b| {
                    if !b.has_focus() {
                        return;
                    }
                    let Some(r) = b.compute_bounds(&list) else {
                        return;
                    };
                    let (y, h, margin) = (f64::from(r.y()), f64::from(r.height()), 32.0);
                    if y - margin < adj.value() {
                        adj.set_value((y - margin).max(0.0));
                    } else if y + h + margin > adj.value() + adj.page_size() {
                        adj.set_value(y + h + margin - adj.page_size());
                    }
                }
            ));
        }
        keep_in_view(&c, adj, list);
        child = c.next_sibling();
    }
}

fn name_value(name: &str, value: &str, plain: bool) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    b.append(
        &gtk::Label::builder()
            .label(name)
            .halign(gtk::Align::Start)
            .hexpand(true)
            .css_classes(["heading"])
            .build(),
    );
    b.append(
        &gtk::Label::builder()
            .label(if plain { "›" } else { value })
            .css_classes(["setting-value"])
            .build(),
    );
    b
}

fn action_row(name: &str) -> gtk::Button {
    gtk::Button::builder()
        .css_classes(["setting-row"])
        .child(&name_value(name, "", true))
        .build()
}

fn shown(label: &str, writable: bool) -> String {
    if writable {
        format!("‹  {label}  ›")
    } else {
        label.to_owned()
    }
}

#[allow(clippy::too_many_arguments)]
fn setting_row(
    nav: &Rc<Nav>,
    status: &gtk::Label,
    name: &str,
    section: &'static str,
    key: &'static str,
    options: Options,
    idx: usize,
    writable: bool,
) -> gtk::Button {
    let value = gtk::Label::builder()
        .label(shown(&options[idx].0, writable))
        .css_classes(["setting-value"])
        .build();
    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    inner.append(
        &gtk::Label::builder()
            .label(name)
            .halign(gtk::Align::Start)
            .hexpand(true)
            .css_classes(["heading"])
            .build(),
    );
    inner.append(&value);
    let button = gtk::Button::builder()
        .css_classes(["setting-row"])
        .child(&inner)
        .build();
    let current = Rc::new(std::cell::Cell::new(idx));
    let change: Adjust = Rc::new(glib::clone!(
        #[strong]
        nav,
        #[weak]
        status,
        #[weak]
        value,
        move |dir| {
            if !writable {
                return;
            }
            let i = step(current.get(), options.len(), dir);
            current.set(i);
            let (label, stored) = options[i].clone();
            value.set_label(&shown(&label, true));
            apply(key, &stored);
            if key == "fullscreen"
                && let Some(w) = nav.window()
            {
                if window::should_fullscreen(live().fullscreen, &|k| std::env::var(k).ok()) {
                    w.fullscreen();
                } else {
                    w.unfullscreen();
                }
            }
            glib::spawn_future_local(async move {
                let dir = config::dir();
                let done =
                    gio::spawn_blocking(move || config::write_value(&dir, section, key, &stored))
                        .await;
                match done {
                    Ok(Ok(())) => status.set_label("Saved to config.ini"),
                    Ok(Err(e)) => status.set_label(&format!("Not saved: {e}")),
                    Err(_) => status.set_label("Not saved"),
                }
                status.set_visible(true);
            });
        }
    ));
    button.connect_clicked({
        let change = change.clone();
        move |_| change(1)
    });
    ROWS.with(|rows| {
        rows.borrow_mut()
            .push((button.clone().upcast::<gtk::Widget>().downgrade(), change));
    });
    button
}

/// The home screen's `options` list (`SET-9`).
pub fn home_options(nav: &Rc<Nav>) -> OptionsFn {
    let nav = nav.clone();
    Rc::new(move |_: &gtk::Widget| {
        let Some(window) = nav.window() else { return };
        let dialog = gtk::AlertDialog::builder()
            .message("Jellybean")
            .buttons(["Cancel", "Settings", "Keyboard shortcuts", "Switch server"])
            .default_button(1)
            .cancel_button(0)
            .modal(true)
            .build();
        let nav = nav.clone();
        dialog.choose(
            Some(&window),
            gio::Cancellable::NONE,
            move |answer| match answer {
                Ok(1) => open(&nav),
                Ok(2) => help::open(&nav),
                Ok(3) => nav.switch_server(),
                _ => {}
            },
        );
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(o: &(Options, usize)) -> Vec<&str> {
        o.0.iter().map(|(l, _)| l.as_str()).collect()
    }

    #[test]
    fn the_bitrate_list_has_auto_and_the_steps() {
        let o = bitrate_options(0);
        assert_eq!(
            labels(&o),
            [
                "Auto", "40 Mbps", "20 Mbps", "10 Mbps", "8 Mbps", "4 Mbps", "2 Mbps"
            ]
        );
        assert_eq!(o.1, 0);
        assert_eq!(bitrate_options(8).1, 4);
        let odd = bitrate_options(15);
        assert_eq!(
            odd.0[odd.1],
            ("15 Mbps".to_owned(), "15".to_owned()),
            "joins the list"
        );
        assert_eq!(odd.0.len(), 8);
    }

    #[test]
    fn languages_subtitles_and_fullscreen_start_on_the_current_value() {
        let o = language_options("");
        assert_eq!(
            (o.0[o.1].0.as_str(), o.0[o.1].1.as_str()),
            ("Server default", "server")
        );
        let o = language_options("jpn");
        assert_eq!(o.0[o.1].0, "Japanese");
        let o = language_options("xx");
        assert_eq!(o.0[o.1], ("XX".to_owned(), "xx".to_owned()));
        assert_eq!(subtitle_options(SubtitleMode::Always).1, 2);
        assert_eq!(fullscreen_options(Fullscreen::Never).1, 2);
        assert_eq!(on_off_options(true).1, 0);
        assert_eq!(on_off_options(false).1, 1);
    }

    #[test]
    fn a_list_wraps_round_both_ways() {
        assert_eq!(step(0, 3, 1), 1);
        assert_eq!(step(2, 3, 1), 0);
        assert_eq!(step(0, 3, -1), 2);
        assert_eq!(step(0, 2, 1), 1, "an on/off row toggles");
    }

    #[test]
    fn applying_a_value_changes_what_the_app_reads() {
        *lock() = Some(Live {
            max_bitrate_mbps: 0,
            audio_language: String::new(),
            subtitle_language: String::new(),
            subtitles: SubtitleMode::Auto,
            fullscreen: Fullscreen::Auto,
            check_updates: true,
        });
        apply("max_bitrate", "4");
        apply("subtitles", "off");
        apply("audio_language", "jpn");
        apply("subtitle_language", "server");
        let l = live();
        assert_eq!(l.max_bitrate_mbps, 4);
        assert_eq!(l.subtitles, SubtitleMode::Off);
        assert_eq!(
            (l.audio_language.as_str(), l.subtitle_language.as_str()),
            ("jpn", "")
        );
    }
}
