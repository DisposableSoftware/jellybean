use crate::accounts::{self, Accounts, Server, Session};
use crate::jellyfin::{Auth, Client, Error};
use crate::self_update::{self, State, Updater};
use crate::{config, discovery, keys};
use gtk::{gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// What every window shares: the saved servers and the HTTP client (`ACCT-15`).
pub struct Shared {
    pub accounts: RefCell<Accounts>,
    pub client: Client,
    pub updater: Rc<Updater>,
}

thread_local! {
    static SHARED: std::cell::OnceCell<Rc<Shared>> = const { std::cell::OnceCell::new() };
}

pub async fn shared() -> Rc<Shared> {
    if let Some(s) = SHARED.with(|s| s.get().cloned()) {
        return s;
    }
    let accounts = accounts::load(&accounts::dir()).await;
    let client = Client::new(&accounts.device_id);
    let updater = Updater::new(
        self_update::Source::real(),
        self_update::running_appimage(),
        accounts::dir(),
        env!("CARGO_PKG_VERSION"),
        config::get().check_updates,
    );
    let loaded = Rc::new(Shared {
        accounts: RefCell::new(accounts),
        client,
        updater: updater.clone(),
    });
    let shared = SHARED.with(|s| s.get_or_init(|| loaded).clone());
    if Rc::ptr_eq(&shared.updater, &updater) {
        glib::spawn_future_local(async move {
            updater.tidy().await;
        });
        let u = shared.updater.clone();
        glib::spawn_future_local(async move {
            u.check(false).await;
        });
        glib::timeout_add_local_once(Duration::from_secs(5), || {
            glib::spawn_future_local(async {
                crate::imagecache::trim(&crate::imagecache::dir()).await;
            });
        });
    }
    shared
}

impl Shared {
    /// Writes `accounts.ini` in the background; a failure is warned about.
    pub fn save(self: &Rc<Self>) {
        let snapshot = self.accounts.borrow().clone();
        glib::spawn_future_local(async move {
            if let Err(e) = accounts::save(&accounts::dir(), &snapshot).await {
                glib::g_warning!(
                    "jellybean",
                    "accounts.ini can't be written: {}",
                    e.message()
                );
            }
        });
    }
}

pub(crate) type Hints = Vec<(&'static str, &'static str)>;
pub(crate) type OptionsFn = Rc<dyn Fn(&gtk::Widget)>;

struct Page {
    widget: gtk::Widget,
    hints: Hints,
    tasks: Vec<glib::JoinHandle<()>>,
    options: Option<OptionsFn>,
}

struct QuitCard {
    scrim: gtk::Widget,
    previous_focus: Option<glib::WeakRef<gtk::Widget>>,
}

/// The screens of one window and the way back through them (`KEY-6`).
pub struct Nav {
    pub shared: Rc<Shared>,
    stack: gtk::Stack,
    bar: gtk::Box,
    content: gtk::Box,
    overlay: gtk::Overlay,
    quit: RefCell<Option<QuitCard>>,
    window: glib::WeakRef<gtk::ApplicationWindow>,
    pages: RefCell<Vec<Page>>,
    next_name: Cell<u32>,
    server: RefCell<Option<Server>>,
}

impl Nav {
    pub fn new(window: &gtk::ApplicationWindow, shared: Rc<Shared>) -> Rc<Self> {
        let stack = gtk::Stack::builder()
            .hexpand(true)
            .vexpand(true)
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(120)
            .build();
        let bar = gtk::Box::builder()
            .spacing(24)
            .halign(gtk::Align::Center)
            .margin_top(12)
            .margin_bottom(12)
            .css_classes(["hint-bar"])
            .build();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&stack);
        content.append(&bar);
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&content));
        window.set_child(Some(&overlay));
        let nav = Rc::new(Self {
            shared,
            stack,
            bar,
            content,
            overlay,
            quit: RefCell::new(None),
            window: window.downgrade(),
            pages: RefCell::new(Vec::new()),
            next_name: Cell::new(0),
            server: RefCell::new(None),
        });
        let weak = Rc::downgrade(&nav);
        let marked: RefCell<Option<glib::WeakRef<gtk::Widget>>> = RefCell::new(None);
        window.connect_focus_widget_notify(move |w| {
            mark_focus(w, &marked);
            if let Some(nav) = weak.upgrade() {
                nav.refresh_hints();
            }
        });
        nav
    }

    /// The server whose home screen is open, for `Sign out` in settings (`SET-8`).
    pub fn server(&self) -> Option<Server> {
        self.server.borrow().clone()
    }

    /// Opens `server` as the one in use (`ACCT-20`).
    pub fn set_server(&self, server: &Server) {
        *self.server.borrow_mut() = Some(server.clone());
        let changed = self.shared.accounts.borrow_mut().use_server(&server.id);
        if changed {
            self.shared.save();
        }
    }

    /// The widget name of the screen on top.
    pub fn top_name(&self) -> Option<String> {
        self.pages
            .borrow()
            .last()
            .map(|p| p.widget.widget_name().to_string())
    }

    pub fn window(&self) -> Option<gtk::ApplicationWindow> {
        self.window.upgrade()
    }

    fn focus_in_text_field(&self) -> bool {
        self.window()
            .and_then(|w| gtk::prelude::GtkWindowExt::focus(&w))
            .is_some_and(|f| f.is::<gtk::Editable>())
    }

    fn refresh_hints(&self) {
        while let Some(child) = self.bar.first_child() {
            self.bar.remove(&child);
        }
        let pages = self.pages.borrow();
        let Some(page) = pages.last() else { return };
        self.bar.set_visible(!page.hints.is_empty());
        for (text, binding) in &page.hints {
            let text = match keys::label(binding) {
                Some(key) => format!("{key}  {text}"),
                None => (*text).to_owned(),
            };
            self.bar.append(
                &gtk::Label::builder()
                    .label(text)
                    .css_classes(["dim-label"])
                    .build(),
            );
        }
        if steam_keyboard_hint(
            self.focus_in_text_field(),
            std::env::var_os("SteamGameId").is_some(),
        ) {
            self.bar.append(
                &gtk::Label::builder()
                    .label("Steam+X  Keyboard")
                    .css_classes(["dim-label"])
                    .build(),
            );
        }
    }

    /// Shows a screen on top of the others. `tasks` are aborted when it is left.
    pub(crate) fn push(
        self: &Rc<Self>,
        widget: &impl IsA<gtk::Widget>,
        hints: Hints,
        tasks: Vec<glib::JoinHandle<()>>,
        options: Option<OptionsFn>,
    ) {
        let n = self.next_name.get();
        self.next_name.set(n + 1);
        let name = format!("page{n}");
        self.stack.add_named(widget, Some(&name));
        self.stack.set_visible_child_name(&name);
        self.pages.borrow_mut().push(Page {
            widget: widget.clone().upcast(),
            hints,
            tasks,
            options,
        });
        self.refresh_hints();
    }

    /// Attaches a background task to the screen on top, to be stopped when it is left.
    pub(crate) fn spawn_on_top(
        self: &Rc<Self>,
        fut: impl std::future::Future<Output = ()> + 'static,
    ) {
        self.spawn(fut);
    }

    fn spawn(self: &Rc<Self>, fut: impl std::future::Future<Output = ()> + 'static) {
        let handle = glib::spawn_future_local(fut);
        if let Some(page) = self.pages.borrow_mut().last_mut() {
            page.tasks.push(handle);
        }
    }

    /// Removes the screen on top without showing the one below: a screen that is replaced
    /// at once by another (`BRW-8`).
    pub(crate) fn drop_top(&self) {
        self.pop_one();
    }

    fn pop_one(&self) {
        let Some(page) = self.pages.borrow_mut().pop() else {
            return;
        };
        for t in &page.tasks {
            t.abort();
        }
        self.stack.remove(&page.widget);
    }

    /// `back`: one screen up, or `Quit Jellybean?` on the first one (`KEY-6`).
    pub fn back(self: &Rc<Self>) {
        if self.quit_open() {
            self.close_quit();
            return;
        }
        if self.pages.borrow().len() > 1 {
            self.pop_one();
            if let Some(page) = self.pages.borrow().last() {
                self.stack.set_visible_child(&page.widget);
            }
            self.refresh_hints();
            self.focus_first();
        } else {
            self.open_quit();
        }
    }

    /// Whether the quit card (`LOOK-23`) is showing.
    pub fn quit_open(&self) -> bool {
        self.quit.borrow().is_some()
    }

    /// The quit card (`KEY-6`, `LOOK-23`): a card over a scrim inside the window. The screen
    /// under it stops taking focus, so the D-pad, `accept` and `back` act on the card only.
    fn open_quit(self: &Rc<Self>) {
        if self.quit_open() {
            return;
        }
        let previous_focus = self
            .window()
            .and_then(|w| gtk::prelude::GtkWindowExt::focus(&w))
            .map(|f| f.downgrade());
        let stay = gtk::Button::builder()
            .label("Stay")
            .css_classes(["primary", "quit-button"])
            .build();
        let quit = gtk::Button::builder()
            .label("Quit")
            .css_classes(["quit-button"])
            .build();
        let buttons = gtk::Box::builder()
            .spacing(24)
            .halign(gtk::Align::Center)
            .homogeneous(true)
            .build();
        buttons.append(&stay);
        buttons.append(&quit);
        let card = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(16)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .vexpand(true)
            .css_classes(["quit-card"])
            .build();
        card.append(
            &gtk::Label::builder()
                .label("Quit Jellybean?")
                .css_classes(["title-2"])
                .build(),
        );
        card.append(
            &gtk::Label::builder()
                .label("Anything playing will stop.")
                .css_classes(["dim-label"])
                .build(),
        );
        card.append(&buttons);
        let scrim = gtk::Box::builder()
            .hexpand(true)
            .vexpand(true)
            .css_classes(["quit-scrim"])
            .build();
        scrim.append(&card);
        self.overlay.add_overlay(&scrim);
        self.content.set_sensitive(false);
        *self.quit.borrow_mut() = Some(QuitCard {
            scrim: scrim.clone().upcast(),
            previous_focus,
        });
        let nav = Rc::downgrade(self);
        stay.connect_clicked(move |_| {
            if let Some(nav) = nav.upgrade() {
                nav.close_quit();
            }
        });
        let window = self.window.clone();
        quit.connect_clicked(move |_| {
            if let Some(app) = window.upgrade().and_then(|w| w.application()) {
                app.quit();
            }
        });
        self.refresh_hints();
        focus_visibly(stay.upcast_ref());
    }

    /// `Stay`: the card goes and the focus returns to where it was.
    fn close_quit(self: &Rc<Self>) {
        let Some(card) = self.quit.borrow_mut().take() else {
            return;
        };
        self.overlay.remove_overlay(&card.scrim);
        self.content.set_sensitive(true);
        let previous = card.previous_focus.and_then(|w| w.upgrade());
        match previous {
            Some(w) if w.is_mapped() => focus_visibly(&w),
            _ => self.focus_first(),
        }
        self.refresh_hints();
    }

    /// `options` on the focused item (`KEY-7`).
    pub fn options(self: &Rc<Self>) {
        if self.quit_open() {
            return;
        }
        let (cb, focus) = {
            let pages = self.pages.borrow();
            let cb = pages.last().and_then(|p| p.options.clone());
            let focus = self
                .window()
                .and_then(|w| gtk::prelude::GtkWindowExt::focus(&w));
            (cb, focus)
        };
        if let (Some(cb), Some(focus)) = (cb, focus) {
            cb(&focus);
        }
    }

    fn abort_top_tasks(&self) {
        if let Some(page) = self.pages.borrow_mut().last_mut() {
            for t in page.tasks.drain(..) {
                t.abort();
            }
        }
    }

    fn focus_first(&self) {
        let top = self.pages.borrow().last().map(|p| p.widget.clone());
        if let Some(top) = top {
            glib::idle_add_local_once(move || {
                if let Some(first) = first_focusable(&top) {
                    focus_visibly(&first);
                }
            });
        }
    }

    /// What the window shows first (`ACCT-19`): the server in use, never the server list.
    pub fn start(self: &Rc<Self>) {
        let target = self.shared.accounts.borrow().in_use().cloned();
        crate::perf::mark(
            "start",
            match &target {
                None => "add_server",
                Some(s) if s.session.is_none() => "sign_in",
                Some(_) => "home",
            },
        );
        match target {
            None => add_server(self),
            Some(server) => open_server(self, &server.id),
        }
    }

    /// Drops every screen.
    pub(crate) fn clear(&self) {
        *self.server.borrow_mut() = None;
        while !self.pages.borrow().is_empty() {
            self.pop_one();
        }
    }

    /// Drops every screen and shows the server list.
    pub fn show_list(self: &Rc<Self>) {
        self.clear();
        self.show_list_on_top();
    }

    /// `Switch server` (`ACCT-1`): the list on top of the screen it was opened from.
    pub(crate) fn switch_server(self: &Rc<Self>) {
        self.show_list_on_top();
    }

    fn show_list_on_top(self: &Rc<Self>) {
        server_list(self);
    }
}

