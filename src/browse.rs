//! Home, libraries and a title's page (`BRW-1` to `BRW-6`): a first, shallow cut.

use crate::accounts::Server;
use crate::homecache::{self, Rows};
use crate::imagecache;
use crate::jellyfin::{Error, Filter, Item, LibraryQuery, Sort};
use crate::player;
use crate::screens::{self, Nav};
use gtk::{gdk, gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::time::Duration;

/// Posters load at most this many at a time (`BRW-3`).
pub const POSTER_WORKERS: usize = 4;

/// A picture is asked for from the server only after this long on show (`PERF-4`).
const NETWORK_DELAY: Duration = Duration::from_millis(80);

/// Backdrops on landscape cards are fetched this wide (`LOOK-14`).
const CARD_BACKDROP_WIDTH: u32 = 640;

/// Backdrops behind a screen are fetched this wide (`LOOK-13`).
const HERO_BACKDROP_WIDTH: u32 = 1280;

/// A backdrop is fetched once the focus has rested this long (`LOOK-13`).
const HERO_DELAY: Duration = Duration::from_millis(150);

/// Decoded backdrops kept per screen (`PERF-13`).
const BACKDROP_CACHE: usize = 3;

/// The words on a card: title, year, and the letter shown until the poster arrives (`BRW-3`).
pub fn card_text(item: &Item) -> (String, String, String) {
    if item.kind == "Episode" {
        let title = match item.episode {
            Some(n) => format!("E{n} · {}", item.name),
            None => item.name.clone(),
        };
        let letter = item
            .name
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string());
        return (title, String::new(), letter.unwrap_or_default());
    }
    let year = item.year.map(|y| y.to_string()).unwrap_or_default();
    let letter = item
        .name
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default();
    (item.name.clone(), year, letter)
}

/// How far through a title the user is, for the bar on a card (`BRW-8`); nothing for a
/// watched title or one not started.
pub fn watched_fraction(item: &Item) -> Option<f64> {
    let total = item.minutes.filter(|m| *m > 0)? as f64 * 600_000_000.0;
    let f = item.position_ticks as f64 / total;
    (!item.played && f > 0.0).then_some(f.min(1.0))
}

/// `1979  ·  1 h 59 min  ·  Watched`, or nothing (`BRW-4`, `BRW-7`).
pub fn meta_line(item: &Item) -> String {
    let mut parts = Vec::new();
    if let Some(y) = item.year {
        parts.push(y.to_string());
    }
    if let Some(m) = item.minutes.filter(|m| *m > 0) {
        parts.push(if m >= 60 {
            format!("{} h {} min", m / 60, m % 60)
        } else {
            format!("{m} min")
        });
    }
    if item.played {
        parts.push("Watched".to_owned());
    }
    parts.join("  ·  ")
}

/// Which picture of an item to fetch for a card (`BRW-3`, `LOOK-14`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Art {
    Poster,
    Backdrop,
}

/// The picture on a landscape card: an episode's own still, else the item's backdrop, else
/// its poster, cropped (`LOOK-14`). Gives the item to ask for, the image tag and which picture.
pub fn landscape_art(item: &Item) -> Option<(String, String, Art)> {
    if item.kind != "Episode"
        && let (Some(id), Some(tag)) = (&item.backdrop_id, &item.backdrop_tag)
    {
        return Some((id.clone(), tag.clone(), Art::Backdrop));
    }
    item.poster_tag
        .as_ref()
        .map(|tag| (item.id.clone(), tag.clone(), Art::Poster))
}

/// A picture to fetch (`PERF-4`): the cache key, what to ask the server for, and the widgets
/// to fill.
struct PosterJob {
    key: String,
    id: String,
    tag: String,
    art: Art,
    width: u32,
    picture: glib::WeakRef<gtk::Picture>,
    letter: glib::WeakRef<gtk::Label>,
}

impl PosterJob {
    /// A card reused for another item, gone, or scrolled out of view no longer wants this
    /// picture (`PERF-4`); it asks again when it is shown.
    fn stale(&self) -> bool {
        self.picture
            .upgrade()
            .is_none_or(|p| p.widget_name() != self.key || !p.is_mapped())
    }
}

/// Wakes the poster dispatcher when a job arrives or one ends.
#[derive(Default)]
struct Wake {
    flag: Cell<bool>,
    waker: RefCell<Option<std::task::Waker>>,
}

impl Wake {
    fn notify(&self) {
        self.flag.set(true);
        if let Some(w) = self.waker.borrow_mut().take() {
            w.wake();
        }
    }

    async fn wait(&self) {
        std::future::poll_fn(|cx| {
            if self.flag.replace(false) {
                std::task::Poll::Ready(())
            } else {
                *self.waker.borrow_mut() = Some(cx.waker().clone());
                std::task::Poll::Pending
            }
        })
        .await
    }
}

/// Aborts the poster jobs still running when the screen they belong to is left (`BRW-6`).
#[derive(Default)]
struct Running(RefCell<HashMap<u64, glib::JoinHandle<()>>>);

impl Drop for Running {
    fn drop(&mut self) {
        for (_, h) in self.0.borrow_mut().drain() {
            h.abort();
        }
    }
}

/// Called when a card takes the focus (`LOOK-13`).
type FocusHook = Rc<dyn Fn(&Item)>;

/// What a screen needs to build cards and fetch their posters.
struct Ctx {
    nav: Rc<Nav>,
    server: Server,
    queue: RefCell<VecDeque<PosterJob>>,
    wake: Wake,
    dir: std::path::PathBuf,
    on_focus: RefCell<Option<FocusHook>>,
    backdrops: RefCell<imagecache::Recent<gdk::Texture>>,
    /// The widths to ask for posters and card backdrops at this window's scale (`PERF-13`).
    poster_width: u32,
    thumb_width: u32,
}

impl Ctx {
    /// Starts the poster dispatcher on the screen on top: leaving it cancels it (`BRW-6`).
    /// At most `POSTER_WORKERS` jobs run at once (`BRW-3`, `PERF-4`), and it sleeps when
    /// there is nothing to do.
    fn new(nav: &Rc<Nav>, server: &Server) -> Rc<Self> {
        let scale = nav.window().map_or(1.0, |w| {
            let h = if w.height() > 0 {
                w.height()
            } else {
                w.default_height()
            };
            crate::theme::scale_for(h) * f64::from(w.scale_factor())
        });
        let poster_width = imagecache::width_for(200.0, scale, 200, 400);
        let thumb_width = imagecache::width_for(288.0, scale, 300, CARD_BACKDROP_WIDTH);
        let ctx = Rc::new(Self {
            nav: nav.clone(),
            server: server.clone(),
            queue: RefCell::default(),
            wake: Wake::default(),
            dir: imagecache::dir(),
            on_focus: RefCell::default(),
            backdrops: RefCell::new(imagecache::Recent::new(BACKDROP_CACHE)),
            poster_width,
            thumb_width,
        });
        let c = ctx.clone();
        nav.spawn_on_top(async move {
            let running = Rc::new(Running::default());
            let mut next_id = 0u64;
            loop {
                while running.0.borrow().len() < POSTER_WORKERS {
                    let Some(job) = c.queue.borrow_mut().pop_front() else {
                        break;
                    };
                    if job.stale() {
                        continue;
                    }
                    next_id += 1;
                    let id = next_id;
                    let (c2, running2) = (c.clone(), running.clone());
                    let handle = glib::spawn_future_local(async move {
                        c2.fetch(job).await;
                        running2.0.borrow_mut().remove(&id);
                        c2.wake.notify();
                    });
                    running.0.borrow_mut().insert(id, handle);
                }
                c.wake.wait().await;
            }
        });
        ctx
    }

    /// The picture for a job: from disk, else from the server, then on show (`PERF-2`).
    async fn fetch(&self, job: PosterJob) {
        let Some(session) = &self.server.session else {
            return;
        };
        let mut texture = None;
        let on_disk = imagecache::read(&self.dir, &job.key).await;
        if job.stale() {
            return;
        }
        if let Some(bytes) = on_disk {
            texture = imagecache::decode(bytes).await;
            if texture.is_none() {
                imagecache::remove(&self.dir, &job.key).await;
            } else {
                crate::perf::mark("poster", "disk");
            }
        }
        if texture.is_none() {
            // A card scrolled past in a moment is gone before this wakes.
            glib::timeout_future(NETWORK_DELAY).await;
            if job.stale() {
                return;
            }
            let (addr, token) = (&self.server.address, &session.token);
            let client = &self.nav.shared.client;
            let got = match job.art {
                Art::Poster => {
                    client
                        .poster(addr, token, &job.id, &job.tag, job.width)
                        .await
                }
                Art::Backdrop => {
                    client
                        .backdrop(addr, token, &job.id, &job.tag, job.width)
                        .await
                }
            };
            if let Ok(bytes) = got
                && let Some(t) = imagecache::decode(bytes.clone()).await
            {
                texture = Some(t);
                crate::perf::mark("poster", "net");
                let (dir, key) = (self.dir.clone(), job.key.clone());
                glib::spawn_future_local(async move {
                    imagecache::write(&dir, &key, &bytes).await;
                    if imagecache::trim_due() {
                        imagecache::trim(&dir).await;
                    }
                });
            }
        }
        if let Some(t) = texture {
            imagecache::memory_put(&job.key, &t);
            if let Some(picture) = job.picture.upgrade()
                && picture.widget_name() == job.key
            {
                show_poster(&picture, job.letter.upgrade().as_ref(), &t);
            }
        }
    }

    /// Names the picture a card will show. It is asked for once the card is on show: a grid
    /// makes many cards that are never seen (`PERF-4`).
    fn register_art(
        &self,
        picture: &gtk::Picture,
        letter: &gtk::Label,
        art: Option<(String, String, Art)>,
    ) {
        picture.set_widget_name("");
        let Some((id, tag, art)) = art else { return };
        let width = match art {
            Art::Poster => self.poster_width,
            Art::Backdrop => self.thumb_width,
        };
        let kind = if art == Art::Poster { "p" } else { "b" };
        picture.set_widget_name(&imagecache::key(kind, &id, &tag, width));
        if picture.is_mapped() {
            self.want_poster(picture, letter);
        }
    }

    /// Shows the picture of a card from memory, or queues it (`PERF-4`).
    fn want_poster(&self, picture: &gtk::Picture, letter: &gtk::Label) {
        let key = picture.widget_name().to_string();
        if key.is_empty() || picture.paintable().is_some() {
            return;
        }
        if let Some(t) = imagecache::memory_get(&key) {
            show_poster(picture, Some(letter), &t);
            return;
        }
        let mut parts = key.splitn(4, '-');
        let (Some(kind), Some(id), Some(tag), Some(width)) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next().and_then(|w| w.parse::<u32>().ok()),
        ) else {
            return;
        };
        self.queue.borrow_mut().push_back(PosterJob {
            art: if kind == "b" {
                Art::Backdrop
            } else {
                Art::Poster
            },
            id: id.to_owned(),
            tag: tag.to_owned(),
            width,
            key,
            picture: picture.downgrade(),
            letter: letter.downgrade(),
        });
        self.wake.notify();
    }

    /// Asks for the picture when the card is shown (`PERF-4`).
    fn arm(self: &Rc<Self>, picture: &gtk::Picture, letter: &gtk::Label) {
        let (ctx, letter) = (self.clone(), letter.downgrade());
        picture.connect_map(move |p| {
            if let Some(l) = letter.upgrade() {
                ctx.want_poster(p, &l);
            }
        });
    }

    /// A card (`BRW-3`): poster over title and year; the letter stays when there is no poster.
    fn card(self: &Rc<Self>, item: &Item, open: impl Fn() + 'static) -> gtk::Button {
        self.card_with(item, None, open)
    }

    /// `card`, with the line under the title set (a search result names its series).
    fn card_with(
        self: &Rc<Self>,
        item: &Item,
        sub: Option<&str>,
        open: impl Fn() + 'static,
    ) -> gtk::Button {
        self.build_card(item, sub, false, open)
    }

    /// A 16:9 card with a progress bar over the picture (`LOOK-14`).
    fn landscape_card(self: &Rc<Self>, item: &Item, open: impl Fn() + 'static) -> gtk::Button {
        self.build_card(item, None, true, open)
    }

    fn build_card(
        self: &Rc<Self>,
        item: &Item,
        sub: Option<&str>,
        landscape: bool,
        open: impl Fn() + 'static,
    ) -> gtk::Button {
        let (title, year, letter) = card_text(item);
        let year = sub.map_or(year, str::to_owned);
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Cover)
            .css_classes(["poster-img"])
            .overflow(gtk::Overflow::Hidden)
            .build();
        // The tile sets the size of the card; the picture is laid over it and never measured, so a
        // square or wide picture cannot make its card taller or wider than the others.
        let tile = gtk::Box::builder()
            .css_classes([if landscape { "thumb" } else { "poster" }, "no-art"])
            .build();
        let initial = gtk::Label::builder()
            .label(letter)
            .css_classes(["poster-letter"])
            .build();
        let overlay = gtk::Overlay::builder().child(&tile).build();
        overlay.add_overlay(&picture);
        overlay.add_overlay(&initial);
        if item.played {
            overlay.add_overlay(
                &gtk::Label::builder()
                    .label("✓")
                    .halign(gtk::Align::End)
                    .valign(gtk::Align::Start)
                    .css_classes(["poster-check"])
                    .build(),
            );
        }
        let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        col.append(&overlay);
        if let Some(f) = watched_fraction(item) {
            let bar = gtk::ProgressBar::builder().fraction(f).build();
            if landscape {
                bar.add_css_class("thumb-progress");
                bar.set_valign(gtk::Align::End);
                overlay.add_overlay(&bar);
            } else {
                bar.add_css_class("card-progress");
                col.append(&bar);
            }
        }
        col.append(
            &gtk::Label::builder()
                .label(title)
                .halign(gtk::Align::Fill)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(1)
                .css_classes(["card-title"])
                .build(),
        );
        col.append(
            &gtk::Label::builder()
                .label(year)
                .halign(gtk::Align::Start)
                .css_classes(["card-sub"])
                .build(),
        );
        let button = gtk::Button::builder()
            .child(&col)
            .css_classes(["card"])
            .build();
        if landscape {
            // A grid hands a card the whole cell; the picture would be cropped to 3:1.
            button.set_halign(gtk::Align::Start);
        }
        button.connect_clicked(move |_| open());
        if let Some(hook) = self.on_focus.borrow().clone() {
            let focus = gtk::EventControllerFocus::new();
            let item = item.clone();
            focus.connect_enter(move |_| hook(&item));
            button.add_controller(focus);
        }
        let art = if landscape {
            landscape_art(item)
        } else {
            item.poster_tag
                .as_ref()
                .map(|tag| (item.id.clone(), tag.clone(), Art::Poster))
        };
        self.arm(&picture, &initial);
        self.register_art(&picture, &initial, art);
        button
    }
}

