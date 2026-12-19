//! The poster cache on disk, and the last decoded posters in memory (`PERF-2` to `PERF-4`).

use gtk::{gdk, gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// The cache is trimmed when it is over this size (`PERF-3`).
pub const MAX_BYTES: u64 = 256 * 1024 * 1024;
/// A trim leaves this much.
pub const TRIM_TO: u64 = MAX_BYTES / 4 * 3;
/// A trim runs after this many posters are written.
const TRIM_EVERY: u32 = 100;
/// Decoded posters kept in memory (`PERF-4`, `PERF-13`).
pub const MEMORY: usize = 32;

/// The width to ask for a picture shown `base` px wide at `scale` (the window's scale times the
/// display's): rounded up to a multiple of 100, between `min` and `max` (`PERF-13`).
pub fn width_for(base: f64, scale: f64, min: u32, max: u32) -> u32 {
    let px = (base * scale).ceil().max(1.0) as u32;
    (px.div_ceil(100) * 100).clamp(min, max)
}

struct Sendable(gdk::Texture);
// SAFETY: GdkTexture is immutable and documented as thread-safe; it is only moved, never shared
// as a widget, and the main loop is the only place it is shown (`PERF-12`).
unsafe impl Send for Sendable {}

/// Decodes a picture on a worker thread (`PERF-12`).
pub async fn decode(bytes: glib::Bytes) -> Option<gdk::Texture> {
    gio::spawn_blocking(move || gdk::Texture::from_bytes(&bytes).ok().map(Sendable))
        .await
        .ok()
        .flatten()
        .map(|s| s.0)
}

pub fn dir() -> PathBuf {
    glib::user_cache_dir().join("jellybean").join("posters")
}

/// The file name for a picture: `p` (a poster) or `b` (a backdrop), the item, the image tag
/// and the width asked for (`PERF-2`). The parts have no `-` inside.
pub fn key(kind: &str, id: &str, tag: &str, width: u32) -> String {
    let clean = |s: &str| {
        s.chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect::<String>()
    };
    format!("{kind}-{}-{}-{width}", clean(id), clean(tag))
}

fn file(dir: &Path, key: &str) -> gio::File {
    gio::File::for_path(dir.join(key))
}

pub async fn read(dir: &Path, key: &str) -> Option<glib::Bytes> {
    file(dir, key)
        .load_bytes_future()
        .await
        .ok()
        .map(|(bytes, _)| bytes)
}

/// Removes a file that could not be decoded (`PERF-2`).
pub async fn remove(dir: &Path, key: &str) {
    let _ = file(dir, key).delete_future(glib::Priority::LOW).await;
}

/// Writes a poster in the background. The file appears whole or not at all.
pub async fn write(dir: &Path, key: &str, bytes: &glib::Bytes) {
    thread_local! {
        static MADE: Cell<bool> = const { Cell::new(false) };
    }
    if !MADE.with(Cell::get) {
        let d = dir.to_owned();
        if gio::spawn_blocking(move || std::fs::create_dir_all(d))
            .await
            .is_ok_and(|r| r.is_ok())
        {
            MADE.with(|m| m.set(true));
        }
    }
    let _ = file(dir, key)
        .replace_contents_future(bytes.clone(), None, false, gio::FileCreateFlags::NONE)
        .await;
}

/// True after every `TRIM_EVERY` writes.
pub fn trim_due() -> bool {
    thread_local! {
        static WRITTEN: Cell<u32> = const { Cell::new(0) };
    }
    WRITTEN.with(|w| {
        w.set(w.get() + 1);
        if w.get() >= TRIM_EVERY {
            w.set(0);
            true
        } else {
            false
        }
    })
}

/// What to delete: when the files are over `max` bytes, the oldest written ones until
/// they are at or under `to` (`PERF-3`). Entries are `(name, size, modified)`.
pub fn plan_trim(mut entries: Vec<(String, u64, i64)>, max: u64, to: u64) -> Vec<String> {
    let mut total: u64 = entries.iter().map(|e| e.1).sum();
    if total <= max {
        return Vec::new();
    }
    entries.sort_by_key(|e| e.2);
    let mut out = Vec::new();
    for (name, size, _) in entries {
        if total <= to {
            break;
        }
        total -= size;
        out.push(name);
    }
    out
}

/// Trims the cache directory (`PERF-3`) without blocking the main loop.
pub async fn trim(dir: &Path) {
    let d = gio::File::for_path(dir);
    let Ok(en) = d
        .enumerate_children_future(
            "standard::name,standard::size,time::modified",
            gio::FileQueryInfoFlags::NONE,
            glib::Priority::LOW,
        )
        .await
    else {
        return;
    };
    let mut entries = Vec::new();
    while let Ok(infos) = en.next_files_future(256, glib::Priority::LOW).await {
        if infos.is_empty() {
            break;
        }
        for i in infos {
            entries.push((
                i.name().to_string_lossy().into_owned(),
                i.size().max(0) as u64,
                i.modification_date_time().map_or(0, |t| t.to_unix()),
            ));
        }
    }
    for name in plan_trim(entries, MAX_BYTES, TRIM_TO) {
        let _ = d.child(&name).delete_future(glib::Priority::LOW).await;
    }
}

/// A short list of the most recently used values, the newest last (`PERF-4`).
pub struct Recent<V> {
    items: VecDeque<(String, V)>,
    max: usize,
}

impl<V: Clone> Recent<V> {
    pub fn new(max: usize) -> Self {
        Self {
            items: VecDeque::new(),
            max,
        }
    }

    pub fn get(&mut self, key: &str) -> Option<V> {
        let at = self.items.iter().position(|(k, _)| k == key)?;
        let entry = self.items.remove(at)?;
        let v = entry.1.clone();
        self.items.push_back(entry);
        Some(v)
    }

    pub fn put(&mut self, key: &str, v: V) {
        self.items.retain(|(k, _)| k != key);
        self.items.push_back((key.to_owned(), v));
        while self.items.len() > self.max {
            self.items.pop_front();
        }
    }
}

thread_local! {
    static MEM: RefCell<Recent<gdk::Texture>> = RefCell::new(Recent::new(MEMORY));
}

pub fn memory_get(key: &str) -> Option<gdk::Texture> {
    MEM.with(|m| m.borrow_mut().get(key))
}

pub fn memory_put(key: &str, texture: &gdk::Texture) {
    MEM.with(|m| m.borrow_mut().put(key, texture.clone()));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `PERF-13`: widths fit the card, rounded up.
    #[test]
    fn a_width_fits_the_card_and_rounds_up() {
        assert_eq!(width_for(200.0, 1.0, 200, 400), 200);
        assert_eq!(width_for(200.0, 1.25, 200, 400), 300);
        assert_eq!(width_for(200.0, 4.0, 200, 400), 400);
        assert_eq!(width_for(100.0, 1.0, 200, 400), 200);
        assert_eq!(width_for(288.0, 1.0, 300, 640), 300);
    }

    /// `PERF-2`: item, tag and width name the file; odd characters can't leave the folder.
    #[test]
    fn the_key_names_item_tag_and_width() {
        assert_eq!(key("p", "abc123", "9f", 400), "p-abc123-9f-400");
        assert_eq!(key("b", "../x", "a-b", 640), "b-___x-a_b-640");
        assert_ne!(key("p", "a", "t1", 400), key("p", "a", "t2", 400));
        assert_ne!(key("p", "a", "t", 400), key("b", "a", "t", 400));
    }

    /// `PERF-3`: nothing under the bound; over it, the oldest go until the target.
    #[test]
    fn a_trim_removes_the_oldest_down_to_the_target() {
        let e = |n: &str, size, t| (n.to_owned(), size, t);
        let files = vec![e("c", 40, 30), e("a", 40, 10), e("b", 40, 20)];
        assert!(plan_trim(files.clone(), 120, 90).is_empty(), "at the bound");
        assert_eq!(plan_trim(files.clone(), 100, 70), vec!["a", "b"]);
        assert_eq!(plan_trim(files, 100, 100), vec!["a"], "stops at the target");
        assert!(plan_trim(Vec::new(), 0, 0).is_empty());
    }

    /// `PERF-4`: the list keeps the newest, and a read counts as use.
    #[test]
    fn the_memory_list_drops_the_least_recently_used() {
        let mut r = Recent::new(2);
        r.put("a", 1);
        r.put("b", 2);
        assert_eq!(r.get("a"), Some(1));
        r.put("c", 3);
        assert_eq!(r.get("b"), None, "b was the least recently used");
        assert_eq!(r.get("a"), Some(1));
        assert_eq!(r.get("c"), Some(3));
        r.put("c", 4);
        assert_eq!(r.get("c"), Some(4));
    }

    /// `PERF-2`, `PERF-3`: write, read, trim and remove on a real folder.
    #[test]
    fn a_poster_is_written_read_and_removed() {
        crate::test_support::warm_up();
        let dir = std::env::temp_dir().join(format!("jb-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ctx = glib::MainContext::new();
        ctx.block_on(async {
            assert!(read(&dir, "a-t-400").await.is_none(), "a miss");
            write(&dir, "a-t-400", &glib::Bytes::from_static(b"PNG")).await;
            assert_eq!(&read(&dir, "a-t-400").await.unwrap()[..], b"PNG");
            trim(&dir).await;
            assert!(read(&dir, "a-t-400").await.is_some(), "under the bound");
            remove(&dir, "a-t-400").await;
            assert!(read(&dir, "a-t-400").await.is_none());
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}
