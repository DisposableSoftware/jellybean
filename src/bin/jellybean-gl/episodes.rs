//! `next` and `previous` and the end of an episode (`GL-45`, `PLAY-8`): the neighbouring
//! episode of the series, across seasons.

use crate::app::App;
use gtk::glib;
use jellybean::jellyfin::{Item, ReportKind};
use jellybean::perf;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

type Episodes = (String, Vec<Item>);

#[derive(Default)]
pub struct Steps {
    /// The episodes of one series, in order across seasons.
    list: Option<Episodes>,
    fetched: Rc<RefCell<Option<Episodes>>>,
    asked: Option<String>,
    /// A step waiting for the list: how far, and whether the file ended.
    want: Option<(i64, bool)>,
    /// The note for the player that starts next (`Next: <title>`).
    pub note: Option<(String, Instant)>,
}

/// The episode `step` away from `current` in the series' order, across seasons (`PLAY-8`).
pub fn neighbour<'a>(episodes: &'a [Item], current: &str, step: i64) -> Option<&'a Item> {
    let at = episodes.iter().position(|e| e.id == current)? as i64;
    usize::try_from(at + step)
        .ok()
        .and_then(|i| episodes.get(i))
}

impl App {
    /// Called every loop: starts a step the player asked for, and finishes it once the
    /// series' episodes are known.
    pub fn tick_steps(&mut self) {
        if let Some(p) = &mut self.player
            && let Some(step) = p.want_step.take()
        {
            let eof = p.eof;
            let series = p
                .item
                .series_id
                .clone()
                .filter(|_| p.item.kind == "Episode");
            match series {
                Some(id) => {
                    self.steps.want = Some((step, eof));
                    if self.steps.list.as_ref().is_none_or(|(s, _)| *s != id)
                        && self.steps.asked.as_deref() != Some(id.as_str())
                    {
                        self.steps.asked = Some(id.clone());
                        let (srv, out) = (self.srv.clone(), self.steps.fetched.clone());
                        glib::MainContext::default().spawn_local(async move {
                            let r = srv
                                .client
                                .episodes(&srv.address, &srv.token, &srv.user_id, &id, None)
                                .await;
                            *out.borrow_mut() = Some((id, r.unwrap_or_default()));
                        });
                    }
                }
                None if eof => self.close_player(),
                None => {}
            }
        }
        if let Some(got) = self.steps.fetched.borrow_mut().take() {
            self.steps.asked = None;
            self.steps.list = Some(got);
        }
        let Some((step, eof)) = self.steps.want else {
            return;
        };
        let Some(current) = self.player.as_ref().map(|p| p.item.clone()) else {
            self.steps.want = None;
            return;
        };
        let Some(list) = self
            .steps
            .list
            .as_ref()
            .filter(|(s, _)| current.series_id.as_deref() == Some(s.as_str()))
        else {
            if self.steps.asked.is_none() {
                self.steps.want = None;
                if eof {
                    self.close_player();
                }
            }
            return;
        };
        self.steps.want = None;
        match neighbour(&list.1, &current.id, step).cloned() {
            Some(ep) => self.switch_episode(ep, step),
            None if eof => self.close_player(),
            None => {}
        }
    }

    fn switch_episode(&mut self, ep: Item, step: i64) {
        perf::mark("episode_step", &ep.id);
        if let Some(mut p) = self.player.take() {
            if let Some(r) = p.stopped_report() {
                self.spawn_report(ReportKind::Stopped, r);
            }
            p.close();
        }
        if let Some(t) = &mut self.title {
            t.item = ep.clone();
        }
        let label = if step > 0 { "Next" } else { "Previous" };
        let note = format!("{label}: {}", ep.name);
        self.start_play(ep);
        self.steps.note = Some((note, Instant::now()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(id: &str) -> Item {
        Item {
            id: id.into(),
            ..Item::default()
        }
    }

    #[test]
    fn the_neighbour_crosses_seasons_and_stops_at_the_ends() {
        let list = [ep("a"), ep("b"), ep("c")];
        assert_eq!(neighbour(&list, "a", 1).map(|e| e.id.as_str()), Some("b"));
        assert_eq!(neighbour(&list, "c", -1).map(|e| e.id.as_str()), Some("b"));
        assert!(neighbour(&list, "a", -1).is_none());
        assert!(neighbour(&list, "c", 1).is_none());
        assert!(neighbour(&list, "zz", 1).is_none());
    }
}