/// Lets a frame be drawn before the next decode, so four pictures that arrive together don't
/// hold up one key press (`PERF-7`).
async fn between_frames() {
    glib::timeout_future_with_priority(glib::Priority::DEFAULT_IDLE, Duration::from_millis(1))
        .await;
}

fn show_poster(picture: &gtk::Picture, letter: Option<&gtk::Label>, t: &gdk::Texture) {
    picture.set_paintable(Some(t));
    if let Some(tile) = picture
        .parent()
        .and_downcast::<gtk::Overlay>()
        .and_then(|o| o.child())
    {
        tile.remove_css_class("no-art");
    }
    if let Some(l) = letter {
        l.set_visible(false);
    }
}

fn status_label() -> gtk::Label {
    gtk::Label::builder()
        .wrap(true)
        .halign(gtk::Align::Start)
        .css_classes(["dim-label"])
        .build()
}

/// What a loading, empty or failed screen shows (`LOOK-17`, `LOOK-18`): skeleton cards while
/// the list loads, a panel when it is empty or the request failed. Holds weak references, so
/// closures can keep it without keeping the screen alive.
#[derive(Clone)]
struct Feedback {
    skeleton: glib::WeakRef<gtk::Box>,
    panel: glib::WeakRef<gtk::Box>,
    glyph: glib::WeakRef<gtk::Label>,
    title: glib::WeakRef<gtk::Label>,
    detail: glib::WeakRef<gtk::Label>,
    retry: glib::WeakRef<gtk::Button>,
    actions: glib::WeakRef<gtk::Box>,
}

/// What the skeleton imitates.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Poster,
    Landscape,
    Rows,
}

fn skeleton_card(landscape: bool) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 12);
    b.append(
        &gtk::Box::builder()
            .css_classes([
                "skeleton",
                if landscape {
                    "skeleton-thumb"
                } else {
                    "skeleton-poster"
                },
            ])
            .build(),
    );
    for _ in 0..2 {
        b.append(
            &gtk::Box::builder()
                .halign(gtk::Align::Start)
                .css_classes(["skeleton-line"])
                .build(),
        );
    }
    b
}

fn skeleton_strip(landscape: bool, n: usize) -> gtk::ScrolledWindow {
    let strip = gtk::Box::builder()
        .spacing(16)
        .css_classes(["focus-room"])
        .build();
    for _ in 0..n {
        strip.append(&skeleton_card(landscape));
    }
    // A scrolled window never asks for more width than the window has.
    gtk::ScrolledWindow::builder()
        .child(&strip)
        .hscrollbar_policy(gtk::PolicyType::External)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .focusable(false)
        .build()
}

impl Feedback {
    /// The widget to put on the screen, and the handle to drive it.
    fn new(shape: Shape) -> (gtk::Box, Self) {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let skeleton = gtk::Box::new(gtk::Orientation::Vertical, 24);
        match shape {
            Shape::Poster => skeleton.append(&skeleton_strip(false, 8)),
            Shape::Landscape => skeleton.append(&skeleton_strip(true, 5)),
            Shape::Rows => {
                skeleton.append(&skeleton_strip(true, 5));
                skeleton.append(&skeleton_strip(false, 8));
            }
        }
        skeleton.set_can_target(false);
        let glyph = gtk::Label::builder()
            .css_classes(["state-glyph"])
            .halign(gtk::Align::Center)
            .build();
        let title = gtk::Label::builder()
            .css_classes(["state-title"])
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        let detail = gtk::Label::builder()
            .css_classes(["state-detail"])
            .wrap(true)
            .max_width_chars(50)
            .justify(gtk::Justification::Center)
            .build();
        let retry = gtk::Button::builder()
            .label("Try again")
            .halign(gtk::Align::Center)
            .margin_top(12)
            .build();
        let panel = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(16)
            .halign(gtk::Align::Center)
            .margin_top(24)
            .css_classes(["state-panel"])
            .visible(false)
            .build();
        let actions = gtk::Box::builder()
            .spacing(16)
            .halign(gtk::Align::Center)
            .build();
        for w in [
            glyph.upcast_ref::<gtk::Widget>(),
            title.upcast_ref(),
            detail.upcast_ref(),
            retry.upcast_ref(),
            actions.upcast_ref(),
        ] {
            panel.append(w);
        }
        root.append(&skeleton);
        root.append(&panel);
        let fb = Self {
            skeleton: skeleton.downgrade(),
            panel: panel.downgrade(),
            glyph: glyph.downgrade(),
            title: title.downgrade(),
            detail: detail.downgrade(),
            retry: retry.downgrade(),
            actions: actions.downgrade(),
        };
        (root, fb)
    }

    /// Buttons that sit under `Try again` while the panel shows (`ACCT-21`).
    fn add_action(&self, button: &gtk::Button) {
        if let Some(a) = self.actions.upgrade() {
            a.append(button);
        }
    }

    fn retry_button(&self) -> Option<gtk::Button> {
        self.retry.upgrade()
    }

    fn show(&self, skeleton: bool, panel: bool) {
        if let Some(s) = self.skeleton.upgrade() {
            s.set_visible(skeleton);
        }
        if let Some(p) = self.panel.upgrade() {
            p.set_visible(panel);
        }
    }

    fn loading(&self) {
        self.show(true, false);
    }

    fn done(&self) {
        self.show(false, false);
    }

    fn say(&self, glyph: &str, error: bool, title: &str, detail: &str, retry: bool) {
        self.show(false, true);
        if let Some(g) = self.glyph.upgrade() {
            g.set_label(glyph);
            if error {
                g.add_css_class("error");
            } else {
                g.remove_css_class("error");
            }
        }
        if let Some(t) = self.title.upgrade() {
            t.set_label(title);
        }
        if let Some(d) = self.detail.upgrade() {
            d.set_label(detail);
            d.set_visible(!detail.is_empty());
        }
        if let Some(r) = self.retry.upgrade() {
            r.set_visible(retry);
            if retry {
                focus_later(&r);
            }
        }
    }

    /// `LOOK-18`: nothing to show.
    fn empty(&self, title: &str, detail: &str) {
        self.say("0", false, title, detail, false);
    }

    /// `LOOK-18`, `BRW-5`: the request failed.
    fn error(&self, title: &str) {
        self.say(
            "!",
            true,
            title,
            "Check that the server is running, then try again.",
            true,
        );
    }
}

fn page(content: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let sc = gtk::ScrolledWindow::builder()
        .child(content)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .hexpand(true)
        .vexpand(true)
        .focusable(false)
        .build();
    keep_page_focus_in_view(&sc, content.upcast_ref());
    sc
}

/// Where a page scrolls to when the focused widget sits at `y` (`h` tall) of its content: with
/// room around it, and all the way to the top when it is in the first band of focusable things,
/// so the heading or hero above it comes back (`LOOK-11`).
pub fn page_scroll_target(
    value: f64,
    view: f64,
    y: f64,
    h: f64,
    room: f64,
    first_y: Option<f64>,
) -> f64 {
    if first_y.is_some_and(|f| y <= f + 8.0) {
        return 0.0;
    }
    scroll_target(value, view, y, h, room)
}

/// A page follows the focus itself: GTK only scrolls until the widget touches the edge, and
/// never back to the top, so a page that was scrolled down stayed clipped when the focus came
/// back up.
pub(crate) fn keep_page_focus_in_view(sc: &gtk::ScrolledWindow, content: &gtk::Widget) {
    if let Some(vp) = sc.child().and_downcast::<gtk::Viewport>() {
        vp.set_scroll_to_focus(false);
    }
    let id: Rc<RefCell<Option<(gtk::Window, glib::SignalHandlerId)>>> = Rc::default();
    sc.connect_realize({
        let (id, content) = (id.clone(), content.downgrade());
        move |sc| {
            let Some(win) = sc.root().and_downcast::<gtk::Window>() else {
                return;
            };
            let (scw, content) = (sc.downgrade(), content.clone());
            let handler = win.connect_focus_widget_notify(move |win| {
                let (Some(sc), Some(content)) = (scw.upgrade(), content.upgrade()) else {
                    return;
                };
                let Some(focus) = gtk::prelude::GtkWindowExt::focus(win) else {
                    return;
                };
                if !focus.is_ancestor(&sc) {
                    return;
                }
                let Some(b) = focus.compute_bounds(&content) else {
                    return;
                };
                let first_y = screens::first_focusable(&content)
                    .and_then(|f| f.compute_bounds(&content))
                    .map(|r| f64::from(r.y()));
                let adj = sc.vadjustment();
                let to = page_scroll_target(
                    adj.value(),
                    adj.page_size(),
                    f64::from(b.y()),
                    f64::from(b.height()),
                    f64::from(FOCUS_ROOM),
                    first_y,
                );
                if (to - adj.value()).abs() > 0.5 {
                    adj.set_value(to);
                }
            });
            *id.borrow_mut() = Some((win, handler));
        }
    });
    sc.connect_unrealize(move |_| {
        if let Some((win, handler)) = id.borrow_mut().take() {
            win.disconnect(handler);
        }
    });
}

fn body() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(28)
        .css_classes(["page-body"])
        .build()
}

fn heading(text: &str, class: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .halign(gtk::Align::Start)
        .css_classes([class])
        .build()
}

/// A line of cards that scrolls sideways (`BRW-1`).
fn row(title: &str, cards: &[gtk::Button]) -> gtk::Box {
    let (r, strip, scroller) = row_shell(title);
    for c in cards {
        strip.append(c);
        watch_card(&scroller, &strip, c);
    }
    r
}

/// A row with no cards yet: the box, its strip and its scroller (`PERF-14`).
fn row_shell(title: &str) -> (gtk::Box, gtk::Box, gtk::ScrolledWindow) {
    // `focus-room` leaves space for the focus outline, which a scrolled window would otherwise clip.
    let strip = gtk::Box::builder()
        .spacing(16)
        .css_classes(["focus-room"])
        .build();
    let scroller = gtk::ScrolledWindow::builder()
        .child(&strip)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .focusable(false)
        .build();
    if let Some(vp) = scroller.child().and_downcast::<gtk::Viewport>() {
        vp.set_scroll_to_focus(false);
    }
    let r = gtk::Box::new(gtk::Orientation::Vertical, 0);
    r.append(&heading(title, "row-title"));
    r.append(&scroller);
    (r, strip, scroller)
}

/// Where a row scrolls to when `x..x+w` takes focus: the card with `room` px to spare on both
/// sides, or not at all when it already has that (`LOOK-11`). GTK's own scroll-to-focus moves
/// only until the card touches the edge, which cuts off its outline and glow.
pub fn scroll_target(value: f64, view: f64, x: f64, w: f64, room: f64) -> f64 {
    if x - room < value {
        (x - room).max(0.0)
    } else if x + w + room > value + view {
        x + w + room - view
    } else {
        value
    }
}