/// `ACCT-18`.
pub fn steam_keyboard_hint(focus_in_text_field: bool, steam_game_id_set: bool) -> bool {
    focus_in_text_field && steam_game_id_set
}

fn page_box() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .margin_top(24)
        .margin_bottom(24)
        .width_request(480)
        .build()
}

fn title(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .css_classes(["title-2"])
        .build()
}

fn note(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .wrap(true)
        .max_width_chars(48)
        .css_classes(["dim-label"])
        .build()
}

fn row_button(id: &str, primary: &str, secondary: &str) -> gtk::Button {
    let inner = gtk::Box::new(gtk::Orientation::Vertical, 2);
    inner.append(
        &gtk::Label::builder()
            .label(primary)
            .halign(gtk::Align::Start)
            .css_classes(["heading"])
            .build(),
    );
    inner.append(
        &gtk::Label::builder()
            .label(secondary)
            .halign(gtk::Align::Start)
            .css_classes(["dim-label"])
            .build(),
    );
    gtk::Button::builder().child(&inner).name(id).build()
}

fn text_button(label: &str) -> gtk::Button {
    gtk::Button::with_label(label)
}

/// A list that is as tall as its rows, up to half the window, then scrolls; it follows the focus
/// with room around it and comes back to the top (`LOOK-21`). The server list showed a 120 px
/// slit, with the first row's outline cut and the rest hidden.
fn scrolled(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let sc = gtk::ScrolledWindow::builder()
        .child(child)
        .focusable(false)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .min_content_height(120)
        .build();
    sc.add_tick_callback(|sc, _| {
        if let Some(h) = sc.root().and_downcast::<gtk::Window>().map(|w| w.height()) {
            let max = (h / 2).max(240);
            if sc.max_content_height() != max {
                sc.set_max_content_height(max);
            }
        }
        glib::ControlFlow::Continue
    });
    crate::browse::keep_page_focus_in_view(&sc, child.upcast_ref());
    sc
}

