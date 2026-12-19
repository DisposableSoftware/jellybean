//! Home, libraries and a title's page (`BRW-1` to `BRW-6`): a first, shallow cut.

use crate::accounts::Server;
use crate::homecache::{self, Rows};
use crate::imagecache;
use crate::jellyfin::{Error, Item, POSTER_WIDTH};
use crate::screens::{self, Nav};
use gtk::{gdk, gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::time::Duration;

/// Posters load at most this many at a time (`BRW-3`).
pub const POSTER_WORKERS: usize = 4;

/// A poster is asked for from the server only after this long on show (`PERF-4`).
const NETWORK_DELAY: Duration = Duration::from_millis(80);

const HINTS: [(&str, &str); 2] = [("Select", "accept"), ("Back", "back")];

/// The words on a card: title, year, and the letter shown until the poster arrives (`BRW-3`).
pub fn card_text(item: &Item) -> (String, String, String) {
    let year = item.year.map(|y| y.to_string()).unwrap_or_default();
    let letter = item
        .name
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default();
    (item.name.clone(), year, letter)
}

/// `119 min`, `2 h 5 min`, or nothing (`BRW-4`).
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
    parts.join("  ·  ")
}

/// A poster to fetch (`PERF-4`): the cache key, the item and tag, and the widgets to fill.
struct PosterJob {
    key: String,
    id: String,
    tag: String,
    picture: glib::WeakRef<gtk::Picture>,
    letter: glib::WeakRef<gtk::Label>,
}

