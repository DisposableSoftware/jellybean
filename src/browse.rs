//! Home, libraries and a title's page (`BRW-1` to `BRW-6`): a first, shallow cut.

use crate::accounts::Server;
use crate::jellyfin::{Error, Item, LIBRARY_LIMIT};
use crate::player;
use crate::screens::{self, Nav};
use gtk::{gdk, glib, prelude::*};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

/// Posters load at most this many at a time (`BRW-3`).
pub const POSTER_WORKERS: usize = 4;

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

/// A poster to fetch: the item id, the picture to fill and the letter to hide.
type PosterJob = (
    String,
    glib::WeakRef<gtk::Picture>,
    glib::WeakRef<gtk::Label>,
);

/// What a screen needs to build cards and fetch their posters.
struct Ctx {
    nav: Rc<Nav>,
    server: Server,
    queue: RefCell<VecDeque<PosterJob>>,
}

impl Ctx {
    /// Starts the poster workers on the screen on top: leaving it cancels them (`BRW-6`).
    fn new(nav: &Rc<Nav>, server: &Server) -> Rc<Self> {
        let ctx = Rc::new(Self {
            nav: nav.clone(),
            server: server.clone(),
            queue: RefCell::default(),
        });
        for _ in 0..POSTER_WORKERS {
            let c = ctx.clone();
            nav.spawn_on_top(async move {
                loop {
                    let job = c.queue.borrow_mut().pop_front();
                    let Some((id, picture, letter)) = job else {
                        glib::timeout_future(Duration::from_millis(60)).await;
                        continue;
                    };
                    if picture.upgrade().is_none() {
                        continue;
                    }
                    let Some(session) = &c.server.session else {
                        continue;
                    };
                    let got = c
                        .nav
                        .shared
                        .client
                        .poster(&c.server.address, &session.token, &id)
                        .await;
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
        let (title, year, letter) = card_text(item);
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Cover)
            .css_classes(["poster"])
            .build();
        let initial = gtk::Label::builder()
            .label(letter)
            .css_classes(["poster-letter"])
            .build();
        let overlay = gtk::Overlay::builder().child(&picture).build();
        overlay.add_overlay(&initial);
        let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
        col.append(&overlay);
        col.append(
            &gtk::Label::builder()
                .label(title)
                .halign(gtk::Align::Start)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(14)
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
        if item.has_poster {
            self.queue.borrow_mut().push_back((
                item.id.clone(),
                picture.downgrade(),
                initial.downgrade(),
            ));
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

// ---- home (BRW-1) ------------------------------------------------------------------

pub fn home(nav: &Rc<Nav>, server: &Server) {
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
        #[weak]
        status,
        #[weak]
        retry,
        #[weak]
        rows,
        move || {
            status.set_label("Loading…");
            status.set_visible(true);
            retry.set_visible(false);
            let ctx2 = ctx.clone();
            ctx.nav.spawn_on_top(glib::clone!(
                #[strong]
                ctx2,
                #[weak]
                status,
                #[weak]
                retry,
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
                        Err(e) => failed(&c.nav, &c.server, &e, &status, &retry),
                        Ok((resume, views)) => {
                            status.set_visible(false);
                            while let Some(child) = rows.first_child() {
                                rows.remove(&child);
                            }
                            let mut first = None;
                            if !resume.is_empty() {
                                let cards: Vec<_> =
                                    resume.iter().map(|it| open_item_card(c, it)).collect();
                                first = first.or(cards.first().cloned());
                                rows.append(&row("Continue Watching", &cards));
                            }
                            let cards: Vec<_> = views.iter().map(|v| library_card(c, v)).collect();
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
    retry.connect_clicked({
        let load = load.clone();
        move |_| load()
    });
    load();
}

fn open_item_card(c: &Rc<Ctx>, item: &Item) -> gtk::Button {
    let (ctx, it) = (c.clone(), item.clone());
    c.card(item, move || item_page(&ctx, &it))
}

fn library_card(c: &Rc<Ctx>, lib: &Item) -> gtk::Button {
    let (ctx, it) = (c.clone(), lib.clone());
    c.card(lib, move || library(&ctx.nav, &ctx.server, &it))
}

// ---- a library (BRW-2) -------------------------------------------------------------

pub fn library(nav: &Rc<Nav>, server: &Server, lib: &Item) {
    let content = body();
    content.append(&heading(&lib.name, "title-2"));
    let status = status_label();
    status.set_label("Loading…");
    let retry = gtk::Button::builder()
        .label("Try again")
        .halign(gtk::Align::Start)
        .visible(false)
        .build();
    let grid = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .min_children_per_line(1)
        .max_children_per_line(14)
        .row_spacing(28)
        .column_spacing(24)
        .valign(gtk::Align::Start)
        .build();
    content.append(&status);
    content.append(&retry);
    content.append(&grid);
    nav.push(&page(&content), HINTS.to_vec(), Vec::new(), None);
    let ctx = Ctx::new(nav, server);
    let load: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[strong]
        ctx,
        #[strong]
        lib,
        #[weak]
        status,
        #[weak]
        retry,
        #[weak]
        grid,
        #[weak]
        content,
        move || {
            status.set_label("Loading…");
            status.set_visible(true);
            retry.set_visible(false);
            ctx.nav.clone().spawn_on_top(glib::clone!(
                #[strong]
                ctx,
                #[strong]
                lib,
                #[weak]
                status,
                #[weak]
                retry,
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
                        Err(e) => failed(&ctx.nav, &ctx.server, &e, &status, &retry),
                        Ok((items, more)) => {
                            status.set_visible(false);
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
                                status.set_label("Nothing here yet");
                                status.set_visible(true);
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
    retry.connect_clicked({
        let load = load.clone();
        move |_| load()
    });
    load();
}

fn status_text(text: &str) -> gtk::Label {
    let l = status_label();
    l.set_label(text);
    l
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
    row.append(&info);
    fill_info(ctx, &info, item);
}

/// The words and the buttons of a title page (`BRW-4`, `BRW-7`); built again when the
/// user comes back from the player, so the page shows the new state.
fn fill_info(ctx: &Rc<Ctx>, info: &gtk::Box, item: &Item) {
    while let Some(child) = info.first_child() {
        info.remove(&child);
    }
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
    let reload: Rc<dyn Fn()> = Rc::new({
        let (ctx, info, id) = (ctx.clone(), info.downgrade(), item.id.clone());
        move || {
            let (ctx, info, id) = (ctx.clone(), info.clone(), id.clone());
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
                    fill_info(&ctx, &info, &fresh);
                }
            });
        }
    });
    let start = player::start_position(item);
    let button = |label: String, from: f64| {
        let b = gtk::Button::builder()
            .label(label)
            .halign(gtk::Align::Start)
            .build();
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
        let resume = button(format!("Resume from {}", player::format_time(start)), start);
        info.append(&resume);
        info.append(&button("Play from the start".to_owned(), 0.0));
        resume
    } else {
        let play = button("Play".to_owned(), 0.0);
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
}