/// A row keeps the focused card whole, with room around it, instead of GTK's scroll-to-focus.
fn watch_card(scroller: &gtk::ScrolledWindow, strip: &gtk::Box, card: &gtk::Button) {
    {
        let focus = gtk::EventControllerFocus::new();
        let (scroller, strip, card2) = (scroller.downgrade(), strip.downgrade(), card.downgrade());
        focus.connect_enter(move |_| {
            let (Some(sc), Some(strip), Some(card)) =
                (scroller.upgrade(), strip.upgrade(), card2.upgrade())
            else {
                return;
            };
            let Some(b) = card.compute_bounds(&strip) else {
                return;
            };
            let adj = sc.hadjustment();
            let to = scroll_target(
                adj.value(),
                adj.page_size(),
                f64::from(b.x()),
                f64::from(b.width()),
                f64::from(FOCUS_ROOM),
            );
            if (to - adj.value()).abs() > 0.5 {
                adj.set_value(to);
            }
        });
        card.add_controller(focus);
    }
}

/// Room kept around a focused card in a row, in px: the outline and the glow (`LOOK-11`).
const FOCUS_ROOM: i32 = 16;

/// Focus, with the outline, once the screen is on show.
fn focus_later(w: &impl IsA<gtk::Widget>) {
    let w = w.clone().upcast::<gtk::Widget>();
    glib::timeout_add_local_once(Duration::from_millis(80), move || {
        screens::focus_visibly(&w)
    });
}

/// `BRW-5`: a failed request says so and offers to try again; a 401 asks to sign in.
fn failed(nav: &Rc<Nav>, server: &Server, e: &Error, fb: &Feedback) {
    if *e == Error::Unauthorized {
        screens::session_ended(nav, server);
        return;
    }
    fb.error(&e.describe(&server.name));
}

/// An overview as one run of text, at most `OVERVIEW_CHARS` long (`LOOK-13`). A label's line limit
/// counts wrapped lines, not paragraph breaks, so an overview with blank lines in it filled the screen.
pub fn tidy_overview(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= OVERVIEW_CHARS {
        return flat;
    }
    let cut: String = flat.chars().take(OVERVIEW_CHARS).collect();
    format!("{}…", cut.trim_end())
}

/// The most an overview shows before it is cut: more than the hero's two lines or the title
/// page's five can hold.
pub const OVERVIEW_CHARS: usize = 600;

/// The line under a title in the hero and on a title page (`LOOK-13`).
pub fn hero_meta(item: &Item) -> String {
    if item.kind == "Episode" {
        let mut parts = Vec::new();
        if !item.series_name.is_empty() {
            parts.push(item.series_name.clone());
        }
        match (item.season, item.episode) {
            (Some(s), Some(e)) => parts.push(format!("S{s} E{e}")),
            (None, Some(e)) => parts.push(format!("E{e}")),
            _ => {}
        }
        let line = meta_line(item);
        if !line.is_empty() {
            parts.push(line);
        }
        return parts.join("  ·  ");
    }
    if item.kind == "Series" {
        let line = meta_line(item);
        return if line.is_empty() {
            "Series".to_owned()
        } else {
            format!("Series  ·  {line}")
        };
    }
    if item.is_folder && item.kind != "Movie" {
        return "Library".to_owned();
    }
    let mut line = meta_line(item);
    if !item.rating.is_empty() {
        line = if line.is_empty() {
            item.rating.clone()
        } else {
            format!("{line}  ·  {}", item.rating)
        };
    }
    line
}

/// The chips on a title page: year, run time, rating, watched (`LOOK-15`), each with its class.
pub fn chips(item: &Item) -> Vec<(String, &'static str)> {
    let mut out = Vec::new();
    if let Some(y) = item.year {
        out.push((y.to_string(), "chip"));
    }
    if let Some(m) = item.minutes.filter(|m| *m > 0) {
        let t = if m >= 60 {
            format!("{} h {} min", m / 60, m % 60)
        } else {
            format!("{m} min")
        };
        out.push((t, "chip"));
    }
    if !item.rating.is_empty() {
        out.push((item.rating.clone(), "chip-rating"));
    }
    if item.played {
        out.push(("Watched".to_owned(), "chip-watched"));
    }
    out
}

/// The wide picture for `id`, from the screen's cache or the server (`LOOK-13`).
async fn fetch_backdrop(ctx: &Rc<Ctx>, id: &str, tag: &str) -> Option<gdk::Texture> {
    if let Some(t) = ctx.backdrops.borrow_mut().get(id) {
        return Some(t);
    }
    let session = ctx.server.session.as_ref()?;
    // The disk cache serves it without a request; the decode waits for a frame to be
    // drawn, as a poster's does (`PERF-2`, `PERF-4`).
    let key = imagecache::key("b", id, tag, HERO_BACKDROP_WIDTH);
    let mut texture = None;
    if let Some(bytes) = imagecache::read(&ctx.dir, &key).await {
        texture = imagecache::decode(bytes).await;
    }
    if texture.is_none() {
        let bytes = ctx
            .nav
            .shared
            .client
            .backdrop(
                &ctx.server.address,
                &session.token,
                id,
                tag,
                HERO_BACKDROP_WIDTH,
            )
            .await
            .ok()?;
        texture = Some(imagecache::decode(bytes.clone()).await?);
        let dir = ctx.dir.clone();
        glib::spawn_future_local(async move {
            imagecache::write(&dir, &key, &bytes).await;
        });
    }
    let texture = texture?;
    ctx.backdrops.borrow_mut().put(id, texture.clone());
    Some(texture)
}

/// The art behind the home screen and its words, which follow the focus (`LOOK-13`). The
/// words change at once; the picture follows once the focus has rested for `HERO_DELAY`.
struct Hero {
    ctx: std::rc::Weak<Ctx>,
    picture: glib::WeakRef<gtk::Picture>,
    title: glib::WeakRef<gtk::Label>,
    meta: glib::WeakRef<gtk::Label>,
    overview: glib::WeakRef<gtk::Label>,
    ticket: Cell<u32>,
    current: RefCell<Option<String>>,
}

impl Hero {
    fn show(self: &Rc<Self>, item: &Item) {
        let set = |l: &glib::WeakRef<gtk::Label>, text: &str| {
            if let Some(l) = l.upgrade() {
                l.set_label(text);
            }
        };
        set(&self.title, &item.name);
        set(&self.meta, &hero_meta(item));
        set(&self.overview, &tidy_overview(&item.overview));
        let want = item.backdrop_id.clone();
        if *self.current.borrow() == want {
            return;
        }
        *self.current.borrow_mut() = want.clone();
        let Some(picture) = self.picture.upgrade() else {
            return;
        };
        picture.remove_css_class("shown");
        let ticket = self.ticket.get() + 1;
        self.ticket.set(ticket);
        let Some(id) = want else { return };
        let tag = item.backdrop_tag.clone().unwrap_or_default();
        let (hero, ctx) = (self.clone(), self.ctx.upgrade());
        glib::timeout_add_local_once(HERO_DELAY, move || {
            let Some(ctx) = ctx else { return };
            if hero.ticket.get() != ticket {
                return;
            }
            let h = hero.clone();
            ctx.nav.clone().spawn_on_top(async move {
                let texture = fetch_backdrop(&ctx, &id, &tag).await;
                if h.ticket.get() != ticket {
                    return;
                }
                if let (Some(t), Some(p)) = (texture, h.picture.upgrade()) {
                    p.set_paintable(Some(&t));
                    p.add_css_class("shown");
                }
            });
        });
    }
}

// ---- home (BRW-1) ------------------------------------------------------------------

/// The hero's three labels, with the art under them (`LOOK-13`).
struct HeroWidgets {
    art: gtk::Picture,
    text: gtk::Box,
    title: gtk::Label,
    meta: gtk::Label,
    overview: gtk::Label,
}

fn hero_widgets() -> HeroWidgets {
    let art = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .css_classes(["hero-art"])
        .can_target(false)
        .build();
    let title = gtk::Label::builder()
        .halign(gtk::Align::Start)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["hero-title"])
        .build();
    let meta = gtk::Label::builder()
        .halign(gtk::Align::Start)
        .css_classes(["hero-meta"])
        .build();
    let overview = gtk::Label::builder()
        .halign(gtk::Align::Start)
        .xalign(0.0)
        .wrap(true)
        .lines(2)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(80)
        .css_classes(["hero-overview"])
        .build();
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .valign(gtk::Align::Start)
        .css_classes(["hero-text"])
        .build();
    text.append(&title);
    text.append(&meta);
    text.append(&overview);
    HeroWidgets {
        art,
        text,
        title,
        meta,
        overview,
    }
}

/// `art`, a `scrim` over it, and `content` on top (`LOOK-13`, `LOOK-15`).
fn over_art(art: &gtk::Picture, scrim: &str, content: &impl IsA<gtk::Widget>) -> gtk::Overlay {
    let overlay = gtk::Overlay::builder().child(art).build();
    overlay.add_overlay(
        &gtk::Box::builder()
            .css_classes([scrim])
            .can_target(false)
            .build(),
    );
    overlay.add_overlay(content);
    overlay
}

pub fn home(nav: &Rc<Nav>, server: &Server) {
    crate::perf::mark("home_open", "");
    let user = server
        .session
        .as_ref()
        .map(|s| s.user_name.clone())
        .unwrap_or_default();
    let (feedback, fb) = Feedback::new(Shape::Rows);
    let rows = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let bottom = gtk::Box::builder()
        .spacing(20)
        .margin_top(16)
        .css_classes(["focus-room"])
        .build();
    let out = gtk::Button::with_label("Sign out");
    let settings_button = gtk::Button::with_label("Settings");
    let servers = gtk::Button::with_label("Switch server");
    let panel_servers = gtk::Button::with_label("Switch server");
    let panel_settings = gtk::Button::with_label("Settings");
    fb.add_action(&panel_servers);
    fb.add_action(&panel_settings);
    let update = screens::update_button(nav);
    bottom.append(&out);
    bottom.append(&servers);
    bottom.append(&settings_button);
    bottom.append(&update);
    nav.set_server(server);
    bottom.append(
        &gtk::Label::builder()
            .label(format!("{}  ·  {user}", server.name))
            .valign(gtk::Align::Center)
            .css_classes(["dim-label"])
            .build(),
    );
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.add_css_class("page-x");
    column.append(&feedback);
    column.append(&rows);
    column.append(&bottom);
    let hw = hero_widgets();
    let main = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .hexpand(true)
        .vexpand(true)
        .build();
    main.append(&hw.text);
    main.append(&page(&column));
    let note = status_label();
    note.set_visible(false);
    column.append(&note);
    let options_slot: Slot<screens::OptionsFn> = Rc::default();
    let options: screens::OptionsFn = Rc::new({
        let slot = options_slot.clone();
        move |focus| {
            let cb = slot.borrow().clone();
            if let Some(cb) = cb {
                cb(focus);
            }
        }
    });
    nav.push(
        &over_art(&hw.art, "scrim", &main),
        Vec::new(),
        Some(options),
    );
    for b in [&settings_button, &panel_settings] {
        b.connect_clicked(glib::clone!(
            #[strong]
            nav,
            move |_| crate::settings::open(&nav)
        ));
    }
    panel_servers.connect_clicked(glib::clone!(
        #[strong]
        nav,
        move |_| nav.switch_server()
    ));
    let ctx = Ctx::new(nav, server);
    let hero = Rc::new(Hero {
        ctx: Rc::downgrade(&ctx),
        picture: hw.art.downgrade(),
        title: hw.title.downgrade(),
        meta: hw.meta.downgrade(),
        overview: hw.overview.downgrade(),
        ticket: Cell::new(0),
        current: RefCell::new(None),
    });
    *ctx.on_focus.borrow_mut() = Some(Rc::new(move |it| hero.show(it)));
    let view = Rc::new(HomeView {
        rows: rows.clone(),
        shown: RefCell::default(),
        cards: RefCell::default(),
        build: RefCell::default(),
        resumable: RefCell::default(),
    });
    *options_slot.borrow_mut() = Some(Rc::new({
        let (view, ctx, note) = (view.clone(), ctx.clone(), note.downgrade());
        let fallback = crate::settings::home_options(&ctx.nav);
        move |focus| {
            if !card_options(&ctx, &view, &note, focus) {
                fallback(focus);
            }
        }
    }));

    out.connect_clicked(glib::clone!(
        #[strong]
        nav,
        #[strong]
        server,
        move |_| screens::sign_out(&nav, &server)
    ));
    servers.connect_clicked(glib::clone!(
        #[strong]
        nav,
        move |_| nav.switch_server()
    ));

    // The last home screen, from disk, before the server has answered (`PERF-9`).
    nav.spawn_on_top(glib::clone!(
        #[strong]
        ctx,
        #[strong]
        view,
        #[strong]
        fb,
        async move {
            if let Some(cached) = homecache::read(&ctx.server.id).await
                && view.shown.borrow().is_none()
            {
                fb.done();
                view.show(&ctx, &cached);
                crate::perf::mark("home_cached", "");
            }
        }
    ));

    let load: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[strong]
        ctx,
        #[strong]
        fb,
        #[strong]
        view,
        move || {
            if view.shown.borrow().is_none() {
                fb.loading();
            }
            ctx.nav.clone().spawn_on_top(glib::clone!(
                #[strong]
                ctx,
                #[strong]
                fb,
                #[strong]
                view,
                async move {
                    refresh_home(&ctx, &view, &fb).await;
                }
            ));
        }
    ));
    if let Some(retry) = fb.retry_button() {
        retry.connect_clicked({
            let load = load.clone();
            move |_| load()
        });
    }
    load();
}

