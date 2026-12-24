//! Pictures (`GL-5`): fetched by the shared client through the shared disk cache, decoded on a
//! worker thread, uploaded to GL textures on the GL thread a few per frame, freed by least
//! recent use.

use crate::gfx::Gfx;
use gtk::{gdk, gio, glib, prelude::*};
use jellybean::{imagecache, jellyfin::Client, perf};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Textures kept at most (`GL-5`).
pub const MAX_TEXTURES: usize = 96;
const MAX_INFLIGHT: usize = 6;
const UPLOADS_PER_FRAME: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct Req {
    pub backdrop: bool,
    pub id: String,
    pub tag: String,
    pub width: u32,
}

impl Req {
    pub fn key(&self) -> String {
        imagecache::key(
            if self.backdrop { "b" } else { "p" },
            &self.id,
            &self.tag,
            self.width,
        )
    }
}

struct Decoded {
    key: String,
    size: Option<(i32, i32, Vec<u8>)>,
}

struct Tex {
    tex: glow::Texture,
    size: (i32, i32),
    used: u64,
    born: f32,
    shown: bool,
}

pub struct Images {
    client: Rc<Client>,
    address: String,
    token: String,
    tex: HashMap<String, Tex>,
    failed: HashSet<String>,
    inflight: HashSet<String>,
    queue: Vec<Req>,
    wanted: HashSet<String>,
    /// Set while the focused card is drawn: its picture goes first in the queue (`GL-105`).
    pub urgent: bool,
    ready: Rc<RefCell<Vec<Decoded>>>,
    frame: u64,
    pub uploaded: u64,
    pub fetched: Rc<std::cell::Cell<u64>>,
}

pub struct Got {
    pub tex: glow::Texture,
    pub size: (i32, i32),
    /// 0 to 1 while the picture fades in over its placeholder (`GL-94`).
    pub fade: f32,
}

/// Pixels as premultiplied RGBA, row by row.
fn decode(bytes: &glib::Bytes) -> Option<(i32, i32, Vec<u8>)> {
    let t = gdk::Texture::from_bytes(bytes).ok()?;
    let (w, h) = (t.width(), t.height());
    let mut dl = gdk::TextureDownloader::new(&t);
    dl.set_format(gdk::MemoryFormat::R8g8b8a8Premultiplied);
    let (data, stride) = dl.download_bytes();
    let (w4, stride) = (w as usize * 4, stride);
    let mut out = Vec::with_capacity(w4 * h as usize);
    for y in 0..h as usize {
        out.extend_from_slice(data.get(y * stride..y * stride + w4)?);
    }
    Some((w, h, out))
}

impl Images {
    pub fn new(client: Rc<Client>, address: &str, token: &str) -> Self {
        Self {
            client,
            address: address.to_owned(),
            token: token.to_owned(),
            tex: HashMap::new(),
            failed: HashSet::new(),
            inflight: HashSet::new(),
            queue: Vec::new(),
            wanted: HashSet::new(),
            urgent: false,
            ready: Rc::default(),
            frame: 0,
            uploaded: 0,
            fetched: Rc::default(),
        }
    }

    pub fn begin_frame(&mut self) {
        self.frame += 1;
        self.wanted.clear();
    }

    pub fn failed(&self, req: &Req) -> bool {
        self.failed.contains(&req.key())
    }

    /// The texture of a picture when it is loaded; otherwise asks for it and returns `None`.
    pub fn get(&mut self, req: &Req) -> Option<Got> {
        let key = req.key();
        if let Some(t) = self.tex.get_mut(&key) {
            t.used = self.frame;
            if !t.shown {
                t.shown = true;
                perf::mark("image_shown", &key);
            }
            return Some(Got {
                tex: t.tex,
                size: t.size,
                fade: crate::anim::fade_since(t.born),
            });
        }
        self.wanted.insert(key.clone());
        if !self.failed.contains(&key) && !self.inflight.contains(&key) {
            enqueue(&mut self.queue, req, self.urgent);
        }
        None
    }