// --- The server list (ACCT-1 to ACCT-4) ---------------------------------------------

pub fn server_list(nav: &Rc<Nav>) {
    let page = page_box();
    page.append(&title("Servers"));
    page.append(&update_row(nav));
    let status = note("");
    page.append(&status);
    let rows = gtk::Box::new(gtk::Orientation::Vertical, 6);
    rows.add_css_class("focus-room");
    let servers = nav.shared.accounts.borrow().servers.clone();
    let in_use = nav
        .shared
        .accounts
        .borrow()
        .in_use()
        .map(|s| s.id.clone())
        .unwrap_or_default();
    let mut first = None;
    for server in &servers {
        let who = match &server.session {
            Some(s) => format!("{}  ·  {}", server.address, s.user_name),
            None => format!("{}  ·  Not signed in", server.address),
        };
        let button = row_button(&server.id, &server.name, &who);
        button.connect_clicked(glib::clone!(
            #[strong]
            nav,
            #[strong(rename_to = id)]
            server.id,
            move |_| open_server(&nav, &id)
        ));
        if first.is_none() || server.id == in_use {
            first = Some(button.clone());
        }
        rows.append(&button);
    }
    if !servers.is_empty() {
        page.append(&scrolled(&rows));
    }
    let add = text_button("Add server");
    add.connect_clicked(glib::clone!(
        #[strong]
        nav,
        move |_| add_server(&nav)
    ));
    page.append(&add);

    let options: OptionsFn = Rc::new(glib::clone!(
        #[strong]
        nav,
        move |focus: &gtk::Widget| {
            let id = focus
                .ancestor(gtk::Button::static_type())
                .map(|b| b.widget_name().to_string())
                .unwrap_or_default();
            server_options(&nav, &id);
        }
    ));
    nav.push(
        &page,
        vec![
            ("Select", "accept"),
            ("Options", "options"),
            ("Back", "back"),
        ],
        Vec::new(),
        Some(options),
    );
    crate::perf::mark("server_list", "");
    let focus = first.unwrap_or(add);
    glib::timeout_add_local_once(Duration::from_millis(80), move || {
        focus_visibly(focus.upcast_ref());
    });
}