impl PosterJob {
    /// A card reused for another item, gone, or scrolled out of view no longer wants this
    /// poster (`PERF-4`); it asks again when it is shown.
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

/// The parts of a card that change when it shows another item.
struct CardParts {
    picture: gtk::Picture,
    letter: gtk::Label,
    title: gtk::Label,
    year: gtk::Label,
}

impl CardParts {
    /// Finds the parts in a card made by `empty_card`.
    fn of(card: &gtk::Button) -> Option<Self> {
        let col = card.child()?;
        let overlay = col.first_child()?.downcast::<gtk::Overlay>().ok()?;
        let title = col.first_child()?.next_sibling()?;
        Some(Self {
            picture: overlay.child()?.downcast().ok()?,
            letter: overlay.last_child()?.downcast().ok()?,
            title: title.clone().downcast().ok()?,
            year: title.next_sibling()?.downcast().ok()?,
        })
    }
}

/// An empty card: poster over title and year (`BRW-3`).
fn empty_card() -> gtk::Button {
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .css_classes(["poster"])
        .build();
    let initial = gtk::Label::builder().css_classes(["poster-letter"]).build();
    let overlay = gtk::Overlay::builder().child(&picture).build();
    overlay.add_overlay(&initial);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
    col.append(&overlay);
    col.append(
        &gtk::Label::builder()
            .halign(gtk::Align::Start)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(14)
            .css_classes(["card-title"])
            .build(),
    );
    col.append(
        &gtk::Label::builder()
            .halign(gtk::Align::Start)
            .css_classes(["card-sub"])
            .build(),
    );
    gtk::Button::builder()
        .child(&col)
        .css_classes(["card"])
        .build()
}

/// What a screen needs to build cards and fetch their posters.
struct Ctx {
    nav: Rc<Nav>,
    server: Server,
    queue: RefCell<VecDeque<PosterJob>>,
    wake: Wake,
    dir: std::path::PathBuf,
}

impl Ctx {
    /// Starts the poster dispatcher on the screen on top: leaving it cancels it (`BRW-6`).
    /// At most `POSTER_WORKERS` jobs run at once (`BRW-3`, `PERF-4`), and it sleeps when
    /// there is nothing to do.
    fn new(nav: &Rc<Nav>, server: &Server) -> Rc<Self> {
        let ctx = Rc::new(Self {
            nav: nav.clone(),
            server: server.clone(),
            queue: RefCell::default(),
            wake: Wake::default(),
            dir: imagecache::dir(),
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

    /// The poster for a job: from disk, else from the server, then on show (`PERF-2`).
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
            between_frames().await;
            texture = gdk::Texture::from_bytes(&bytes).ok();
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
            let got = self
                .nav
                .shared
                .client
                .poster(&self.server.address, &session.token, &job.id, &job.tag)
                .await;
            if got.is_ok() {
                between_frames().await;
            }
            if let Ok(bytes) = got
                && let Ok(t) = gdk::Texture::from_bytes(&bytes)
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

    /// Fills a card with an item. Its poster is asked for once the card is on show: a grid
    /// makes many cards that are never seen (`PERF-4`).
    fn fill(&self, parts: &CardParts, item: &Item) {
        let (title, year, letter) = card_text(item);
        parts.title.set_label(&title);
        parts.year.set_label(&year);
        parts.letter.set_label(&letter);
        parts.letter.set_visible(true);
        parts.picture.set_paintable(gdk::Paintable::NONE);
        parts.picture.set_widget_name("");
        let Some(tag) = &item.poster_tag else { return };
        parts
            .picture
            .set_widget_name(&imagecache::key(&item.id, tag, POSTER_WIDTH));
        if parts.picture.is_mapped() {
            self.want_poster(&parts.picture, &parts.letter);
        }
    }

    /// Shows the poster of a card from memory, or queues it (`PERF-4`).
    fn want_poster(&self, picture: &gtk::Picture, letter: &gtk::Label) {
        let key = picture.widget_name().to_string();
        if key.is_empty() || picture.paintable().is_some() {
            return;
        }
        if let Some(t) = imagecache::memory_get(&key) {
            show_poster(picture, Some(letter), &t);
            return;
        }
        let mut parts = key.rsplitn(3, '-');
        let (_, Some(tag), Some(id)) = (parts.next(), parts.next(), parts.next()) else {
            return;
        };
        self.queue.borrow_mut().push_back(PosterJob {
            id: id.to_owned(),
            tag: tag.to_owned(),
            key,
            picture: picture.downgrade(),
            letter: letter.downgrade(),
        });
        self.wake.notify();
    }

    /// Asks for the poster when the card is shown (`PERF-4`).
    fn arm(self: &Rc<Self>, parts: &CardParts) {
        let (ctx, letter) = (self.clone(), parts.letter.downgrade());
        parts.picture.connect_map(move |p| {
            if let Some(l) = letter.upgrade() {
                ctx.want_poster(p, &l);
            }
        });
    }

    /// A card (`BRW-3`): poster over title and year; the letter stays when there is no poster.
    fn card(self: &Rc<Self>, item: &Item, open: impl Fn() + 'static) -> gtk::Button {
        let button = empty_card();
        if let Some(parts) = CardParts::of(&button) {
            self.arm(&parts);
            self.fill(&parts, item);
        }
        button.connect_clicked(move |_| open());
        button
    }
}

/// Lets a frame be drawn before the next decode, so four posters that arrive together don't
/// hold up one key press (`PERF-7`).
async fn between_frames() {
    glib::timeout_future_with_priority(glib::Priority::DEFAULT_IDLE, Duration::from_millis(1))
        .await;
}

fn show_poster(picture: &gtk::Picture, letter: Option<&gtk::Label>, t: &gdk::Texture) {
    picture.set_paintable(Some(t));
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
        .margin_top(40)
        .margin_bottom(40)
        .margin_start(56)
        .margin_end(56)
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
    // Room for the focus outline, which a scrolled window would otherwise clip.
    let strip = gtk::Box::builder()
        .spacing(24)
        .margin_start(12)
        .margin_end(12)
        .margin_top(12)
        .margin_bottom(12)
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
    let r = gtk::Box::new(gtk::Orientation::Vertical, 14);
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
fn failed(nav: &Rc<Nav>, server: &Server, e: &Error, status: &gtk::Label, retry: &gtk::Button) {
    if *e == Error::Unauthorized {
        screens::session_ended(nav, server);
        return;
    }
    status.set_label(&e.describe(&server.name));
    status.set_visible(true);
    retry.set_visible(true);
    retry.grab_focus();
}

// ---- home (BRW-1, PERF-8 to PERF-10) -----------------------------------------------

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
}

impl HomeView {
    /// Draws the rows. The focus stays on the same place in the same row when it was in them
    /// (`PERF-9`); otherwise it goes to the first card.
    fn show(&self, c: &Rc<Ctx>, data: &Rows) {
        let focus = self
            .rows
            .root()
            .and_downcast::<gtk::Window>()
            .and_then(|w| gtk::prelude::GtkWindowExt::focus(&w));
        let keep = focus.and_then(|f| {
            self.cards.borrow().iter().enumerate().find_map(|(r, row)| {
                row.iter()
                    .position(|b| b.upcast_ref::<gtk::Widget>() == &f)
                    .map(|i| (r, i))
            })
        });
        while let Some(child) = self.rows.first_child() {
            self.rows.remove(&child);
        }
        let mut cards = Vec::new();
        let lists: [(&str, &Vec<Item>, bool); 4] = [
            ("Continue Watching", &data.resume, false),
            ("Next Up", &data.next_up, false),
            ("Recently Added", &data.latest, false),
            ("Libraries", &data.views, true),
        ];
        for (title, items, library) in lists {
            if items.is_empty() {
                continue;
            }
            let row_cards: Vec<_> = items
                .iter()
                .map(|it| {
                    if library {
                        library_card(c, it)
                    } else {
                        open_item_card(c, it)
                    }
                })
                .collect();
            self.rows.append(&row(title, &row_cards));
            cards.push(row_cards);
        }
        let target = keep
            .and_then(|(r, i)| cards.get(r).and_then(|row| row.get(i)))
            .or_else(|| cards.first().and_then(|row| row.first()))
            .cloned();
        *self.cards.borrow_mut() = cards;
        *self.shown.borrow_mut() = Some(data.clone());
        if let Some(t) = target {
            focus_later(&t);
        }
    }
}

pub fn home(nav: &Rc<Nav>, server: &Server) {
    crate::perf::mark("home_open", "");
    let content = body();
    let user = server
        .session
        .as_ref()
        .map(|s| s.user_name.clone())
        .unwrap_or_default();
    content.append(&heading(&server.name, "title-2"));
    content.append(
        &gtk::Label::builder()
            .label(format!("Signed in as {user}"))
            .halign(gtk::Align::Start)
            .css_classes(["dim-label"])
            .build(),
    );
    let status = status_label();
    status.set_label("Loading…");
    let retry = gtk::Button::builder()
        .label("Try again")
        .halign(gtk::Align::Start)
        .visible(false)
        .build();
    let rows = gtk::Box::new(gtk::Orientation::Vertical, 36);
    content.append(&status);
    content.append(&retry);
    content.append(&rows);
    let bottom = gtk::Box::new(gtk::Orientation::Horizontal, 20);
    let out = gtk::Button::with_label("Sign out");
    let servers = gtk::Button::with_label("Servers");
    bottom.append(&out);
    bottom.append(&servers);
    content.append(&bottom);
    nav.push(&page(&content), HINTS.to_vec(), Vec::new(), None);
    let ctx = Ctx::new(nav, server);
    let view = Rc::new(HomeView {
        rows: rows.clone(),
        shown: RefCell::default(),
        cards: RefCell::default(),
    });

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

    // The last home screen, from disk, before the server has answered (`PERF-9`).
    nav.spawn_on_top(glib::clone!(
        #[strong]
        ctx,
        #[strong]
        view,
        #[weak]
        status,
        async move {
            if let Some(cached) = homecache::read(&ctx.server.id).await
                && view.shown.borrow().is_none()
            {
                status.set_visible(false);
                view.show(&ctx, &cached);
                crate::perf::mark("home_cached", "");
            }
        }
    ));

    let load: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[strong]
        ctx,
        #[strong]
        view,
        #[weak]
        status,
        #[weak]
        retry,
        move || {
            if view.shown.borrow().is_none() {
                status.set_label("Loading…");
                status.set_visible(true);
            }
            retry.set_visible(false);
            ctx.nav.clone().spawn_on_top(glib::clone!(
                #[strong]
                ctx,
                #[strong]
                view,
                #[weak]
                status,
                #[weak]
                retry,
                async move {
                    refresh_home(&ctx, &view, &status, &retry).await;
                }
            ));
        }
    ));
    retry.connect_clicked({
        let load = load.clone();
        move |_| load()
    });
    load();
}

/// Asks the server for every row, and the session check, at once (`PERF-8`); a refresh that
/// changes nothing leaves the screen alone (`PERF-9`).
async fn refresh_home(c: &Rc<Ctx>, view: &HomeView, status: &gtk::Label, retry: &gtk::Button) {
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
            failed(&c.nav, &c.server, &e, status, retry);
            return;
        }
    };
    let data = Rows {
        resume,
        next_up: next_up.unwrap_or_default(),
        latest: latest.unwrap_or_default(),
        views,
    };
    status.set_visible(false);
    if view.shown.borrow().as_ref() != Some(&data) {
        view.show(c, &data);
        homecache::write(&c.server.id, &data).await;
    }
    crate::perf::mark("home_content", "");
}

