//! Home, libraries and a title's page (`BRW-1` to `BRW-6`): a first, shallow cut.

use crate::accounts::Server;
use crate::jellyfin::{Error, Item, LIBRARY_LIMIT};
use crate::player;
use crate::screens::{self, Nav};
use gtk::{gdk, gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::time::Duration;

/// Posters load at most this many at a time (`BRW-3`).
pub const POSTER_WORKERS: usize = 4;

/// Backdrops on landscape cards are fetched this wide (`LOOK-14`).
const CARD_BACKDROP_WIDTH: u32 = 640;

/// Backdrops behind a screen are fetched this wide (`LOOK-13`).
const HERO_BACKDROP_WIDTH: u32 = 1280;

/// A backdrop is fetched once the focus has rested this long (`LOOK-13`).
const HERO_DELAY: Duration = Duration::from_millis(150);

/// Decoded backdrops kept per screen.
const BACKDROP_CACHE: usize = 24;

const HINTS: [(&str, &str); 2] = [("Select", "accept"), ("Back", "back")];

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
/// its poster, cropped (`LOOK-14`).
pub fn landscape_art(item: &Item) -> Option<(String, Art)> {
    if item.kind != "Episode"
        && let Some(id) = &item.backdrop_id
    {
        return Some((id.clone(), Art::Backdrop));
    }
    item.has_poster.then(|| (item.id.clone(), Art::Poster))
}

/// A picture to fetch: the item id, which one, the picture to fill and the letter to hide.
type PosterJob = (
    String,
    Art,
    glib::WeakRef<gtk::Picture>,
    glib::WeakRef<gtk::Label>,
);

/// Called when a card takes the focus (`LOOK-13`).
type FocusHook = Rc<dyn Fn(&Item)>;

/// What a screen needs to build cards and fetch their posters.
struct Ctx {
    nav: Rc<Nav>,
    server: Server,
    queue: RefCell<VecDeque<PosterJob>>,
    on_focus: RefCell<Option<FocusHook>>,
    backdrops: RefCell<HashMap<String, gdk::Texture>>,
}

impl Ctx {
    /// Starts the poster workers on the screen on top: leaving it cancels them (`BRW-6`).
    fn new(nav: &Rc<Nav>, server: &Server) -> Rc<Self> {
        let ctx = Rc::new(Self {
            nav: nav.clone(),
            server: server.clone(),
            queue: RefCell::default(),
            on_focus: RefCell::default(),
            backdrops: RefCell::default(),
        });
        for _ in 0..POSTER_WORKERS {
            let c = ctx.clone();
            nav.spawn_on_top(async move {
                loop {
                    let job = c.queue.borrow_mut().pop_front();
                    let Some((id, art, picture, letter)) = job else {
                        glib::timeout_future(Duration::from_millis(60)).await;
                        continue;
                    };
                    if picture.upgrade().is_none() {
                        continue;
                    }
                    let Some(session) = &c.server.session else {
                        continue;
                    };
                    let (addr, token) = (&c.server.address, &session.token);
                    let client = &c.nav.shared.client;
                    let got = match art {
                        Art::Poster => client.poster(addr, token, &id).await,
                        Art::Backdrop => {
                            client.backdrop(addr, token, &id, CARD_BACKDROP_WIDTH).await
                        }
                    };
                    if let (Ok(bytes), Some(picture)) = (got, picture.upgrade())
                        && let Ok(texture) = gdk::Texture::from_bytes(&bytes)
                    {
                        picture.set_paintable(Some(&texture));
                        if let Some(l) = letter.upgrade() {
                            l.set_visible(false);
                        }
                    }
                }
            });
        }
        ctx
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
            .css_classes([if landscape { "thumb" } else { "poster" }])
            .build();
        let initial = gtk::Label::builder()
            .label(letter)
            .css_classes(["poster-letter"])
            .build();
        let overlay = gtk::Overlay::builder().child(&picture).build();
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
                .halign(gtk::Align::Start)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(if landscape { 24 } else { 14 })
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
            item.has_poster.then(|| (item.id.clone(), Art::Poster))
        };
        if let Some((id, art)) = art {
            self.queue
                .borrow_mut()
                .push_back((id, art, picture.downgrade(), initial.downgrade()));
        }
        button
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
        .spacing(24)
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
        for w in [
            glyph.upcast_ref::<gtk::Widget>(),
            title.upcast_ref(),
            detail.upcast_ref(),
            retry.upcast_ref(),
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
        };
        (root, fb)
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
    gtk::ScrolledWindow::builder()
        .child(content)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .hexpand(true)
        .vexpand(true)
        .focusable(false)
        .build()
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
    // `focus-room` leaves space for the focus outline, which a scrolled window would otherwise clip.
    let strip = gtk::Box::builder()
        .spacing(24)
        .css_classes(["focus-room"])
        .build();
    for c in cards {
        strip.append(c);
    }
    let scroller = gtk::ScrolledWindow::builder()
        .child(&strip)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .focusable(false)
        .build();
    let r = gtk::Box::new(gtk::Orientation::Vertical, 0);
    r.append(&heading(title, "row-title"));
    r.append(&scroller);
    r
}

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
async fn fetch_backdrop(ctx: &Rc<Ctx>, id: &str) -> Option<gdk::Texture> {
    if let Some(t) = ctx.backdrops.borrow().get(id) {
        return Some(t.clone());
    }
    let session = ctx.server.session.as_ref()?;
    let bytes = ctx
        .nav
        .shared
        .client
        .backdrop(&ctx.server.address, &session.token, id, HERO_BACKDROP_WIDTH)
        .await
        .ok()?;
    let texture = gdk::Texture::from_bytes(&bytes).ok()?;
    let mut cache = ctx.backdrops.borrow_mut();
    if cache.len() >= BACKDROP_CACHE {
        cache.clear();
    }
    cache.insert(id.to_owned(), texture.clone());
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
        set(&self.overview, &item.overview);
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
        let (hero, ctx) = (self.clone(), self.ctx.upgrade());
        glib::timeout_add_local_once(HERO_DELAY, move || {
            let Some(ctx) = ctx else { return };
            if hero.ticket.get() != ticket {
                return;
            }
            let h = hero.clone();
            ctx.nav.clone().spawn_on_top(async move {
                let texture = fetch_backdrop(&ctx, &id).await;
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
    let servers = gtk::Button::with_label("Servers");
    bottom.append(&out);
    bottom.append(&servers);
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
    nav.push(
        &over_art(&hw.art, "scrim", &main),
        HINTS.to_vec(),
        Vec::new(),
        None,
    );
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
        move |_| nav.show_list()
    ));

    let load: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[strong]
        ctx,
        #[strong]
        fb,
        #[weak]
        rows,
        move || {
            fb.loading();
            let ctx2 = ctx.clone();
            ctx.nav.spawn_on_top(glib::clone!(
                #[strong]
                ctx2,
                #[strong]
                fb,
                #[weak]
                rows,
                async move {
                    let c = &ctx2;
                    let Some(session) = c.server.session.clone() else {
                        return;
                    };
                    let (addr, nav) = (c.server.address.clone(), &c.nav);
                    let result = async {
                        let resume = nav
                            .shared
                            .client
                            .resume(&addr, &session.token, &session.user_id)
                            .await?;
                        let views = nav
                            .shared
                            .client
                            .views(&addr, &session.token, &session.user_id)
                            .await?;
                        Ok::<_, Error>((resume, views))
                    }
                    .await;
                    match result {
                        Err(e) => failed(&c.nav, &c.server, &e, &fb),
                        Ok((resume, views)) => {
                            fb.done();
                            while let Some(child) = rows.first_child() {
                                rows.remove(&child);
                            }
                            let mut first = None;
                            if !resume.is_empty() {
                                let cards: Vec<_> =
                                    resume.iter().map(|it| resume_card(c, it)).collect();
                                first = first.or(cards.first().cloned());
                                rows.append(&row("Continue Watching", &cards));
                            }
                            let mut cards: Vec<_> = vec![search_card(c)];
                            cards.extend(views.iter().map(|v| library_card(c, v)));
                            first = first.or(cards.first().cloned());
                            rows.append(&row("Libraries", &cards));
                            if let Some(f) = first {
                                focus_later(&f);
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

// ---- a library (BRW-2) -------------------------------------------------------------

fn card_grid() -> gtk::FlowBox {
    gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .min_children_per_line(1)
        .max_children_per_line(14)
        .row_spacing(28)
        .column_spacing(24)
        .valign(gtk::Align::Start)
        .css_classes(["focus-room"])
        .build()
}

pub fn library(nav: &Rc<Nav>, server: &Server, lib: &Item) {
    let content = body();
    content.append(&heading(&lib.name, "title-2"));
    let (feedback, fb) = Feedback::new(Shape::Poster);
    let grid = card_grid();
    content.append(&feedback);
    content.append(&grid);
    nav.push(&page(&content), HINTS.to_vec(), Vec::new(), None);
    let ctx = Ctx::new(nav, server);
    let load: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[strong]
        ctx,
        #[strong]
        lib,
        #[strong]
        fb,
        #[weak]
        grid,
        #[weak]
        content,
        move || {
            fb.loading();
            ctx.nav.clone().spawn_on_top(glib::clone!(
                #[strong]
                ctx,
                #[strong]
                lib,
                #[strong]
                fb,
                #[weak]
                grid,
                #[weak]
                content,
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
                        )
                        .await;
                    match r {
                        Err(e) => failed(&ctx.nav, &ctx.server, &e, &fb),
                        Ok((items, more)) => {
                            fb.done();
                            while let Some(child) = grid.first_child() {
                                grid.remove(&child);
                            }
                            for (i, it) in items.iter().enumerate() {
                                grid.append(&open_item_card(&ctx, it));
                                if let Some(child) = grid.child_at_index(i as i32) {
                                    child.set_focusable(false);
                                }
                            }
                            if items.is_empty() {
                                fb.empty(
                                    "Nothing here yet",
                                    "Add media to this library on the server.",
                                );
                            }
                            if more {
                                content.append(&status_text(&format!(
                                    "Showing the first {LIBRARY_LIMIT} items."
                                )));
                            }
                            if let Some(first) = grid.child_at_index(0).and_then(|c| c.child()) {
                                focus_later(&first);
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
    nav.push(&page(&content), HINTS.to_vec(), Vec::new(), None);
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
    nav.push(&page(&content), HINTS.to_vec(), Vec::new(), None);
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
    nav.push(
        &over_art(&art, "scrim-title", &page(&info)),
        HINTS.to_vec(),
        Vec::new(),
        Some(options),
    );
    if let Some(id) = item.backdrop_id.clone() {
        let (ctx, art) = (ctx.clone(), art.downgrade());
        ctx.nav.clone().spawn_on_top(async move {
            if let (Some(t), Some(p)) = (fetch_backdrop(&ctx, &id).await, art.upgrade()) {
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
            .label(&item.overview)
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

    fn item(name: &str, year: Option<i64>, minutes: Option<i64>) -> Item {
        Item {
            id: "i".into(),
            name: name.into(),
            year,
            overview: String::new(),
            minutes,
            has_poster: false,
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
            has_poster: true,
            backdrop_id: Some("b".into()),
            ..item("x", None, None)
        };
        assert_eq!(landscape_art(&movie), Some(("b".into(), Art::Backdrop)));
        movie.backdrop_id = None;
        assert_eq!(landscape_art(&movie), Some(("i".into(), Art::Poster)));
        let ep = Item {
            kind: "Episode".into(),
            backdrop_id: Some("series".into()),
            ..movie.clone()
        };
        assert_eq!(landscape_art(&ep), Some(("i".into(), Art::Poster)));
        movie.has_poster = false;
        assert_eq!(landscape_art(&movie), None);
    }
}
