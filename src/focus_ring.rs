//! `LOOK-25`: the outline and glow of the focused card live on one widget above the whole
//! screen. A card's own outline sits in its cell, and the cells after it in the widget order
//! (the card to the right, the cards below) paint over it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;

/// Finds the picture tile of a focused card: the box with the class `poster` or `thumb`.
fn tile_of(card: &gtk::Widget) -> Option<gtk::Widget> {
    let mut child = card.first_child();
    while let Some(c) = child {
        if c.has_css_class("poster") || c.has_css_class("thumb") {
            return Some(c);
        }
        if let Some(found) = tile_of(&c) {
            return Some(found);
        }
        child = c.next_sibling();
    }
    None
}

/// Adds the ring to `overlay` and moves it to the tile of whichever card has the focus, every
/// frame while one does (a scroll, a recycled cell and the scale of the card all move it).
pub fn install(window: &gtk::ApplicationWindow, overlay: &gtk::Overlay) {
    let ring = gtk::Box::builder()
        .css_classes(["focus-ring"])
        .can_target(false)
        .focusable(false)
        .visible(false)
        .build();
    overlay.add_overlay(&ring);
    overlay.set_measure_overlay(&ring, false);
    let rect = Rc::new(Cell::new(gtk::gdk::Rectangle::new(0, 0, 0, 0)));
    overlay.connect_get_child_position(glib::clone!(
        #[weak]
        ring,
        #[strong]
        rect,
        #[upgrade_or]
        None,
        move |_, child| (child == ring.upcast_ref::<gtk::Widget>()).then(|| rect.get())
    ));
    let target: Rc<RefCell<Option<glib::WeakRef<gtk::Widget>>>> = Rc::default();
    let tick = Rc::new(RefCell::new(None::<gtk::TickCallbackId>));
    window.connect_focus_widget_notify(glib::clone!(
        #[weak]
        ring,
        #[weak]
        overlay,
        move |w| {
            let card = gtk::prelude::GtkWindowExt::focus(w)
                .filter(|f| f.has_css_class("card"))
                .and_then(|f| tile_of(&f));
            let Some(tile) = card else {
                *target.borrow_mut() = None;
                ring.set_visible(false);
                if let Some(id) = tick.borrow_mut().take() {
                    id.remove();
                }
                return;
            };
            *target.borrow_mut() = Some(tile.downgrade());
            if tick.borrow().is_some() {
                return;
            }
            let (target, rect) = (target.clone(), rect.clone());
            let id = overlay.add_tick_callback(glib::clone!(
                #[weak]
                ring,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move |overlay, _| {
                    let bounds = target
                        .borrow()
                        .as_ref()
                        .and_then(|t| t.upgrade())
                        .filter(|t| t.is_mapped())
                        .and_then(|t| t.compute_bounds(overlay));
                    match bounds {
                        Some(b) => {
                            let r = gtk::gdk::Rectangle::new(
                                b.x().round() as i32,
                                b.y().round() as i32,
                                b.width().round() as i32,
                                b.height().round() as i32,
                            );
                            if r != rect.get() {
                                rect.set(r);
                                overlay.queue_allocate();
                            }
                            ring.set_visible(true);
                        }
                        None => ring.set_visible(false),
                    }
                    glib::ControlFlow::Continue
                }
            ));
            *tick.borrow_mut() = Some(id);
        }
    ));
}