/// `ACCT-3`: sign out or remove the focused server.
fn server_options(nav: &Rc<Nav>, id: &str) {
    let Some(server) = nav.shared.accounts.borrow().find(id).cloned() else {
        return;
    };
    let Some(window) = nav.window() else { return };
    let mut buttons = vec!["Cancel"];
    if server.session.is_some() {
        buttons.push("Sign out");
    }
    buttons.push("Remove");
    let dialog = gtk::AlertDialog::builder()
        .message(server.name.as_str())
        .buttons(buttons.clone())
        .default_button(0)
        .cancel_button(0)
        .modal(true)
        .build();
    let nav = nav.clone();
    dialog.choose(Some(&window), gio::Cancellable::NONE, move |answer| {
        let Ok(i) = answer else { return };
        match buttons.get(i as usize).copied() {
            Some("Sign out") => sign_out(&nav, &server),
            Some("Remove") => confirm_remove(&nav, &server),
            _ => {}
        }
    });
}

fn confirm_remove(nav: &Rc<Nav>, server: &Server) {
    let Some(window) = nav.window() else { return };
    let dialog = gtk::AlertDialog::builder()
        .message(format!("Remove {}?", server.name))
        .buttons(["Keep", "Remove"])
        .default_button(0)
        .cancel_button(0)
        .modal(true)
        .build();
    let (nav, id) = (nav.clone(), server.id.clone());
    dialog.choose(Some(&window), gio::Cancellable::NONE, move |answer| {
        if answer == Ok(1) {
            nav.shared.accounts.borrow_mut().remove(&id);
            nav.shared.save();
            nav.show_list();
        }
    });
}

/// `ACCT-13`.
pub(crate) fn sign_out(nav: &Rc<Nav>, server: &Server) {
    let (nav, server) = (nav.clone(), server.clone());
    glib::spawn_future_local(async move {
        if let Some(session) = &server.session {
            let _ = nav
                .shared
                .client
                .sign_out(&server.address, &session.token)
                .await;
        }
        if let Some(s) = nav.shared.accounts.borrow_mut().find_mut(&server.id) {
            s.session = None;
        }
        nav.shared.save();
        crate::homecache::forget(&server.id);
        nav.show_list();
    });
}

/// The first control a Tab key would reach inside `w`.
pub(crate) fn first_focusable(w: &gtk::Widget) -> Option<gtk::Widget> {
    let mut child = w.first_child();
    while let Some(c) = child {
        if c.is_focusable() && c.is_visible() && c.is_sensitive() && c.is::<gtk::Button>() {
            return Some(c);
        }
        if let Some(found) = first_focusable(&c) {
            return Some(found);
        }
        child = c.next_sibling();
    }
    None
}

/// `LOOK-11`: the focused control carries the class `tv-focus`, which the stylesheet outlines.
/// GTK's own `:focus-visible` follows its idea of keyboard use, which the app's shortcuts
/// (handled before GTK sees the key) do not feed, so the outline is not left to it. For a text
/// field the class goes on the field, not on its inner text widget.
fn mark_focus(
    window: &gtk::ApplicationWindow,
    marked: &RefCell<Option<glib::WeakRef<gtk::Widget>>>,
) {
    if let Some(old) = marked.borrow_mut().take().and_then(|w| w.upgrade()) {
        old.remove_css_class("tv-focus");
    }
    let Some(focus) = gtk::prelude::GtkWindowExt::focus(window) else {
        return;
    };
    let target = if focus.is::<gtk::Editable>() && !focus.is::<gtk::Entry>() {
        focus
            .ancestor(gtk::Entry::static_type())
            .or_else(|| focus.ancestor(gtk::PasswordEntry::static_type()))
            .unwrap_or(focus)
    } else {
        focus
    };
    target.add_css_class("tv-focus");
    *marked.borrow_mut() = Some(target.downgrade());
}

/// Puts the focus on `w` as a keyboard user would, so the outline shows. GTK focuses the first
/// control of a new screen by itself, without the "visible" flag, and `grab_focus` on a widget
/// that already has the focus changes nothing; so the focus is cleared first.
pub(crate) fn focus_visibly(w: &gtk::Widget) {
    let Some(win) = w.root().and_downcast::<gtk::Window>() else {
        w.grab_focus();
        return;
    };
    win.set_focus_visible(true);
    gtk::prelude::GtkWindowExt::set_focus(&win, gtk::Widget::NONE);
    gtk::prelude::GtkWindowExt::set_focus(&win, Some(w));
}

/// A 401: the token is dropped and sign-in opens with a line saying so (`ACCT-12`, `BRW-5`).
pub(crate) fn session_ended(nav: &Rc<Nav>, server: &Server) {
    if let Some(s) = nav.shared.accounts.borrow_mut().find_mut(&server.id) {
        s.session = None;
    }
    nav.shared.save();
    crate::homecache::forget(&server.id);
    nav.clear();
    sign_in_screen(nav, server, &Error::Unauthorized.describe(&server.name));
}

/// `ACCT-2`, `ACCT-12`: a server with a session opens at once; the home screen checks the
/// session along with its rows (`PERF-8`).
fn open_server(nav: &Rc<Nav>, id: &str) {
    let Some(server) = nav.shared.accounts.borrow().find(id).cloned() else {
        return;
    };
    if server.session.is_none() {
        sign_in_screen(nav, &server, "");
        return;
    }
    nav.clear();
    crate::browse::home(nav, &server);
}

// --- Adding a server (ACCT-5 to ACCT-8) ----------------------------------------------