fn open_item_card(c: &Rc<Ctx>, item: &Item) -> gtk::Button {
    let (ctx, it) = (c.clone(), item.clone());
    c.card(item, move || item_page(&ctx, &it))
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

pub fn library(nav: &Rc<Nav>, server: &Server, lib: &Item) {
    crate::perf::mark("library_open", "");
    let screen = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(40)
        .margin_bottom(40)
        .margin_start(56)
        .margin_end(56)
        .build();
    screen.append(&heading(&lib.name, "title-2"));
    let status = status_label();
    status.set_label("Loading…");
    let retry = gtk::Button::builder()
        .label("Try again")
        .halign(gtk::Align::Start)
        .visible(false)
        .build();
    screen.append(&status);
    screen.append(&retry);
    let ctx = Ctx::new(nav, server);
    let model = gio::ListStore::new::<glib::BoxedAnyObject>();
    let pages = Rc::new(Pages {
        total: Cell::new(0),
        loading: Cell::new(false),
    });

    // A card made by the grid has no style until it is placed, so the grid would measure it as
    // tiny and make hundreds of them. A hidden card in the screen is measured instead, and
    // every grid card asks for that size.
    let probe = empty_card();
    if let Some(p) = CardParts::of(&probe) {
        p.title.set_label("0000000000000000");
        p.year.set_label("0000");
    }
    probe.set_opacity(0.0);
    probe.set_can_target(false);
    probe.set_focusable(false);
    probe.set_halign(gtk::Align::Start);
    probe.set_valign(gtk::Align::Start);
    let card_size: Rc<Cell<(i32, i32)>> = Rc::default();
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(glib::clone!(
        #[strong]
        ctx,
        #[strong]
        card_size,
        move |_, obj| {
            let Some(li) = obj.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            li.set_focusable(false);
            let card = empty_card();
            let (w, h) = card_size.get();
            if w > 0 {
                card.set_size_request(w, h);
            }
            card.set_halign(gtk::Align::Start);
            card.set_margin_start(12);
            card.set_margin_end(12);
            card.set_margin_top(14);
            card.set_margin_bottom(14);
            let weak = li.downgrade();
            let c = ctx.clone();
            card.connect_clicked(move |_| {
                if let Some(item) = weak.upgrade().and_then(|li| item_in(&li)) {
                    item_page(&c, &item);
                }
            });
            if let Some(parts) = CardParts::of(&card) {
                ctx.arm(&parts);
            }
            li.set_child(Some(&card));
            crate::perf::mark("card_made", "");
        }
    ));
    let grid = gtk::GridView::builder()
        .model(&gtk::NoSelection::new(Some(model.clone())))
        .min_columns(1)
        .max_columns(14)
        .vexpand(true)
        .build();
    let load_more: LoadMore = Rc::default();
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
            let (Some(item), Some(card)) = (item_in(li), li.child().and_downcast::<gtk::Button>())
            else {
                return;
            };
            if let Some(parts) = CardParts::of(&card) {
                ctx.fill(&parts, &item);
            }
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
        if let Some(card) = obj
            .downcast_ref::<gtk::ListItem>()
            .and_then(|li| li.child())
            .and_downcast::<gtk::Button>()
            .and_then(|b| CardParts::of(&b))
        {
            card.picture.set_widget_name("");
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
    screen.append(&overlay);
    nav.push(&screen, HINTS.to_vec(), Vec::new(), None);

    // One page: appends to the model; the first page also shows the grid and takes focus.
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
        #[weak]
        status,
        #[weak]
        retry,
        #[weak]
        grid,
        move |start| {
            pages.loading.set(true);
            if start == 0 {
                status.set_label("Loading…");
                status.set_visible(true);
                retry.set_visible(false);
            }
            ctx.nav.clone().spawn_on_top(glib::clone!(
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
                #[weak]
                status,
                #[weak]
                retry,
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
                        )
                        .await;
                    pages.loading.set(false);
                    match r {
                        Err(e) if start == 0 => failed(&ctx.nav, &ctx.server, &e, &status, &retry),
                        Err(Error::Unauthorized) => screens::session_ended(&ctx.nav, &ctx.server),
                        Err(_) => {
                            status.set_label("Couldn't load more");
                            status.set_visible(true);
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
                            if start != 0 {
                                status.set_visible(false);
                            }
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
                                    status.set_label("Nothing here yet");
                                    status.set_visible(true);
                                } else {
                                    status.set_visible(false);
                                    focus_grid_later(&grid);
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
    retry.connect_clicked({
        let fetch = fetch.clone();
        move |_| fetch(0)
    });
    fetch(0);
}

/// GTK makes 32 rows of `max_columns` cards for a grid, so a grid that shows 5 columns gets a
/// few more than that, not 14.
fn columns_that_fit(window_width: i32, card_width: i32) -> u32 {
    if window_width <= 0 || card_width <= 0 {
        return 14;
    }
    let fit = (window_width - 2 * 56 - 24) / (card_width + 24);
    (fit.max(1) as u32 + 2).min(14)
}

/// The natural size of a card, in the screen it will be shown in.
fn measure_card(probe: &gtk::Button) -> (i32, i32) {
    let (_, w, _, _) = probe.measure(gtk::Orientation::Horizontal, -1);
    let (_, h, _, _) = probe.measure(gtk::Orientation::Vertical, w);
    (w, h)
}

/// Focus on the first card, with the outline, once the grid is on show.
fn focus_grid_later(grid: &gtk::GridView) {
    let grid = grid.clone();
    glib::timeout_add_local_once(Duration::from_millis(80), move || {
        if let Some(win) = grid.root().and_downcast::<gtk::Window>() {
            win.set_focus_visible(true);
        }
        grid.scroll_to(0, gtk::ListScrollFlags::FOCUS, None);
        let counted = grid.clone();
        glib::timeout_add_local_once(Duration::from_millis(400), move || {
            let (mut n, mut mapped) = (0, 0);
            let mut c = counted.first_child();
            while let Some(w) = c {
                n += 1;
                mapped += i32::from(w.is_mapped());
                c = w.next_sibling();
            }
            crate::perf::mark("grid_children", &format!("{n} mapped={mapped}"));
        });
    });
}

// ---- a title (BRW-4) ---------------------------------------------------------------

fn item_page(ctx: &Rc<Ctx>, item: &Item) {
    let nav = &ctx.nav;
    let content = body();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 48);
    content.append(&row);
    nav.push(&page(&content), HINTS.to_vec(), Vec::new(), None);
    let ictx = Ctx::new(nav, &ctx.server);
    let side = ictx.card(item, || {});
    side.set_sensitive(false);
    side.set_focusable(false);
    row.append(&side);
    let info = gtk::Box::new(gtk::Orientation::Vertical, 18);
    info.append(&heading(&item.name, "title-1"));
    info.append(
        &gtk::Label::builder()
            .label(meta_line(item))
            .halign(gtk::Align::Start)
            .css_classes(["dim-label"])
            .build(),
    );
    info.append(
        &gtk::Label::builder()
            .label(&item.overview)
            .wrap(true)
            .max_width_chars(70)
            .halign(gtk::Align::Start)
            .build(),
    );
    let note = status_label();
    let play = gtk::Button::builder()
        .label("Play")
        .halign(gtk::Align::Start)
        .build();
    play.connect_clicked(glib::clone!(
        #[weak]
        note,
        move |_| note.set_label("Playback is not built yet")
    ));
    info.append(&play);
    info.append(&note);
    row.append(&info);
    focus_later(&play);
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
            poster_tag: None,
            is_folder: false,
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
    }
}