type Request<'a> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<Item>, Error>> + 'a>>;

/// Runs the requests together and gives their answers in the same order (`PERF-8`). Dropping
/// the future drops every request.
async fn join_all(mut requests: Vec<Request<'_>>) -> Vec<Result<Vec<Item>, Error>> {
    let mut done: Vec<Option<Result<Vec<Item>, Error>>> = requests.iter().map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut waiting = false;
        for (req, slot) in requests.iter_mut().zip(done.iter_mut()) {
            if slot.is_none() {
                match req.as_mut().poll(cx) {
                    std::task::Poll::Ready(v) => *slot = Some(v),
                    std::task::Poll::Pending => waiting = true,
                }
            }
        }
        if waiting {
            std::task::Poll::Pending
        } else {
            std::task::Poll::Ready(())
        }
    })
    .await;
    done.into_iter().flatten().collect()
}

/// The rows on show, and the cards in each, so a refresh can keep the focus where it was.
struct HomeView {
    rows: gtk::Box,
    shown: RefCell<Option<Rows>>,
    cards: RefCell<Vec<Vec<gtk::Button>>>,
    build: RefCell<Option<glib::JoinHandle<()>>>,
    /// The cards of Continue Watching (true) and Next Up (false), for `options` (`BRW-14`).
    resumable: RefCell<Vec<(glib::WeakRef<gtk::Button>, Item, bool)>>,
}

impl Drop for HomeView {
    fn drop(&mut self) {
        if let Some(h) = self.build.borrow_mut().take() {
            h.abort();
        }
    }
}

/// Cards made between two frames (`PERF-14`).
const CARDS_PER_FRAME: usize = 4;

/// A card of the home rows, made when its turn comes.
enum Spec {
    Landscape(Item),
    Poster(Item),
    Search,
    Library(Item),
}

impl Spec {
    fn make(&self, c: &Rc<Ctx>) -> gtk::Button {
        match self {
            Spec::Landscape(it) => resume_card(c, it),
            Spec::Poster(it) => open_item_card(c, it),
            Spec::Search => search_card(c),
            Spec::Library(it) => library_card(c, it),
        }
    }
}

impl HomeView {
    /// Draws the rows a few cards at a time, with a frame between (`PERF-14`). The first
    /// time they go straight on screen and the focus takes the first card as it appears; a
    /// refresh is built off screen and swapped in, the focus staying on the same place in
    /// the same row when it was in them (`PERF-9`).
    fn show(self: &Rc<Self>, c: &Rc<Ctx>, data: &Rows) {
        if let Some(h) = self.build.borrow_mut().take() {
            h.abort();
        }
        let first = self.cards.borrow().is_empty();
        self.resumable.borrow_mut().clear();
        *self.shown.borrow_mut() = Some(data.clone());
        let mut plan: Vec<(&'static str, Vec<Spec>)> = Vec::new();
        let list = |items: &[Item], f: fn(Item) -> Spec| items.iter().cloned().map(f).collect();
        if !data.resume.is_empty() {
            plan.push(("Continue Watching", list(&data.resume, Spec::Landscape)));
        }
        if !data.next_up.is_empty() {
            plan.push(("Next Up", list(&data.next_up, Spec::Landscape)));
        }
        if !data.latest.is_empty() {
            plan.push(("Recently Added", list(&data.latest, Spec::Poster)));
        }
        let mut libs = vec![Spec::Search];
        libs.extend(data.views.iter().cloned().map(Spec::Library));
        plan.push(("Libraries", libs));
        let (view, c) = (self.clone(), c.clone());
        let handle = glib::spawn_future_local(async move {
            let target = if first {
                while let Some(child) = view.rows.first_child() {
                    view.rows.remove(&child);
                }
                view.rows.clone()
            } else {
                gtk::Box::new(gtk::Orientation::Vertical, 0)
            };
            let mut built: Vec<Vec<gtk::Button>> = Vec::new();
            let mut focused = false;
            for (title, specs) in plan {
                let (r, strip, scroller) = row_shell(title);
                target.append(&r);
                built.push(Vec::new());
                for chunk in specs.chunks(CARDS_PER_FRAME) {
                    for spec in chunk {
                        let card = spec.make(&c);
                        if let Some(r) = match (title, spec) {
                            ("Continue Watching", Spec::Landscape(it)) => Some((it, true)),
                            ("Next Up", Spec::Landscape(it)) => Some((it, false)),
                            _ => None,
                        } {
                            view.resumable
                                .borrow_mut()
                                .push((card.downgrade(), r.0.clone(), r.1));
                        }
                        strip.append(&card);
                        watch_card(&scroller, &strip, &card);
                        if first && !focused {
                            focused = true;
                            focus_later(&card);
                        }
                        if let Some(last) = built.last_mut() {
                            last.push(card);
                        }
                    }
                    if first {
                        *view.cards.borrow_mut() = built.clone();
                    }
                    between_frames().await;
                }
            }
            if first {
                return;
            }
            let focus = view
                .rows
                .root()
                .and_downcast::<gtk::Window>()
                .and_then(|w| gtk::prelude::GtkWindowExt::focus(&w));
            let keep = focus.and_then(|f| {
                view.cards.borrow().iter().enumerate().find_map(|(r, row)| {
                    row.iter()
                        .position(|b| b.upcast_ref::<gtk::Widget>() == &f)
                        .map(|i| (r, i))
                })
            });
            while let Some(child) = view.rows.first_child() {
                view.rows.remove(&child);
            }
            while let Some(child) = target.first_child() {
                target.remove(&child);
                view.rows.append(&child);
            }
            let to = keep
                .and_then(|(r, i)| built.get(r).and_then(|row| row.get(i)))
                .or_else(|| built.first().and_then(|row| row.first()))
                .cloned();
            *view.cards.borrow_mut() = built;
            if let Some(t) = to {
                focus_later(&t);
            }
        });
        *self.build.borrow_mut() = Some(handle);
    }
}

/// Asks the server for every row, and the session check, at once (`PERF-8`); a refresh that
/// changes nothing leaves the screen alone (`PERF-9`).
async fn refresh_home(c: &Rc<Ctx>, view: &Rc<HomeView>, fb: &Feedback) {
    let Some(session) = c.server.session.clone() else {
        return;
    };
    let (addr, token, uid) = (&c.server.address, &session.token, &session.user_id);
    let client = &c.nav.shared.client;
    let mut answers = join_all(vec![
        Box::pin(client.resume(addr, token, uid)),
        Box::pin(client.views(addr, token, uid)),
        Box::pin(client.next_up(addr, token, uid)),
        Box::pin(client.latest(addr, token, uid)),
        Box::pin(async { client.check_session(addr, token).await.map(|()| Vec::new()) }),
    ])
    .await;
    if answers
        .iter()
        .any(|a| matches!(a, Err(Error::Unauthorized)))
    {
        screens::session_ended(&c.nav, &c.server);
        return;
    }
    let _ = answers.pop();
    let (latest, next_up, views, resume) = (
        answers.pop().unwrap_or(Ok(Vec::new())),
        answers.pop().unwrap_or(Ok(Vec::new())),
        answers.pop().unwrap_or(Ok(Vec::new())),
        answers.pop().unwrap_or(Ok(Vec::new())),
    );
    // The two rows that were always there decide whether the refresh worked; a server
    // without Next Up or Latest just leaves those rows out.
    let (resume, views) = match (resume, views) {
        (Ok(r), Ok(v)) => (r, v),
        (Err(e), _) | (_, Err(e)) => {
            failed(&c.nav, &c.server, &e, fb);
            return;
        }
    };
    let data = Rows {
        resume,
        next_up: next_up.unwrap_or_default(),
        latest: latest.unwrap_or_default(),
        views,
    };
    fb.done();
    if view.shown.borrow().as_ref() != Some(&data) {
        view.show(c, &data);
        homecache::write(&c.server.id, &data).await;
    }
    crate::perf::mark("home_content", "");
}
fn open_item_card(c: &Rc<Ctx>, item: &Item) -> gtk::Button {
    let (ctx, it) = (c.clone(), item.clone());
    c.card(item, move || open_item(&ctx, &it))
}

/// A Continue Watching card: landscape, with the progress bar (`LOOK-14`).
fn resume_card(c: &Rc<Ctx>, item: &Item) -> gtk::Button {
    let (ctx, it) = (c.clone(), item.clone());
    c.landscape_card(item, move || open_item(&ctx, &it))
}

/// A series opens its seasons (`BRW-8`); anything else its page (`BRW-4`).
fn open_item(ctx: &Rc<Ctx>, item: &Item) {
    if item.kind == "Series" {
        series_page(ctx, item);
    } else if item.kind == "BoxSet" {
        library(&ctx.nav, &ctx.server, item);
    } else {
        item_page(ctx, item);
    }
}

/// The first card of the Libraries row opens search (`BRW-10`).
fn search_card(c: &Rc<Ctx>) -> gtk::Button {
    let ctx = c.clone();
    let item = Item {
        id: "search".into(),
        name: "Search".into(),
        overview: "Find a title, a series or an episode.".into(),
        is_folder: true,
        ..Item::default()
    };
    c.card(&item, move || search(&ctx.nav, &ctx.server))
}

fn library_card(c: &Rc<Ctx>, lib: &Item) -> gtk::Button {
    let (ctx, it) = (c.clone(), lib.clone());
    c.card(lib, move || library(&ctx.nav, &ctx.server, &it))
}

// ---- a library (BRW-2, PERF-5, PERF-6) ---------------------------------------------

/// A card within this many places of the end asks for the next page (`PERF-5`).
const NEAR_END: u32 = 40;

/// The call that asks for the next page, set once the library screen is built.
type LoadMore = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

/// Where a library is in its pages.
struct Pages {
    total: Cell<u64>,
    loading: Cell<bool>,
}

fn item_in(list_item: &gtk::ListItem) -> Option<Item> {
    let obj = list_item.item()?.downcast::<glib::BoxedAnyObject>().ok()?;
    let item = obj.borrow::<Item>().clone();
    Some(item)
}

/// `#` for a name that starts with a digit or a symbol, else its capital letter (`BRW-12`).
pub fn letter_of(name: &str) -> char {
    match name.trim_start().chars().next() {
        Some(c) if c.is_ascii_alphabetic() => c.to_ascii_uppercase(),
        _ => '#',
    }
}

/// The letter a jump goes to from `cur`, in the order the list runs (`BRW-12`); none at the end.
pub fn step_letter(cur: char, descending: bool, forward: bool) -> Option<char> {
    let letters: Vec<char> = std::iter::once('#').chain('A'..='Z').collect();
    let at = letters.iter().position(|l| *l == cur)?;
    let up = forward != descending;
    if up {
        letters.get(at + 1).copied()
    } else {
        at.checked_sub(1).map(|i| letters[i])
    }
}

/// The value after `cur`, the last wrapping to the first (`BRW-11`).
pub fn next_choice<T: Copy + PartialEq>(all: &[T], cur: T) -> T {
    let at = all.iter().position(|v| *v == cur).unwrap_or(0);
    all[(at + 1) % all.len()]
}

pub fn order_label(sort: Sort, descending: bool) -> &'static str {
    match (sort, descending) {
        (Sort::Name, false) => "A to Z",
        (Sort::Name, true) => "Z to A",
        (_, true) => "Newest first",
        (_, false) => "Oldest first",
    }
}

type Shoulder = (glib::WeakRef<gtk::Widget>, Rc<dyn Fn(i32)>);
type Slot<T> = Rc<RefCell<Option<T>>>;

thread_local! {
    /// The sort and filter of each library, kept until the app closes (`BRW-11`).
    static REMEMBERED: RefCell<HashMap<String, LibraryQuery>> = RefCell::default();
    /// The jump of the library on show: its screen and what a shoulder button does (`BRW-12`).
    static SHOULDER: RefCell<Option<Shoulder>> = const { RefCell::new(None) };
    /// The grid and the bar of the library on show, for `up` and `down` between them (`BRW-11`).
    static BAR: RefCell<Option<(glib::WeakRef<gtk::GridView>, glib::WeakRef<gtk::Box>)>> =
        const { RefCell::new(None) };
}