    /// Uploads decoded pictures and starts the wanted requests in queue order. Returns true when a
    /// texture arrived (the screen needs a new frame).
    pub fn pump(&mut self, gfx: &Gfx) -> bool {
        let mut changed = false;
        let batch: Vec<Decoded> = {
            let mut r = self.ready.borrow_mut();
            take_batch(&mut r)
        };
        for d in batch {
            self.inflight.remove(&d.key);
            match d.size {
                Some((w, h, px)) => {
                    if let Ok(t) = gfx.make_texture(w, h, &px) {
                        if self.uploaded == 0 {
                            perf::mark("first_poster_uploaded", "");
                        }
                        self.uploaded += 1;
                        self.tex.insert(
                            d.key,
                            Tex {
                                tex: t,
                                size: (w, h),
                                used: self.frame,
                                born: crate::anim::time(),
                                shown: false,
                            },
                        );
                        changed = true;
                    }
                }
                None => {
                    self.failed.insert(d.key);
                }
            }
        }
        if self.tex.len() > MAX_TEXTURES {
            let mut order: Vec<(u64, String)> =
                self.tex.iter().map(|(k, t)| (t.used, k.clone())).collect();
            order.sort();
            for (used, k) in order {
                if self.tex.len() <= MAX_TEXTURES * 3 / 4 || used >= self.frame {
                    break;
                }
                if let Some(t) = self.tex.remove(&k) {
                    gfx.delete_texture(t.tex);
                }
            }
        }
        self.queue.retain(|r| self.wanted.contains(&r.key()));
        while self.inflight.len() < MAX_INFLIGHT {
            if self.queue.is_empty() {
                break;
            }
            let req = self.queue.remove(0);
            let key = req.key();
            self.inflight.insert(key.clone());
            let (client, address, token) = (
                self.client.clone(),
                self.address.clone(),
                self.token.clone(),
            );
            let (ready, fetched) = (self.ready.clone(), self.fetched.clone());
            glib::MainContext::default().spawn_local(async move {
                let dir = imagecache::dir();
                let bytes = match imagecache::read(&dir, &key).await {
                    Some(b) => Some(b),
                    None => {
                        let got = if req.backdrop {
                            client
                                .backdrop(&address, &token, &req.id, &req.tag, req.width)
                                .await
                        } else {
                            client
                                .poster(&address, &token, &req.id, &req.tag, req.width)
                                .await
                        };
                        fetched.set(fetched.get() + 1);
                        match got {
                            Ok(b) => {
                                imagecache::write(&dir, &key, &b).await;
                                Some(b)
                            }
                            Err(_) => None,
                        }
                    }
                };
                let size = match bytes {
                    Some(b) => gio::spawn_blocking(move || decode(&b)).await.ok().flatten(),
                    None => None,
                };
                ready.borrow_mut().push(Decoded { key, size });
            });
        }
        changed
    }

    pub fn busy(&self) -> bool {
        !self.inflight.is_empty() || !self.queue.is_empty() || !self.ready.borrow().is_empty()
    }

    pub fn texture_count(&self) -> usize {
        self.tex.len()
    }
}

/// Adds a request in the order the cards are drawn (top left first, the margin rows last); the
/// focused card's goes to the front, also when it is queued already (`GL-105`).
fn enqueue(queue: &mut Vec<Req>, req: &Req, urgent: bool) {
    let at = queue.iter().position(|q| q == req);
    match (at, urgent) {
        (None, false) => queue.push(req.clone()),
        (None, true) => queue.insert(0, req.clone()),
        (Some(i), true) if i > 0 => {
            let r = queue.remove(i);
            queue.insert(0, r);
        }
        _ => {}
    }
}

/// The pictures to upload this frame: at most `UPLOADS_PER_FRAME`, oldest first. The rest wait
/// for the next frame, and `Images::busy` keeps frames coming until none is left (`GL-105`).
fn take_batch<T>(ready: &mut Vec<T>) -> Vec<T> {
    let n = ready.len().min(UPLOADS_PER_FRAME);
    ready.drain(..n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(id: &str) -> Req {
        Req {
            backdrop: false,
            id: id.into(),
            tag: "t".into(),
            width: 200,
        }
    }

    #[test]
    fn requests_go_in_draw_order_and_the_focused_one_first() {
        let mut q = Vec::new();
        for id in ["a", "b", "c"] {
            enqueue(&mut q, &req(id), false);
        }
        enqueue(&mut q, &req("b"), false);
        assert_eq!(q.iter().map(|r| r.id.as_str()).collect::<String>(), "abc");
        enqueue(&mut q, &req("c"), true);
        enqueue(&mut q, &req("z"), true);
        assert_eq!(q.iter().map(|r| r.id.as_str()).collect::<String>(), "zcab");
    }

    #[test]
    fn uploads_are_capped_per_frame_and_all_get_their_turn() {
        let mut ready: Vec<u32> = (0..8).collect();
        let mut frames = 0;
        let mut order = Vec::new();
        while !ready.is_empty() {
            let b = take_batch(&mut ready);
            assert!(b.len() <= UPLOADS_PER_FRAME);
            order.extend(b);
            frames += 1;
        }
        assert_eq!(frames, 3);
        assert_eq!(order, (0..8).collect::<Vec<_>>());
    }
}