fn add_server(nav: &Rc<Nav>) {
    let page = page_box();
    page.append(&title("Add server"));
    let found_label = note("Looking for servers on this network…");
    page.append(&found_label);
    let found_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    found_box.add_css_class("focus-room");
    page.append(&scrolled(&found_box));
    let enter = text_button("Enter address");
    enter.connect_clicked(glib::clone!(
        #[strong]
        nav,
        move |_| enter_address(&nav)
    ));
    page.append(&enter);
    nav.push(
        &page,
        vec![("Select", "accept"), ("Back", "back")],
        Vec::new(),
        None,
    );
    let nav2 = nav.clone();
    nav.spawn(async move {
        loop {
            let found = discovery::probe(
                &format!("255.255.255.255:{}", discovery::PORT),
                Duration::from_millis(1500),
            )
            .await;
            let saved: Vec<String> = nav2
                .shared
                .accounts
                .borrow()
                .servers
                .iter()
                .map(|s| s.id.clone())
                .collect();
            let had_focus = found_box.first_child().is_some_and(|c| c.has_focus());
            while let Some(child) = found_box.first_child() {
                found_box.remove(&child);
            }
            let mut count = 0;
            for f in found.iter().filter(|f| !saved.contains(&f.id)) {
                let button = row_button(&f.id, &f.name, &f.address);
                button.connect_clicked(glib::clone!(
                    #[strong]
                    nav2,
                    #[strong]
                    f,
                    move |_| {
                        let i = nav2
                            .shared
                            .accounts
                            .borrow_mut()
                            .add(&f.id, &f.name, &f.address);
                        let server = nav2.shared.accounts.borrow().servers[i].clone();
                        nav2.shared.save();
                        sign_in_screen(&nav2, &server, "");
                    }
                ));
                found_box.append(&button);
                count += 1;
            }
            found_label.set_label(if count == 0 {
                "No new servers found on this network."
            } else {
                "Found on this network:"
            });
            if had_focus && let Some(first) = found_box.first_child() {
                first.grab_focus();
            }
            glib::timeout_future(Duration::from_secs(5)).await;
        }
    });
    glib::idle_add_local_once(move || {
        enter.grab_focus();
    });
}

/// `ACCT-7`.
fn enter_address(nav: &Rc<Nav>) {
    let page = page_box();
    page.append(&title("Server address"));
    let entry = gtk::Entry::builder()
        .placeholder_text("192.168.1.5 or https://jellyfin.example.com")
        .input_purpose(gtk::InputPurpose::Url)
        .build();
    page.append(&entry);
    let message = note("");
    page.append(&message);
    let connect = text_button("Connect");
    page.append(&connect);

    let submit = {
        let (nav, entry, message) = (nav.clone(), entry.clone(), message.clone());
        Rc::new(move || {
            let Some(address) = crate::address::parse(&entry.text()) else {
                message.set_label("That isn't an address");
                return;
            };
            message.set_label(&format!("Connecting to {address}…"));
            let (nav, message) = (nav.clone(), message.clone());
            nav.clone().spawn(async move {
                match nav.shared.client.public_info(&address).await {
                    Ok(info) => {
                        let i = nav
                            .shared
                            .accounts
                            .borrow_mut()
                            .add(&info.id, &info.name, &address);
                        let server = nav.shared.accounts.borrow().servers[i].clone();
                        nav.shared.save();
                        sign_in_screen(&nav, &server, "");
                    }
                    Err(e) => message.set_label(&e.describe(&address)),
                }
            });
        })
    };
    entry.connect_activate({
        let submit = submit.clone();
        move |_| submit()
    });
    connect.connect_clicked(move |_| submit());
    nav.push(
        &page,
        vec![("Select", "accept"), ("Back", "back")],
        Vec::new(),
        None,
    );
    glib::idle_add_local_once(move || {
        entry.grab_focus();
    });
}

// --- Signing in (ACCT-9 to ACCT-11) ---------------------------------------------------

fn finish_sign_in(nav: &Rc<Nav>, server: &Server, auth: Auth) {
    if let Some(s) = nav.shared.accounts.borrow_mut().find_mut(&server.id) {
        s.session = Some(Session {
            user_name: auth.user_name,
            user_id: auth.user_id,
            token: auth.token,
        });
    }
    nav.shared.save();
    let server = nav
        .shared
        .accounts
        .borrow()
        .find(&server.id)
        .cloned()
        .unwrap_or_else(|| server.clone());
    nav.clear();
    crate::browse::home(nav, &server);
}