/// `next` (1) and `previous` (-1) outside the player: a letter jump in the library on show.
pub fn shoulder(direction: i32) {
    let cb = SHOULDER.with(|s| {
        s.borrow()
            .as_ref()
            .filter(|(w, _)| w.upgrade().is_some_and(|w| w.is_mapped()))
            .map(|(_, cb)| cb.clone())
    });
    if let Some(cb) = cb {
        cb(direction);
    }
}

/// The grid and the focused card's cell: its position in the model, the cell and its top edge
/// in the grid's coordinates.
struct GridFocus {
    grid: gtk::GridView,
    pos: u32,
    cell: gtk::Widget,
    cell_y: f64,
    columns: u32,
}

fn grid_focus() -> Option<GridFocus> {
    let (grid, _) = BAR.with(|b| b.borrow().clone())?;
    let grid = grid.upgrade().filter(|g| g.is_mapped())?;
    let focus = grid
        .root()
        .and_downcast::<gtk::Window>()
        .and_then(|w| gtk::prelude::GtkWindowExt::focus(&w))
        .filter(|f| f.is_ancestor(&grid))?;
    let grid_widget: &gtk::Widget = grid.upcast_ref();
    let mut at = Some(focus);
    let mut pos = None;
    let mut found = None;
    while let Some(w) = at {
        if let Some(p) = w.widget_name().strip_prefix(CELL_NAME) {
            pos = p.parse::<u32>().ok();
        }
        if w.parent().as_ref() == Some(grid_widget) {
            let y = w
                .compute_bounds(grid_widget)
                .map_or(0.0, |b| f64::from(b.y()));
            found = Some((w, y));
            break;
        }
        at = w.parent();
    }
    let (cell, cell_y) = found?;
    // The row of the focus may be the short last one, so the widest row on show counts.
    let mut rows: Vec<(f64, u32)> = Vec::new();
    let mut c = grid.first_child();
    while let Some(w) = c {
        if let Some(b) = w.compute_bounds(grid_widget).filter(|_| w.is_mapped()) {
            let y = f64::from(b.y());
            match rows.iter_mut().find(|(ry, _)| (ry - y).abs() < 2.0) {
                Some(r) => r.1 += 1,
                None => rows.push((y, 1)),
            }
        }
        c = w.next_sibling();
    }
    let columns = rows.iter().map(|r| r.1).max().unwrap_or(1);
    Some(GridFocus {
        grid,
        pos: pos?,
        cell,
        cell_y,
        columns: columns.max(1),
    })
}

/// `down` from the bar goes to the first card, and `up` from the first row of the library (not
/// of the view) to the bar (`BRW-11`, `BRW-16`). True when the key was used.
pub fn library_bar_focus(direction: gtk::DirectionType) -> bool {
    let Some((grid, bar)) = BAR.with(|b| b.borrow().clone()) else {
        return false;
    };
    let (Some(grid), Some(bar)) = (grid.upgrade(), bar.upgrade()) else {
        return false;
    };
    if !grid.is_mapped() {
        return false;
    }
    match direction {
        gtk::DirectionType::Up => {
            if grid_focus().is_none_or(|g| g.pos >= g.columns) {
                return false;
            }
            bar.first_child()
                .map(|b| screens::focus_visibly(&b))
                .is_some()
        }
        gtk::DirectionType::Down => {
            let on_bar = grid
                .root()
                .and_downcast::<gtk::Window>()
                .and_then(|w| gtk::prelude::GtkWindowExt::focus(&w))
                .is_some_and(|f| f.is_ancestor(&bar));
            on_bar
                && first_card(grid.upcast_ref())
                    .map(|c| screens::focus_visibly(&c))
                    .is_some()
        }
        _ => false,
    }
}

/// `down` and `up` inside the grid: the grid only makes cells for what is on show, so focus
/// cannot be moved to a row that is out of view; scroll there instead, a whole row at a time
/// (`BRW-16`, `BRW-17`), and focus the card once its cell exists. True when the key was used.
pub fn library_grid_step(direction: gtk::DirectionType) -> bool {
    let down = match direction {
        gtk::DirectionType::Down => true,
        gtk::DirectionType::Up => false,
        _ => return false,
    };
    let Some(g) = grid_focus() else {
        return false;
    };
    let n = g.grid.model().map_or(0, |m| m.n_items());
    let target = if down {
        if n == 0 || g.pos / g.columns >= (n - 1) / g.columns {
            return true;
        }
        (g.pos + g.columns).min(n - 1)
    } else {
        if g.pos < g.columns {
            return false;
        }
        g.pos - g.columns
    };
    crate::perf::mark("library_step", &target.to_string());
    scroll_to_row(&g, target / g.columns);
    let grid = g.grid.clone();
    let tries = Cell::new(0);
    glib::timeout_add_local(Duration::from_millis(16), move || {
        let name = format!("{CELL_NAME}{target}");
        let mut c = grid.first_child();
        while let Some(w) = c {
            let card = w
                .first_child()
                .filter(|f| f.widget_name() == name)
                .and_then(|f| f.first_child());
            if let Some(card) = card {
                screens::focus_visibly(&card);
                return glib::ControlFlow::Break;
            }
            c = w.next_sibling();
        }
        tries.set(tries.get() + 1);
        if tries.get() < 40 {
            glib::ControlFlow::Continue
        } else {
            glib::ControlFlow::Break
        }
    });
    true
}

/// The name of a grid cell is this and its position in the model.
const CELL_NAME: &str = "lib-cell-";

/// Scroll so that `row` is wholly in view and the view starts at a row: no title of the row
/// above is left showing (`BRW-17`). Rows are stepped by the height of a cell.
fn scroll_to_row(g: &GridFocus, row: u32) {
    let Some(adj) = g.grid.vadjustment() else {
        return;
    };
    let row_h = f64::from(g.cell.height());
    if row_h <= 0.0 {
        return;
    }
    let value = adj.value();
    let base = g.cell_y + value - f64::from(g.pos / g.columns) * row_h;
    let row_f = f64::from(row);
    let first_whole = ((value - base) / row_h - 0.001).ceil().max(0.0);
    let last_needs = (((row_f + 1.0) * row_h - adj.page_size()) / row_h)
        .ceil()
        .max(0.0);
    let k = if row_f < first_whole {
        row_f
    } else {
        first_whole.max(last_needs).min(row_f)
    };
    let to = if k <= 0.0 {
        adj.lower()
    } else {
        base + k * row_h
    };
    adj.set_value(to);
}

fn bar_button(text: &str) -> gtk::Button {
    gtk::Button::builder().label(text).build()
}

pub fn library(nav: &Rc<Nav>, server: &Server, lib: &Item) {
    crate::perf::mark("library_open", "");
    let content = body();
    content.set_spacing(8);
    let head = gtk::Box::builder()
        .spacing(24)
        .css_classes(["library-head"])
        .build();
    head.append(&heading(&lib.name, "title-2"));
    let query = Rc::new(Cell::new(
        REMEMBERED.with(|r| r.borrow().get(&lib.id).copied().unwrap_or_default()),
    ));
    let sort_btn = bar_button("");
    let order_btn = bar_button("");
    let show_btn = bar_button("");
    let bar = gtk::Box::builder()
        .spacing(16)
        .valign(gtk::Align::Center)
        .css_classes(["library-bar"])
        .build();
    for b in [&sort_btn, &order_btn, &show_btn] {
        bar.append(b);
    }
    let sync_bar = {
        let (s, o, f) = (
            sort_btn.downgrade(),
            order_btn.downgrade(),
            show_btn.downgrade(),
        );
        move |q: &LibraryQuery| {
            if let (Some(s), Some(o), Some(f)) = (s.upgrade(), o.upgrade(), f.upgrade()) {
                s.set_label(&format!("Sort: {}", q.sort.label()));
                o.set_label(&format!("Order: {}", order_label(q.sort, q.descending)));
                f.set_label(&format!("Show: {}", q.filter.label()));
            }
        }
    };
    sync_bar(&query.get());
    head.append(&bar);
    content.append(&head);
    let (feedback, fb) = Feedback::new(Shape::Poster);
    content.append(&feedback);
    let more_status = status_label();
    more_status.set_visible(false);
    let ctx = Ctx::new(nav, server);
    let generation = Rc::new(Cell::new(0u32));
    let take_focus = Rc::new(Cell::new(true));
    let undo: Rc<Cell<Option<LibraryQuery>>> = Rc::default();
    let reload_slot: Slot<Rc<dyn Fn()>> = Rc::default();
    let current: Rc<RefCell<Option<Item>>> = Rc::default();
    *ctx.on_focus.borrow_mut() = Some(Rc::new({
        let current = current.clone();
        move |it| {
            crate::perf::mark("library_focus", &it.name);
            *current.borrow_mut() = Some(it.clone());
        }
    }));
    let model = gio::ListStore::new::<glib::BoxedAnyObject>();
    let pages = Rc::new(Pages {
        total: Cell::new(0),
        loading: Cell::new(false),
    });

    // A card made by the grid has no style until it is placed, so the grid would measure the
    // cell as tiny and make hundreds of them. A hidden card in the screen is measured instead,
    // and every cell asks for that size.
    let sample = Item {
        name: "0000000000000000".into(),
        year: Some(1999),
        ..Item::default()
    };
    let probe = ctx.card(&sample, || {});
    probe.set_opacity(0.0);
    probe.set_can_target(false);
    probe.set_focusable(false);
    probe.set_halign(gtk::Align::Start);
    probe.set_valign(gtk::Align::Start);
    probe.add_css_class("grid-card");
    let card_size: Rc<Cell<(i32, i32)>> = Rc::default();
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(glib::clone!(
        #[strong]
        card_size,
        move |_, obj| {
            let Some(li) = obj.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            li.set_focusable(false);
            let cell = gtk::Box::builder().halign(gtk::Align::Start).build();
            let (w, h) = card_size.get();
            if w > 0 {
                cell.set_size_request(w, h);
            }
            li.set_child(Some(&cell));
            crate::perf::mark("card_made", "");
        }
    ));
    let grid = gtk::GridView::builder()
        .model(&gtk::NoSelection::new(Some(model.clone())))
        .min_columns(1)
        .max_columns(14)
        .vexpand(true)
        .css_classes(["focus-room", "card-grid"])
        .build();
    let load_more: LoadMore = Rc::default();
    // The card is built when a cell shows an item, as the other screens build theirs, and
    // dropped when the cell is let go (`PERF-6`).
    factory.connect_bind(glib::clone!(
        #[strong]
        ctx,
        #[strong]
        model,
        #[strong]
        pages,
        #[strong]
        load_more,
        move |_, obj| {
            let Some(li) = obj.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let (Some(item), Some(cell)) = (item_in(li), li.child().and_downcast::<gtk::Box>())
            else {
                return;
            };
            let (c, it) = (ctx.clone(), item.clone());
            let card = ctx.card(&item, move || open_item(&c, &it));
            card.add_css_class("grid-card");
            cell.set_widget_name(&format!("{CELL_NAME}{}", li.position()));
            cell.append(&card);
            let end = model.n_items();
            if li.position() + NEAR_END >= end
                && u64::from(end) < pages.total.get()
                && !pages.loading.get()
                && let Some(more) = load_more.borrow().clone()
            {
                more();
            }
        }
    ));
    factory.connect_unbind(|_, obj| {
        if let Some(cell) = obj
            .downcast_ref::<gtk::ListItem>()
            .and_then(|li| li.child())
            .and_downcast::<gtk::Box>()
        {
            while let Some(card) = cell.first_child() {
                cell.remove(&card);
            }
        }
    });
    grid.set_factory(Some(&factory));
    let scrolled = gtk::ScrolledWindow::builder()
        .child(&grid)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .hexpand(true)
        .vexpand(true)
        .focusable(false)
        .build();
    let overlay = gtk::Overlay::builder()
        .child(&scrolled)
        .vexpand(true)
        .build();
    overlay.add_overlay(&probe);
    let flash = gtk::Label::builder()
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .css_classes(["letter-flash"])
        .visible(false)
        .can_target(false)
        .build();
    overlay.add_overlay(&flash);
    content.append(&overlay);
    content.append(&more_status);
    nav.push(&content, Vec::new(), None);

    // One page: appends to the model; the first page also takes the focus.
    let fetch: Rc<dyn Fn(u64)> = Rc::new(glib::clone!(
        #[strong]
        ctx,
        #[strong]
        lib,
        #[strong]
        model,
        #[strong]
        pages,
        #[strong]
        card_size,
        #[weak]
        probe,
        #[strong]
        load_more,
        #[strong]
        fb,
        #[strong]
        query,
        #[strong]
        generation,
        #[strong]
        take_focus,
        #[strong]
        undo,
        #[strong]
        reload_slot,
        #[weak]
        more_status,
        #[weak]
        grid,
        move |start| {
            let (gen_at_start, q) = (generation.get(), query.get());
            pages.loading.set(true);
            if start == 0 {
                fb.loading();
            }
            ctx.nav.clone().spawn_on_top(glib::clone!(
                #[strong]
                query,
                #[strong]
                generation,
                #[strong]
                take_focus,
                #[strong]
                undo,
                #[strong]
                reload_slot,
                #[strong]
                load_more,
                #[strong]
                card_size,
                #[weak]
                probe,
                #[strong]
                ctx,
                #[strong]
                lib,
                #[strong]
                model,
                #[strong]
                pages,
                #[strong]
                fb,
                #[weak]
                more_status,
                #[weak]
                grid,
                async move {
                    let Some(session) = ctx.server.session.clone() else {
                        return;
                    };
                    let r = ctx
                        .nav
                        .shared
                        .client
                        .library(
                            &ctx.server.address,
                            &session.token,
                            &session.user_id,
                            &lib.id,
                            start,
                            &q,
                        )
                        .await;
                    if generation.get() != gen_at_start {
                        return;
                    }
                    pages.loading.set(false);
                    match r {
                        Err(e) if start == 0 => failed(&ctx.nav, &ctx.server, &e, &fb),
                        Err(Error::Unauthorized) => screens::session_ended(&ctx.nav, &ctx.server),
                        Err(_) => {
                            more_status.set_label("Couldn't load more");
                            more_status.set_visible(true);
                            let (more, pages) = (load_more.clone(), pages.clone());
                            glib::timeout_add_local_once(Duration::from_secs(3), move || {
                                let m = more.borrow().clone();
                                if let Some(m) = m
                                    && !pages.loading.get()
                                {
                                    m();
                                }
                            });
                        }
                        Ok((items, total)) => {
                            pages.total.set(total);
                            more_status.set_visible(false);
                            if start == 0 {
                                let size = measure_card(&probe);
                                card_size.set(size);
                                grid.set_max_columns(columns_that_fit(
                                    grid.root().map_or(0, |r| r.width()),
                                    size.0,
                                ));
                            }
                            // One splice: the grid lays out once, not once per item.
                            let new: Vec<glib::BoxedAnyObject> =
                                items.into_iter().map(glib::BoxedAnyObject::new).collect();
                            model.splice(model.n_items(), 0, &new);
                            crate::perf::mark("library_page", &model.n_items().to_string());
                            if start == 0 {
                                crate::perf::mark("library_content", &new.len().to_string());
                                if new.is_empty() {
                                    let back = undo.take();
                                    let reload = reload_slot.borrow().clone();
                                    if let (Some(prev), Some(reload)) = (back, reload) {
                                        // A jump past the last letter stays where it was.
                                        query.set(prev);
                                        reload();
                                    } else if q.filter != Filter::All {
                                        fb.empty("Nothing matches", "Try another filter.");
                                    } else {
                                        fb.empty(
                                            "Nothing here yet",
                                            "Add media to this library on the server.",
                                        );
                                    }
                                } else {
                                    undo.set(None);
                                    fb.done();
                                    if take_focus.replace(true) {
                                        focus_grid_later(&grid);
                                    }
                                }
                            }
                        }
                    }
                }
            ));
        }
    ));
    let weak_fetch = Rc::downgrade(&fetch);
    *load_more.borrow_mut() = Some(Rc::new(glib::clone!(
        #[strong]
        model,
        move || {
            if let Some(fetch) = weak_fetch.upgrade() {
                fetch(u64::from(model.n_items()));
            }
        }
    )));
    if let Some(retry) = fb.retry_button() {
        retry.connect_clicked({
            let fetch = fetch.clone();
            move |_| fetch(0)
        });
    }
    let reload: Rc<dyn Fn()> = Rc::new({
        let (fetch, model, pages, generation, more_status) = (
            fetch.clone(),
            model.clone(),
            pages.clone(),
            generation.clone(),
            more_status.downgrade(),
        );
        move || {
            generation.set(generation.get() + 1);
            model.remove_all();
            pages.total.set(0);
            pages.loading.set(false);
            if let Some(m) = more_status.upgrade() {
                m.set_visible(false);
            }
            fetch(0);
        }
    });
    *reload_slot.borrow_mut() = Some(reload.clone());
    let change = {
        let (query, reload, take_focus) = (query.clone(), reload.clone(), take_focus.clone());
        let id = lib.id.clone();
        move |edit: &dyn Fn(&mut LibraryQuery)| {
            let mut q = query.get();
            edit(&mut q);
            q.from_letter = None;
            query.set(q);
            REMEMBERED.with(|r| r.borrow_mut().insert(id.clone(), q));
            sync_bar(&q);
            take_focus.set(false);
            reload();
        }
    };
    let change = Rc::new(change);
    sort_btn.connect_clicked({
        let change = change.clone();
        move |_| {
            change(&|q| {
                q.sort = next_choice(&Sort::ALL, q.sort);
                q.descending = q.sort != Sort::Name;
            })
        }
    });
    order_btn.connect_clicked({
        let change = change.clone();
        move |_| change(&|q| q.descending = !q.descending)
    });
    show_btn.connect_clicked({
        let change = change.clone();
        move |_| change(&|q| q.filter = next_choice(&Filter::ALL, q.filter))
    });
    let shoulder_cb: Rc<dyn Fn(i32)> = Rc::new({
        let (query, current, reload, undo, take_focus, bar, flash) = (
            query.clone(),
            current.clone(),
            reload.clone(),
            undo.clone(),
            take_focus.clone(),
            bar.downgrade(),
            flash.downgrade(),
        );
        let ticket = Rc::new(Cell::new(0u32));
        move |dir| {
            let q = query.get();
            let in_bar = bar.upgrade().is_some_and(|b| {
                b.root()
                    .and_downcast::<gtk::Window>()
                    .and_then(|w| gtk::prelude::GtkWindowExt::focus(&w))
                    .is_some_and(|f| f.is_ancestor(&b))
            });
            let Some(cur) = current.borrow().clone() else {
                return;
            };
            if q.sort != Sort::Name || in_bar {
                return;
            }
            let Some(target) = step_letter(letter_of(&cur.name), q.descending, dir > 0) else {
                return;
            };
            undo.set(Some(q));
            query.set(LibraryQuery {
                from_letter: Some(target),
                ..q
            });
            take_focus.set(true);
            if let Some(f) = flash.upgrade() {
                f.set_label(&target.to_string());
                f.set_visible(true);
                let t = ticket.get() + 1;
                ticket.set(t);
                let (f, ticket) = (f.downgrade(), ticket.clone());
                glib::timeout_add_local_once(Duration::from_millis(1000), move || {
                    if ticket.get() == t
                        && let Some(f) = f.upgrade()
                    {
                        f.set_visible(false);
                    }
                });
            }
            reload();
        }
    });
    BAR.with(|b| *b.borrow_mut() = Some((grid.downgrade(), bar.downgrade())));
    SHOULDER.with(|s| {
        *s.borrow_mut() = Some((content.upcast_ref::<gtk::Widget>().downgrade(), shoulder_cb))
    });
    fetch(0);
}

/// GTK makes 32 rows of `max_columns` cards for a grid, so a grid that shows 5 columns gets a
/// few more than that, not 14.
fn columns_that_fit(window_width: i32, card_width: i32) -> u32 {
    if window_width <= 0 || card_width <= 0 {
        return 14;
    }
    let fit = (window_width - 2 * 32) / card_width;
    (fit.max(1) as u32 + 2).min(14)
}

/// The natural size of a card, in the screen it will be shown in.
fn measure_card(probe: &gtk::Button) -> (i32, i32) {
    let (_, w, _, _) = probe.measure(gtk::Orientation::Horizontal, -1);
    let (_, h, _, _) = probe.measure(gtk::Orientation::Vertical, w);
    (w, h)
}

/// Focus on the first card, with the outline, once the grid is on show.
/// The first card button under `w`, in the grid's own order.
fn first_card(w: &gtk::Widget) -> Option<gtk::Widget> {
    let mut best: Option<(i32, gtk::Widget)> = None;
    let mut c = w.first_child();
    while let Some(cell) = c {
        let top = cell
            .compute_bounds(w)
            .map_or(i32::MAX, |b| (b.y() * 10.0 + b.x()) as i32);
        let mut stack = vec![cell.clone()];
        while let Some(n) = stack.pop() {
            if n.is::<gtk::Button>() && n.is_mapped() {
                if best.as_ref().is_none_or(|(t, _)| top < *t) {
                    best = Some((top, n.clone()));
                }
                break;
            }
            let mut k = n.first_child();
            while let Some(x) = k {
                stack.push(x.clone());
                k = x.next_sibling();
            }
        }
        c = cell.next_sibling();
    }
    best.map(|(_, w)| w)
}

fn focus_grid_later(grid: &gtk::GridView) {
    let grid = grid.clone();
    glib::timeout_add_local_once(Duration::from_millis(80), move || {
        if let Some(win) = grid.root().and_downcast::<gtk::Window>() {
            win.set_focus_visible(true);
        }
        grid.scroll_to(0, gtk::ListScrollFlags::FOCUS, None);
        // The bar above the grid has the focus until a card exists to take it.
        let g = grid.clone();
        glib::timeout_add_local_once(Duration::from_millis(200), move || {
            let on_card = g
                .root()
                .and_downcast::<gtk::Window>()
                .and_then(|w| gtk::prelude::GtkWindowExt::focus(&w))
                .is_some_and(|f| f.is_ancestor(&g));
            if !on_card && let Some(card) = first_card(g.upcast_ref()) {
                screens::focus_visibly(&card);
            }
        });
        let counted = grid.clone();
        glib::timeout_add_local_once(Duration::from_millis(400), move || {
            let (mut n, mut mapped) = (0, 0);
            let mut c = counted.first_child();
            while let Some(w) = c {
                n += 1;
                mapped += i32::from(w.is_mapped());
                c = w.next_sibling();
            }
            let first = counted.first_child().map_or(0, |w| w.width());
            crate::perf::mark(
                "grid_children",
                &format!("{n} mapped={mapped} grid={} first={first}", counted.width()),
            );
        });
    });
}

fn card_grid() -> gtk::FlowBox {
    gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .min_children_per_line(1)
        .max_children_per_line(14)
        .row_spacing(0)
        .column_spacing(0)
        .valign(gtk::Align::Start)
        .css_classes(["focus-room", "card-grid"])
        .build()
}

type OpenFn = Rc<dyn Fn(&Rc<Ctx>, &Item)>;
type Fetch = Rc<
    dyn Fn(
        Rc<Ctx>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<Item>, Error>>>>,
>;

/// A screen that loads a list of items and shows them as cards (`BRW-8`): a row, or a grid.
/// With `lone` set, a list of one item opens that item instead of showing the screen.
fn list_screen(
    nav: &Rc<Nav>,
    server: &Server,
    title: &str,
    row_title: Option<&str>,
    fetch: Fetch,
    open: OpenFn,
    lone: bool,
) {
    let content = body();
    content.append(&heading(title, "title-2"));
    let (feedback, fb) = Feedback::new(if row_title.is_some() {
        Shape::Poster
    } else {
        Shape::Landscape
    });
    let shown = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&feedback);
    content.append(&shown);
    nav.push(&page(&content), Vec::new(), None);
    let ctx = Ctx::new(nav, server);
    let row_title = row_title.map(str::to_owned);
    let load: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[strong]
        ctx,
        #[strong]
        fb,
        #[weak]
        shown,
        move || {
            fb.loading();
            let (ctx, fetch, open, row_title) =
                (ctx.clone(), fetch.clone(), open.clone(), row_title.clone());
            ctx.nav.clone().spawn_on_top(glib::clone!(
                #[strong]
                fb,
                #[weak]
                shown,
                async move {
                    match fetch(ctx.clone()).await {
                        Err(e) => failed(&ctx.nav, &ctx.server, &e, &fb),
                        Ok(items) if lone && items.len() == 1 => {
                            let (ctx, open, only) = (ctx.clone(), open.clone(), items[0].clone());
                            glib::idle_add_local_once(move || {
                                ctx.nav.drop_top();
                                open(&ctx, &only);
                            });
                        }
                        Ok(items) => {
                            fb.done();
                            while let Some(child) = shown.first_child() {
                                shown.remove(&child);
                            }
                            if items.is_empty() {
                                fb.empty("Nothing here yet", "The server has nothing to list.");
                                return;
                            }
                            let cards: Vec<gtk::Button> = items
                                .iter()
                                .map(|it| {
                                    let (c, o, it2) = (ctx.clone(), open.clone(), it.clone());
                                    if it.kind == "Episode" {
                                        ctx.landscape_card(it, move || o(&c, &it2))
                                    } else {
                                        ctx.card(it, move || o(&c, &it2))
                                    }
                                })
                                .collect();
                            if let Some(name) = &row_title {
                                shown.append(&row(name, &cards));
                            } else {
                                let grid = card_grid();
                                for (i, c) in cards.iter().enumerate() {
                                    c.set_halign(gtk::Align::Start);
                                    grid.append(c);
                                    if let Some(child) = grid.child_at_index(i as i32) {
                                        child.set_focusable(false);
                                    }
                                }
                                shown.append(&grid);
                            }
                            if let Some(first) = cards.first() {
                                focus_later(first);
                            }
                        }
                    }
                }
            ));
        }
    ));
    if let Some(retry) = fb.retry_button() {
        retry.connect_clicked({
            let load = load.clone();
            move |_| load()
        });
    }
    load();
}