pub(crate) fn sign_in_screen(nav: &Rc<Nav>, server: &Server, message: &str) {
    let page = page_box();
    page.append(&title(&format!("Sign in to {}", server.name)));
    let notice = note(message);
    page.append(&notice);
    let panels = gtk::Stack::new();
    page.append(&panels);

    // Quick Connect panel.
    let qc = gtk::Box::new(gtk::Orientation::Vertical, 12);
    qc.append(&note(
        "On another device signed in to Jellyfin, open Settings, then Quick Connect, and enter this code:",
    ));
    let code = gtk::Label::builder()
        .label("…")
        .css_classes(["title-1"])
        .selectable(false)
        .build();
    code.add_css_class("quick-connect-code");
    qc.append(&code);
    let use_password = text_button("Use password");
    qc.append(&use_password);
    panels.add_named(&qc, Some("qc"));

    // Password panel.
    let pw = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let user = gtk::Entry::builder().placeholder_text("Username").build();
    if let Some(s) = &server.session {
        user.set_text(&s.user_name);
    }
    let pass = gtk::PasswordEntry::builder()
        .placeholder_text("Password")
        .show_peek_icon(true)
        .build();
    let sign_in = text_button("Sign in");
    let use_qc = text_button("Use Quick Connect");
    pw.append(&user);
    pw.append(&pass);
    pw.append(&sign_in);
    pw.append(&use_qc);
    panels.add_named(&pw, Some("pw"));

    if nav.pages.borrow().is_empty() && !nav.shared.accounts.borrow().servers.is_empty() {
        let switch = text_button("Switch server");
        switch.connect_clicked(glib::clone!(
            #[strong]
            nav,
            move |_| nav.switch_server()
        ));
        page.append(&switch);
    }
    let qc_on = Rc::new(Cell::new(false));
    nav.push(
        &page,
        vec![("Select", "accept"), ("Back", "back")],
        Vec::new(),
        None,
    );

    // Start (or restart) the Quick Connect wait.
    let start_qc: Rc<dyn Fn()> = Rc::new({
        let (nav, server, code, notice, panels) = (
            nav.clone(),
            server.clone(),
            code.clone(),
            notice.clone(),
            panels.clone(),
        );
        move || {
            panels.set_visible_child_name("qc");
            let (nav2, server, code, notice) =
                (nav.clone(), server.clone(), code.clone(), notice.clone());
            nav.spawn(async move {
                let result = nav2
                    .shared
                    .client
                    .quick_connect(&server.address, Duration::from_secs(3), |c| {
                        code.set_label(c)
                    })
                    .await;
                match result {
                    Ok(auth) => finish_sign_in(&nav2, &server, auth),
                    Err(e) => notice.set_label(&e.describe(&server.name)),
                }
            });
        }
    });

    use_password.connect_clicked(glib::clone!(
        #[weak]
        panels,
        #[weak]
        user,
        #[strong]
        nav,
        move |_| {
            nav.abort_top_tasks();
            panels.set_visible_child_name("pw");
            user.grab_focus();
        }
    ));
    use_qc.connect_clicked({
        let start_qc = start_qc.clone();
        move |_| start_qc()
    });
    user.connect_activate(glib::clone!(
        #[weak]
        pass,
        move |_| {
            pass.grab_focus();
        }
    ));
    let submit = Rc::new({
        let (nav, server, user, pass, notice) = (
            nav.clone(),
            server.clone(),
            user.clone(),
            pass.clone(),
            notice.clone(),
        );
        move || {
            let (name, password) = (user.text().to_string(), pass.text().to_string());
            if name.is_empty() {
                notice.set_label("Enter your username");
                user.grab_focus();
                return;
            }
            notice.set_label("Signing in…");
            let (nav2, server, notice) = (nav.clone(), server.clone(), notice.clone());
            nav.spawn(async move {
                match nav2
                    .shared
                    .client
                    .sign_in(&server.address, &name, &password)
                    .await
                {
                    Ok(auth) => finish_sign_in(&nav2, &server, auth),
                    Err(Error::Unauthorized) => notice.set_label("Wrong username or password"),
                    Err(e) => notice.set_label(&e.describe(&server.name)),
                }
            });
        }
    });
    pass.connect_activate({
        let submit = submit.clone();
        move |_| submit()
    });
    sign_in.connect_clicked(move |_| submit());

    // Which panel? Quick Connect when the server has it on (ACCT-9).
    panels.set_visible_child_name("pw");
    let (nav2, address, qc_flag, user) = (nav.clone(), server.address.clone(), qc_on, user.clone());
    nav.spawn(async move {
        if nav2.shared.client.quick_connect_enabled(&address).await {
            qc_flag.set(true);
            start_qc();
        } else {
            user.grab_focus();
        }
    });
    glib::idle_add_local_once(move || {
        use_password.grab_focus();
    });
}

// --- Updating Jellybean (UPD-3, UPD-4, UPD-8) -----------------------------------------

/// The text of the update row and its button, from the state (`UPD-3`).
pub fn update_row_text(state: &State, current: &str) -> (String, Option<String>) {
    match state {
        State::Unsupported => ("Updates come from how you installed it".into(), None),
        State::UpToDate => (
            format!("Jellybean {current} is up to date"),
            Some("Check again".into()),
        ),
        State::Checking => ("Checking…".into(), None),
        State::Available(v) => (String::new(), Some(format!("Update to {v}"))),
        State::Downloading(..) | State::Verifying => ("Updating…".into(), None),
        State::Ready(v) => (String::new(), Some(format!("Restart for {v}"))),
        State::Failed(why) => (why.clone(), Some("Check again".into())),
    }
}

/// The row above the servers: a line, and a button when there is something to do.
pub(crate) fn update_row(nav: &Rc<Nav>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let line = note("");
    let button = text_button("");
    row.append(&line);
    row.append(&button);
    let updater = nav.shared.updater.clone();
    button.connect_clicked(glib::clone!(
        #[strong]
        nav,
        move |_| match nav.shared.updater.state() {
            State::Available(_) | State::Ready(_) => update_screen(&nav),
            _ => {
                let u = nav.shared.updater.clone();
                glib::spawn_future_local(async move { u.check(true).await });
            }
        }
    ));
    let (line, button, current) = (
        line.downgrade(),
        button.downgrade(),
        updater.current().to_owned(),
    );
    updater.subscribe(move |state| {
        let (Some(line), Some(button)) = (line.upgrade(), button.upgrade()) else {
            return false;
        };
        let (text, label) = update_row_text(state, &current);
        line.set_label(&text);
        line.set_visible(!text.is_empty());
        match label {
            Some(l) => {
                button.set_label(&l);
                button.set_visible(true);
            }
            None => button.set_visible(false),
        }
        true
    });
    row
}