/// A series: its seasons as a row, or straight to its episodes when there is one (`BRW-8`).
fn series_page(ctx: &Rc<Ctx>, series: &Item) {
    let sid = series.id.clone();
    let fetch: Fetch = Rc::new({
        let sid = sid.clone();
        move |c: Rc<Ctx>| {
            let sid = sid.clone();
            Box::pin(async move {
                let s = c.server.session.clone().ok_or(Error::Unauthorized)?;
                c.nav
                    .shared
                    .client
                    .seasons(&c.server.address, &s.token, &s.user_id, &sid)
                    .await
            })
        }
    });
    let series_item = series.clone();
    let open: OpenFn = Rc::new(move |c, season| episodes_page(c, &series_item, season));
    list_screen(
        &ctx.nav,
        &ctx.server,
        &series.name,
        Some("Seasons"),
        fetch,
        open,
        true,
    );
}

/// A season's episodes as a grid of cards (`BRW-8`).
fn episodes_page(ctx: &Rc<Ctx>, series: &Item, season: &Item) {
    let (sid, season_id) = (series.id.clone(), season.id.clone());
    let fetch: Fetch = Rc::new(move |c: Rc<Ctx>| {
        let (sid, season_id) = (sid.clone(), season_id.clone());
        Box::pin(async move {
            let s = c.server.session.clone().ok_or(Error::Unauthorized)?;
            c.nav
                .shared
                .client
                .episodes(
                    &c.server.address,
                    &s.token,
                    &s.user_id,
                    &sid,
                    Some(&season_id),
                )
                .await
        })
    });
    let open: OpenFn = Rc::new(item_page);
    let title = format!("{}  ·  {}", series.name, season.name);
    list_screen(&ctx.nav, &ctx.server, &title, None, fetch, open, false);
}

// ---- search (BRW-10) ---------------------------------------------------------------

/// Results are asked for this long after the last keystroke (`BRW-10`).
pub const SEARCH_DELAY: Duration = Duration::from_millis(400);

/// What a search for `text` asks the server, or nothing for an empty field (`BRW-10`).
pub fn search_term(text: &str) -> Option<&str> {
    let t = text.trim();
    (!t.is_empty()).then_some(t)
}

/// One text field, and under it the results as cards (`BRW-10`).
pub fn search(nav: &Rc<Nav>, server: &Server) {
    let content = body();
    content.append(&heading("Search", "title-2"));
    let entry = gtk::Entry::builder()
        .placeholder_text("Titles, series and episodes")
        .hexpand(true)
        .build();
    content.append(&entry);
    let (feedback, fb) = Feedback::new(Shape::Poster);
    fb.done();
    let grid = card_grid();
    content.append(&feedback);
    content.append(&grid);
    nav.push(&page(&content), Vec::new(), None);
    let ctx = Ctx::new(nav, server);
    let pending: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
    let latest = Rc::new(std::cell::Cell::new(0u32));

    let run: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[strong]
        ctx,
        #[strong]
        latest,
        #[weak]
        entry,
        #[strong]
        fb,
        #[weak]
        grid,
        move || {
            let ticket = latest.get() + 1;
            latest.set(ticket);
            while let Some(child) = grid.first_child() {
                grid.remove(&child);
            }
            fb.done();
            let Some(term) = search_term(&entry.text()).map(str::to_owned) else {
                return;
            };
            fb.loading();
            let (ctx, latest) = (ctx.clone(), latest.clone());
            ctx.nav.clone().spawn_on_top(glib::clone!(
                #[strong]
                fb,
                #[weak]
                grid,
                async move {
                    let Some(session) = ctx.server.session.clone() else {
                        return;
                    };
                    let r = ctx
                        .nav
                        .shared
                        .client
                        .search(&ctx.server.address, &session.token, &session.user_id, &term)
                        .await;
                    if latest.get() != ticket {
                        return;
                    }
                    match r {
                        Err(e) => failed(&ctx.nav, &ctx.server, &e, &fb),
                        Ok(items) => {
                            if items.is_empty() {
                                fb.empty(
                                    "Nothing found",
                                    "Try a different spelling or fewer words.",
                                );
                            } else {
                                fb.done();
                            }
                            for (i, it) in items.iter().enumerate() {
                                let (c, it2) = (ctx.clone(), it.clone());
                                let sub = (it.kind == "Episode" && !it.series_name.is_empty())
                                    .then(|| it.series_name.clone());
                                let card =
                                    ctx.card_with(it, sub.as_deref(), move || open_item(&c, &it2));
                                card.set_halign(gtk::Align::Start);
                                grid.append(&card);
                                if let Some(child) = grid.child_at_index(i as i32) {
                                    child.set_focusable(false);
                                }
                            }
                        }
                    }
                }
            ));
        }
    ));
    entry.connect_changed({
        let (run, pending) = (run.clone(), pending.clone());
        move |_| {
            if let Some(id) = pending.borrow_mut().take() {
                id.remove();
            }
            let (run, pending2) = (run.clone(), pending.clone());
            let id = glib::timeout_add_local_once(SEARCH_DELAY, move || {
                pending2.borrow_mut().take();
                run();
            });
            *pending.borrow_mut() = Some(id);
        }
    });
    if let Some(retry) = fb.retry_button() {
        retry.connect_clicked(move |_| run());
    }
    focus_later(&entry);
}

fn status_text(text: &str) -> gtk::Label {
    let l = status_label();
    l.set_label(text);
    l
}

/// `options` on a Continue Watching or Next Up card (`BRW-14`): mark it watched, or take it
/// out of Continue Watching. The card leaves its row at once; a failure puts it back.
fn card_options(
    ctx: &Rc<Ctx>,
    view: &Rc<HomeView>,
    note: &glib::WeakRef<gtk::Label>,
    focus: &gtk::Widget,
) -> bool {
    let found = view
        .resumable
        .borrow()
        .iter()
        .find(|(b, _, _)| {
            b.upgrade()
                .is_some_and(|b| b.upcast_ref::<gtk::Widget>() == focus)
        })
        .map(|(b, it, resume)| (b.clone(), it.clone(), *resume));
    let (Some((card, item, resume)), Some(window)) = (found, ctx.nav.window()) else {
        return false;
    };
    let mut buttons = vec!["Cancel", "Mark as watched"];
    if resume {
        buttons.push("Remove from Continue Watching");
    }
    let dialog = gtk::AlertDialog::builder()
        .message(&item.name)
        .buttons(buttons)
        .default_button(0)
        .cancel_button(0)
        .modal(true)
        .build();
    let (ctx, view, note) = (ctx.clone(), view.clone(), note.clone());
    dialog.choose(Some(&window), gio::Cancellable::NONE, move |answer| {
        let watched = match answer {
            Ok(1) => true,
            Ok(2) => false,
            _ => return,
        };
        let Some(card) = card.upgrade() else { return };
        let Some(strip) = card.parent().and_downcast::<gtk::Box>() else {
            return;
        };
        let before = card.prev_sibling();
        let to = card
            .next_sibling()
            .or_else(|| card.prev_sibling())
            .or_else(|| {
                view.cards
                    .borrow()
                    .iter()
                    .flatten()
                    .find(|b| *b != &card)
                    .map(|b| b.clone().upcast())
            });
        strip.remove(&card);
        view.cards
            .borrow_mut()
            .iter_mut()
            .for_each(|row| row.retain(|b| b != &card));
        if let Some(to) = to {
            focus_later(&to);
        }
        glib::spawn_future_local(async move {
            let Some(s) = ctx.server.session.clone() else {
                return;
            };
            let client = &ctx.nav.shared.client;
            let (a, u) = (&ctx.server.address, &s.user_id);
            let r = if watched {
                client.set_played(a, &s.token, u, &item.id, true).await
            } else {
                client.reset_position(a, &s.token, u, &item.id).await
            };
            match r {
                Ok(()) => {}
                Err(Error::Unauthorized) => screens::session_ended(&ctx.nav, &ctx.server),
                Err(e) => {
                    strip.insert_child_after(&card, before.as_ref());
                    if let Some(n) = note.upgrade() {
                        n.set_label(&e.describe(&ctx.server.name));
                        n.set_visible(true);
                    }
                }
            }
        });
    });
    true
}

// ---- a title (BRW-4) ---------------------------------------------------------------

fn item_page(ctx: &Rc<Ctx>, item: &Item) {
    let nav = &ctx.nav;
    let art = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .css_classes(["hero-art"])
        .can_target(false)
        .build();
    let info = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(16)
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Start)
        .css_classes(["title-info"])
        .build();
    let state = Rc::new(RefCell::new(item.clone()));
    let options: screens::OptionsFn = Rc::new({
        let (ctx, info, state) = (ctx.clone(), info.downgrade(), state.clone());
        move |_| watched_dialog(&ctx, &info, &state)
    });
    let layout = gtk::Box::builder()
        .spacing(0)
        .valign(gtk::Align::Center)
        .build();
    if item.backdrop_id.is_none()
        && let Some(tag) = &item.poster_tag
    {
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Cover)
            .css_classes(["poster"])
            .valign(gtk::Align::Center)
            .build();
        let letter = gtk::Label::builder()
            .label(card_text(item).2)
            .css_classes(["poster-letter"])
            .build();
        ctx.arm(&picture, &letter);
        ctx.register_art(
            &picture,
            &letter,
            Some((item.id.clone(), tag.clone(), Art::Poster)),
        );
        layout.add_css_class("title-poster");
        let overlay = gtk::Overlay::builder()
            .child(&picture)
            .valign(gtk::Align::Center)
            .build();
        overlay.add_overlay(&letter);
        layout.append(&overlay);
    }
    layout.append(&info);
    nav.push(
        &over_art(&art, "scrim-title", &page(&layout)),
        Vec::new(),
        Some(options),
    );
    if let Some(id) = item.backdrop_id.clone() {
        let tag = item.backdrop_tag.clone().unwrap_or_default();
        let (ctx, art) = (ctx.clone(), art.downgrade());
        ctx.nav.clone().spawn_on_top(async move {
            if let (Some(t), Some(p)) = (fetch_backdrop(&ctx, &id, &tag).await, art.upgrade()) {
                p.set_paintable(Some(&t));
                p.add_css_class("shown");
            }
        });
    }
    fill_info(ctx, &info, item, &state);
}

/// `options` on a title page: mark it watched or unwatched (`BRW-9`). The page shows the
/// new state at once; when the server refuses, it goes back and says why.
fn watched_dialog(ctx: &Rc<Ctx>, info: &glib::WeakRef<gtk::Box>, state: &Rc<RefCell<Item>>) {
    let Some(window) = ctx.nav.window() else {
        return;
    };
    let item = state.borrow().clone();
    let now_watched = !item.played;
    let dialog = gtk::AlertDialog::builder()
        .message(&item.name)
        .buttons([
            "Cancel",
            if now_watched {
                "Mark as watched"
            } else {
                "Mark as unwatched"
            },
        ])
        .default_button(0)
        .cancel_button(0)
        .modal(true)
        .build();
    let (ctx, info, state) = (ctx.clone(), info.clone(), state.clone());
    dialog.choose(Some(&window), gio::Cancellable::NONE, move |answer| {
        if answer != Ok(1) {
            return;
        }
        let Some(info_box) = info.upgrade() else {
            return;
        };
        let mut after = item.clone();
        after.played = now_watched;
        after.position_ticks = 0;
        fill_info(&ctx, &info_box, &after, &state);
        glib::spawn_future_local(async move {
            let Some(s) = ctx.server.session.clone() else {
                return;
            };
            let r = ctx
                .nav
                .shared
                .client
                .set_played(
                    &ctx.server.address,
                    &s.token,
                    &s.user_id,
                    &item.id,
                    now_watched,
                )
                .await;
            if let Err(e) = r {
                if e == Error::Unauthorized {
                    screens::session_ended(&ctx.nav, &ctx.server);
                } else if let Some(info_box) = info.upgrade() {
                    fill_info(&ctx, &info_box, &item, &state);
                    info_box.append(&status_text(&e.describe(&ctx.server.name)));
                }
            }
        });
    });
}

/// The words and the buttons of a title page (`BRW-4`, `BRW-7`); built again when the
/// user comes back from the player, so the page shows the new state.
fn fill_info(ctx: &Rc<Ctx>, info: &gtk::Box, item: &Item, state: &Rc<RefCell<Item>>) {
    *state.borrow_mut() = item.clone();
    while let Some(child) = info.first_child() {
        info.remove(&child);
    }
    let title = heading(&item.name, "title-1");
    title.set_wrap(true);
    title.set_xalign(0.0);
    title.set_max_width_chars(28);
    info.append(&title);
    let chips_row = gtk::Box::builder()
        .spacing(12)
        .halign(gtk::Align::Start)
        .build();
    if item.kind == "Episode" && !item.series_name.is_empty() {
        chips_row.append(
            &gtk::Label::builder()
                .label(hero_meta(&Item {
                    year: None,
                    minutes: None,
                    played: false,
                    ..item.clone()
                }))
                .css_classes(["hero-meta"])
                .margin_end(4)
                .build(),
        );
    }
    for (text, class) in chips(item) {
        chips_row.append(
            &gtk::Label::builder()
                .label(text)
                .css_classes(["chip", class])
                .build(),
        );
    }
    info.append(&chips_row);
    info.append(
        &gtk::Label::builder()
            .label(tidy_overview(&item.overview))
            .wrap(true)
            .lines(5)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(64)
            .xalign(0.0)
            .halign(gtk::Align::Start)
            .css_classes(["hero-overview"])
            .build(),
    );
    let reload: Rc<dyn Fn()> = Rc::new({
        let (ctx, info, id, state) = (
            ctx.clone(),
            info.downgrade(),
            item.id.clone(),
            state.clone(),
        );
        move || {
            let (ctx, info, id, state) = (ctx.clone(), info.clone(), id.clone(), state.clone());
            ctx.nav.clone().spawn_on_top(async move {
                let Some(session) = ctx.server.session.clone() else {
                    return;
                };
                let got = ctx
                    .nav
                    .shared
                    .client
                    .item(&ctx.server.address, &session.token, &session.user_id, &id)
                    .await;
                if let (Ok(fresh), Some(info)) = (got, info.upgrade()) {
                    fill_info(&ctx, &info, &fresh, &state);
                }
            });
        }
    });
    let start = player::start_position(item);
    let button = |label: String, from: f64, primary: bool| {
        let b = gtk::Button::builder()
            .label(label)
            .halign(gtk::Align::Start)
            .build();
        if primary {
            b.add_css_class("primary");
        }
        b.connect_clicked({
            let (nav, server, item, reload) = (
                ctx.nav.clone(),
                ctx.server.clone(),
                item.clone(),
                reload.clone(),
            );
            move |_| {
                let reload = reload.clone();
                player::play(&nav, &server, &item, from, move || reload());
            }
        });
        b
    };
    let first = if start > 0.0 {
        let resume = button(
            format!("Resume from {}", player::format_time(start)),
            start,
            true,
        );
        info.append(&resume);
        info.append(&button("Play from the start".to_owned(), 0.0, false));
        resume
    } else {
        let play = button("Play".to_owned(), 0.0, true);
        info.append(&play);
        play
    };
    focus_later(&first);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `BRW-12`: the letter of a name, and the next and previous letter in either order.
    #[test]
    fn letters_step_in_the_order_the_list_runs() {
        assert_eq!(letter_of("alien"), 'A');
        assert_eq!(letter_of("  Dune"), 'D');
        assert_eq!(letter_of("2001"), '#');
        assert_eq!(letter_of("Ékla"), '#');
        assert_eq!(step_letter('A', false, true), Some('B'));
        assert_eq!(step_letter('#', false, true), Some('A'));
        assert_eq!(step_letter('A', false, false), Some('#'));
        assert_eq!(step_letter('#', false, false), None);
        assert_eq!(step_letter('Z', false, true), None);
        assert_eq!(step_letter('C', true, true), Some('B'));
        assert_eq!(step_letter('C', true, false), Some('D'));
        assert_eq!(step_letter('A', true, true), Some('#'));
    }

    /// `BRW-11`: a control steps to its next value and wraps.
    #[test]
    fn a_choice_steps_and_wraps() {
        assert_eq!(next_choice(&Sort::ALL, Sort::Name), Sort::Added);
        assert_eq!(next_choice(&Sort::ALL, Sort::Rating), Sort::Name);
        assert_eq!(next_choice(&Filter::ALL, Filter::Favorites), Filter::All);
        assert_eq!(order_label(Sort::Name, true), "Z to A");
        assert_eq!(order_label(Sort::Year, true), "Newest first");
    }

    fn item(name: &str, year: Option<i64>, minutes: Option<i64>) -> Item {
        Item {
            id: "i".into(),
            name: name.into(),
            year,
            overview: String::new(),
            minutes,
            is_folder: false,
            ..Default::default()
        }
    }

    /// `BRW-3`: the card's words and the letter for a title without a poster.
    #[test]
    fn a_card_says_title_year_and_the_first_letter() {
        assert_eq!(
            card_text(&item("alien", Some(1979), None)),
            ("alien".into(), "1979".into(), "A".into())
        );
        assert_eq!(
            card_text(&item("Zorro", None, None)),
            ("Zorro".into(), String::new(), "Z".into())
        );
        assert_eq!(card_text(&item("", None, None)).2, "");
        assert_eq!(POSTER_WORKERS, 4, "four posters at a time");
    }

    /// `BRW-10`: a blank field asks nothing, and the words are trimmed.
    #[test]
    fn a_search_term_is_the_trimmed_text_and_blank_is_none() {
        assert_eq!(search_term("  sev "), Some("sev"));
        assert_eq!(search_term(""), None);
        assert_eq!(search_term("   "), None);
        assert_eq!(SEARCH_DELAY, Duration::from_millis(400));
    }

    /// `BRW-8`: an episode card reads `E3 · Title`, with a bar for how far the user got.
    #[test]
    fn an_episode_card_has_its_number_and_a_progress_bar() {
        let ep = Item {
            kind: "Episode".into(),
            episode: Some(3),
            minutes: Some(50),
            position_ticks: 750_000_000 * 20,
            ..item("Pilot", None, Some(50))
        };
        assert_eq!(
            card_text(&ep),
            ("E3 · Pilot".into(), String::new(), "P".into())
        );
        assert_eq!(watched_fraction(&ep), Some(0.5));
        let done = Item {
            played: true,
            ..ep.clone()
        };
        assert_eq!(
            watched_fraction(&done),
            None,
            "a watched episode has a check mark, not a bar"
        );
        let fresh = Item {
            position_ticks: 0,
            ..ep.clone()
        };
        assert_eq!(watched_fraction(&fresh), None);
        let no_number = Item {
            episode: None,
            ..ep
        };
        assert_eq!(card_text(&no_number).0, "Pilot");
        assert_eq!(
            card_text(&Item {
                kind: "Season".into(),
                ..item("Season 2", None, None)
            })
            .0,
            "Season 2"
        );
    }

    /// `BRW-4`: year and run time.
    #[test]
    fn the_meta_line_reads_well() {
        assert_eq!(
            meta_line(&item("x", Some(1979), Some(119))),
            "1979  ·  1 h 59 min"
        );
        assert_eq!(
            meta_line(&item("x", Some(2001), Some(45))),
            "2001  ·  45 min"
        );
        assert_eq!(meta_line(&item("x", None, None)), "");
        assert_eq!(meta_line(&item("x", None, Some(0))), "");
        let watched = Item {
            played: true,
            ..item("x", Some(1979), Some(45))
        };
        assert_eq!(meta_line(&watched), "1979  ·  45 min  ·  Watched");
    }

    /// `LOOK-13`: the hero's line says what the item is.
    #[test]
    fn the_hero_line_names_the_kind_and_the_rating() {
        let movie = Item {
            kind: "Movie".into(),
            rating: "PG-13".into(),
            ..item("x", Some(1979), Some(119))
        };
        assert_eq!(hero_meta(&movie), "1979  ·  1 h 59 min  ·  PG-13");
        let ep = Item {
            kind: "Episode".into(),
            series_name: "Severance".into(),
            season: Some(1),
            episode: Some(2),
            ..item("Half Loop", None, Some(50))
        };
        assert_eq!(hero_meta(&ep), "Severance  ·  S1 E2  ·  50 min");
        let series = Item {
            kind: "Series".into(),
            is_folder: true,
            ..item("x", Some(2022), None)
        };
        assert_eq!(hero_meta(&series), "Series  ·  2022");
        let library = Item {
            is_folder: true,
            ..item("Movies", None, None)
        };
        assert_eq!(hero_meta(&library), "Library");
    }

    /// `LOOK-15`: chips for year, run time, rating, watched, in that order; none when unknown.
    #[test]
    fn a_title_page_has_chips_for_what_is_known() {
        let full = Item {
            rating: "R".into(),
            played: true,
            ..item("x", Some(1979), Some(45))
        };
        assert_eq!(
            chips(&full),
            vec![
                ("1979".to_owned(), "chip"),
                ("45 min".to_owned(), "chip"),
                ("R".to_owned(), "chip-rating"),
                ("Watched".to_owned(), "chip-watched"),
            ]
        );
        assert!(chips(&item("x", None, None)).is_empty());
    }

    /// `LOOK-14`: a landscape card uses the backdrop, an episode its own still, and falls back
    /// to the poster.
    #[test]
    fn a_landscape_card_picks_the_widest_picture_it_has() {
        let mut movie = Item {
            kind: "Movie".into(),
            poster_tag: Some("t1".into()),
            backdrop_id: Some("b".into()),
            backdrop_tag: Some("bt".into()),
            ..item("x", None, None)
        };
        assert_eq!(
            landscape_art(&movie),
            Some(("b".into(), "bt".into(), Art::Backdrop))
        );
        movie.backdrop_id = None;
        assert_eq!(
            landscape_art(&movie),
            Some(("i".into(), "t1".into(), Art::Poster))
        );
        let ep = Item {
            kind: "Episode".into(),
            backdrop_id: Some("series".into()),
            ..movie.clone()
        };
        assert_eq!(
            landscape_art(&ep),
            Some(("i".into(), "t1".into(), Art::Poster))
        );
        movie.poster_tag = None;
        assert_eq!(landscape_art(&movie), None);
    }
}

#[cfg(test)]
mod row_scroll_tests {
    use super::*;

    #[test]
    fn an_overview_is_one_run_of_text_of_bounded_length() {
        assert_eq!(
            tidy_overview("One.\n\nTwo.\r\n  Three."),
            "One. Two. Three."
        );
        assert_eq!(tidy_overview("  "), "");
        let long = "word ".repeat(1000);
        let t = tidy_overview(&long);
        assert!(
            t.chars().count() <= OVERVIEW_CHARS + 1 && t.ends_with('…'),
            "{}",
            t.len()
        );
        assert!(!t.contains("  ") && !t.contains('\n'));
    }

    #[test]
    fn a_page_comes_back_to_the_top_when_the_focus_is_in_its_first_band() {
        // Scrolled down 300 px, the focus returns to the first row (y 260): all the way up.
        assert_eq!(
            page_scroll_target(300.0, 700.0, 260.0, 160.0, 16.0, Some(258.0)),
            0.0
        );
        // A later row only scrolls as far as it needs, with room.
        assert_eq!(
            page_scroll_target(0.0, 700.0, 800.0, 160.0, 16.0, Some(258.0)),
            276.0
        );
        assert_eq!(
            page_scroll_target(300.0, 700.0, 500.0, 160.0, 16.0, Some(258.0)),
            300.0
        );
        // With nothing focusable to compare to, it is the plain rule.
        assert_eq!(
            page_scroll_target(300.0, 700.0, 100.0, 50.0, 16.0, None),
            84.0
        );
    }

    #[test]
    fn a_row_scrolls_just_enough_to_keep_room_around_the_focused_card() {
        // A 1000 px view at 0, cards 300 wide: the third (x 600..900) fits with room 24.
        assert_eq!(scroll_target(0.0, 1000.0, 600.0, 300.0, 24.0), 0.0);
        // The fourth (900..1200) does not: it ends 24 px inside the view.
        assert_eq!(scroll_target(0.0, 1000.0, 900.0, 300.0, 24.0), 224.0);
        // Going back to the first from there puts 24 px before it, never below zero.
        assert_eq!(scroll_target(224.0, 1000.0, 0.0, 300.0, 24.0), 0.0);
        assert_eq!(
            scroll_target(300.0, 1000.0, 400.0, 300.0, 24.0),
            300.0,
            "already in room"
        );
        assert_eq!(scroll_target(500.0, 1000.0, 400.0, 300.0, 24.0), 376.0);
    }
}