/// The button on home (`UPD-3`): `Update to <version>` or `Restart for <version>`, and nothing
/// the rest of the time.
pub(crate) fn update_button(nav: &Rc<Nav>) -> gtk::Button {
    let button = text_button("");
    button.set_visible(false);
    button.connect_clicked(glib::clone!(
        #[strong]
        nav,
        move |_| update_screen(&nav)
    ));
    let (weak, current) = (button.downgrade(), nav.shared.updater.current().to_owned());
    nav.shared.updater.subscribe(move |state| {
        let Some(button) = weak.upgrade() else {
            return false;
        };
        match (state, update_row_text(state, &current).1) {
            (State::Available(_) | State::Ready(_), Some(label)) => {
                button.set_label(&label);
                button.set_visible(true);
            }
            (State::Downloading(..) | State::Verifying, _) => {}
            _ => button.set_visible(false),
        }
        true
    });
    button
}

/// Progress, cancel with `back`, and `Restart now` or `Later` once the new file is in place.
fn update_screen(nav: &Rc<Nav>) {
    let page = page_box();
    page.append(&title("Updating Jellybean"));
    let status = note("");
    let bar = gtk::ProgressBar::new();
    let restart = text_button("Restart now");
    let later = text_button("Later");
    page.append(&status);
    page.append(&bar);
    page.append(&restart);
    page.append(&later);
    restart.set_visible(false);
    later.set_visible(false);
    nav.push(
        &page,
        vec![("Select", "accept"), ("Back", "back")],
        Vec::new(),
        None,
    );

    let updater = nav.shared.updater.clone();
    restart.connect_clicked(glib::clone!(
        #[strong]
        nav,
        #[weak]
        status,
        move |_| match nav.shared.updater.restart() {
            Ok(()) => {
                if let Some(app) = nav.window().and_then(|w| w.application()) {
                    app.quit();
                }
            }
            Err(e) => status.set_label(&format!("Could not restart: {e}")),
        }
    ));
    later.connect_clicked(glib::clone!(
        #[strong]
        nav,
        move |_| nav.back()
    ));
    let (status_w, bar_w, restart_w, later_w) = (
        status.downgrade(),
        bar.downgrade(),
        restart.downgrade(),
        later.downgrade(),
    );
    updater.subscribe(move |state| {
        let (Some(status), Some(bar), Some(restart), Some(later)) =
            (status_w.upgrade(), bar_w.upgrade(), restart_w.upgrade(), later_w.upgrade())
        else {
            return false;
        };
        let ready = matches!(state, State::Ready(_));
        restart.set_visible(ready);
        later.set_visible(ready);
        match state {
            State::Downloading(done, total) if *total > 0 => {
                bar.set_fraction(*done as f64 / *total as f64);
                status.set_label(&format!("Downloading… {} of {} MB", done >> 20, total >> 20));
            }
            State::Downloading(..) => status.set_label("Starting…"),
            State::Verifying => {
                bar.set_fraction(1.0);
                status.set_label("Checking the download…");
            }
            State::Ready(v) => {
                bar.set_fraction(1.0);
                status.set_label(&format!(
                    "Jellybean {v} is ready. If Steam shows Jellybean as closed after the restart, open it again from the library."
                ));
                restart.grab_focus();
            }
            State::Failed(why) => status.set_label(why),
            _ => {}
        }
        !matches!(state, State::Failed(_))
    });
    if matches!(updater.state(), State::Available(_)) {
        // The task belongs to this screen: `back` aborts it, which cancels the download.
        nav.spawn(async move { updater.update().await });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// `UPD-3`: what the row says in each state.
    /// `up` reaches the update row from the first server and from `Add server`; run by
    /// `ui_tests::gtk` under scripts/manual/unit.sh (it opens a window).
    pub(crate) fn up_reaches_the_update_row() {
        use crate::accounts::Accounts;
        use crate::self_update::Source;
        let updater = Updater::new(
            Source::local("http://127.0.0.1:1/x".into()).unwrap(),
            None,
            std::env::temp_dir().join(format!("jellybean-test-ui-{}", std::process::id())),
            "0.1.0",
            false,
        );
        let shared = Rc::new(Shared {
            accounts: RefCell::new(Accounts::default()),
            client: Client::new("x"),
            updater: updater.clone(),
        });
        let win = gtk::ApplicationWindow::new(&gtk::Application::new(
            None::<&str>,
            gio::ApplicationFlags::NON_UNIQUE,
        ));
        let nav = Nav::new(&win, shared.clone());
        nav.show_list();
        win.present();
        let ctx = glib::MainContext::default();
        let spin = |ms: u64| {
            let t = std::time::Instant::now();
            while t.elapsed() < Duration::from_millis(ms) {
                ctx.iteration(false);
            }
        };
        spin(600);
        updater.set(State::Available("0.2.0".into()));
        spin(300);
        let label = || {
            gtk::prelude::GtkWindowExt::focus(&win)
                .and_then(|w| w.downcast::<gtk::Button>().ok())
                .and_then(|b| b.label())
                .map(|l| l.to_string())
        };
        assert_eq!(
            label().as_deref(),
            Some("Add server"),
            "focus starts on Add server when there are no servers"
        );
        win.child_focus(gtk::DirectionType::Up);
        assert_eq!(
            label().as_deref(),
            Some("Update to 0.2.0"),
            "up reaches the update row"
        );
        shared
            .accounts
            .borrow_mut()
            .add("srv1", "Home", "http://h:8096");
        nav.show_list();
        spin(500);
        win.child_focus(gtk::DirectionType::Up);
        assert_eq!(
            label().as_deref(),
            Some("Update to 0.2.0"),
            "up reaches it from the first server too"
        );
    }

    fn has_label(w: &gtk::Widget, text: &str) -> bool {
        let own = w
            .downcast_ref::<gtk::Label>()
            .is_some_and(|l| l.label() == text)
            || w.downcast_ref::<gtk::Button>()
                .is_some_and(|b| b.label().is_some_and(|l| l == text));
        let mut child = w.first_child();
        let mut found = own;
        while let Some(c) = child {
            found |= has_label(&c, text);
            child = c.next_sibling();
        }
        found
    }

    /// `ACCT-19`, `ACCT-20`, `ACCT-22`: start-up never shows the server list; run by
    /// `ui_tests::gtk` under scripts/manual/unit.sh (it opens a window).
    pub(crate) fn start_opens_the_server_in_use() {
        let updater = Updater::new(
            crate::self_update::Source::local("http://127.0.0.1:1/x".into()).unwrap(),
            None,
            std::env::temp_dir().join(format!("jellybean-test-start-{}", std::process::id())),
            "0.1.0",
            false,
        );
        let shared = Rc::new(Shared {
            accounts: RefCell::new(crate::accounts::Accounts::default()),
            client: Client::new("x"),
            updater,
        });
        let win = gtk::ApplicationWindow::new(&gtk::Application::new(
            None::<&str>,
            gio::ApplicationFlags::NON_UNIQUE,
        ));
        crate::theme::apply(&win);
        let nav = Nav::new(&win, shared.clone());
        let ctx = glib::MainContext::default();
        let spin = |ms: u64| {
            let t = std::time::Instant::now();
            while t.elapsed() < Duration::from_millis(ms) {
                ctx.iteration(false);
            }
        };
        let root = || win.child().unwrap();
        nav.start();
        win.present();
        spin(500);
        assert!(has_label(&root(), "Add server"), "first run: Add server");
        assert!(!has_label(&root(), "Servers"), "no server list");
        assert!(!has_label(&root(), "Switch server"));
        {
            let mut a = shared.accounts.borrow_mut();
            a.add("one", "One", "http://127.0.0.1:1");
            a.add("two", "Two", "http://127.0.0.1:1");
            a.use_server("one");
        }
        nav.clear();
        nav.start();
        spin(500);
        assert!(has_label(&root(), "Sign in to One"), "the server in use");
        assert!(has_label(&root(), "Switch server"), "ACCT-22");
        assert!(!has_label(&root(), "Servers"), "no server list");
        nav.back();
        spin(200);
        assert!(nav.quit_open(), "back on the first screen asks to quit");
        nav.back();
        nav.switch_server();
        spin(500);
        assert!(
            has_label(&root(), "Servers"),
            "Switch server shows the list"
        );
        nav.back();
        spin(300);
        assert!(has_label(&root(), "Sign in to One"), "back returns");
    }

    /// `KEY-6`, `LOOK-23`: run by `ui_tests::gtk` under scripts/manual/unit.sh (it opens a window).
    pub(crate) fn the_quit_card_asks_and_stays() {
        let updater = Updater::new(
            crate::self_update::Source::local("http://127.0.0.1:1/x".into()).unwrap(),
            None,
            std::env::temp_dir().join(format!("jellybean-test-quit-{}", std::process::id())),
            "0.1.0",
            false,
        );
        let shared = Rc::new(Shared {
            accounts: RefCell::new(crate::accounts::Accounts::default()),
            client: Client::new("x"),
            updater,
        });
        let win = gtk::ApplicationWindow::new(&gtk::Application::new(
            None::<&str>,
            gio::ApplicationFlags::NON_UNIQUE,
        ));
        crate::theme::apply(&win);
        let nav = Nav::new(&win, shared);
        nav.show_list();
        win.present();
        let ctx = glib::MainContext::default();
        let spin = |ms: u64| {
            let t = std::time::Instant::now();
            while t.elapsed() < Duration::from_millis(ms) {
                ctx.iteration(false);
            }
        };
        spin(600);
        let label = || {
            gtk::prelude::GtkWindowExt::focus(&win)
                .and_then(|w| w.downcast::<gtk::Button>().ok())
                .and_then(|b| b.label())
                .map(|l| l.to_string())
        };
        assert_eq!(label().as_deref(), Some("Add server"));
        nav.back();
        spin(200);
        assert!(nav.quit_open());
        assert_eq!(label().as_deref(), Some("Stay"), "focus starts on Stay");
        win.child_focus(gtk::DirectionType::Right);
        assert_eq!(label().as_deref(), Some("Quit"), "right reaches Quit");
        win.child_focus(gtk::DirectionType::Left);
        assert_eq!(label().as_deref(), Some("Stay"));
        win.child_focus(gtk::DirectionType::Down);
        win.child_focus(gtk::DirectionType::Up);
        assert!(
            matches!(label().as_deref(), Some("Stay" | "Quit")),
            "the screen under the card takes no focus"
        );
        nav.options();
        assert!(nav.quit_open(), "options does nothing");
        nav.back();
        spin(200);
        assert!(!nav.quit_open(), "back is Stay");
        assert_eq!(label().as_deref(), Some("Add server"), "focus comes back");
        nav.back();
        spin(100);
        assert_eq!(label().as_deref(), Some("Stay"), "focus is on Stay again");
        gtk::prelude::GtkWindowExt::focus(&win).unwrap().activate();
        spin(400);
        assert!(!nav.quit_open(), "accept on Stay closes the card");
    }

    #[test]
    fn update_row_states() {
        let row = |s| update_row_text(&s, "0.1.0");
        assert_eq!(
            row(State::Unsupported),
            ("Updates come from how you installed it".into(), None)
        );
        assert_eq!(
            row(State::UpToDate),
            (
                "Jellybean 0.1.0 is up to date".into(),
                Some("Check again".into())
            )
        );
        assert_eq!(row(State::Checking), ("Checking…".into(), None));
        assert_eq!(
            row(State::Available("0.3.0".into())).1,
            Some("Update to 0.3.0".into())
        );
        assert_eq!(
            row(State::Ready("0.3.0".into())).1,
            Some("Restart for 0.3.0".into())
        );
        assert_eq!(row(State::Downloading(1, 2)).1, None);
    }
}
