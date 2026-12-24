//! The last home screen, kept on disk so the next visit shows it before the server answers
//! (`PERF-9`).

use crate::jellyfin::{Item, parse_items};
use gtk::{gio, glib, prelude::*};
use serde_json::{Value, json};
use std::path::PathBuf;

/// The rows of the home screen (`BRW-1`, `PERF-10`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rows {
    pub resume: Vec<Item>,
    pub next_up: Vec<Item>,
    pub latest: Vec<Item>,
    pub views: Vec<Item>,
}

fn file(server_id: &str) -> gio::File {
    let clean: String = server_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let path: PathBuf = glib::user_cache_dir()
        .join("jellybean")
        .join(format!("home-{clean}.json"));
    gio::File::for_path(path)
}

pub fn encode(rows: &Rows) -> String {
    let list = |items: &[Item]| Value::Array(items.iter().map(Item::to_json).collect());
    json!({
        "resume": list(&rows.resume),
        "next_up": list(&rows.next_up),
        "latest": list(&rows.latest),
        "views": list(&rows.views),
    })
    .to_string()
}

pub fn decode(data: &[u8]) -> Option<Rows> {
    let v: Value = serde_json::from_slice(data).ok()?;
    let list = |k: &str| parse_items(&Value::Array(v[k].as_array().cloned().unwrap_or_default()));
    v.is_object().then(|| Rows {
        resume: list("resume"),
        next_up: list("next_up"),
        latest: list("latest"),
        views: list("views"),
    })
}

pub async fn read(server_id: &str) -> Option<Rows> {
    let (bytes, _) = file(server_id).load_bytes_future().await.ok()?;
    decode(&bytes)
}

pub async fn write(server_id: &str, rows: &Rows) {
    let f = file(server_id);
    if let Some(parent) = f.parent().and_then(|p| p.path()) {
        let _ = gio::spawn_blocking(move || std::fs::create_dir_all(parent)).await;
    }
    let _ = f
        .replace_contents_future(
            encode(rows).into_bytes(),
            None,
            false,
            gio::FileCreateFlags::NONE,
        )
        .await;
}

/// Signing out, or a session that ended, leaves no list of titles behind.
pub fn forget(server_id: &str) {
    let f = file(server_id);
    glib::spawn_future_local(async move {
        let _ = f.delete_future(glib::Priority::LOW).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, tag: Option<&str>) -> Item {
        Item {
            id: id.into(),
            name: format!("Title {id}"),
            year: Some(1999),
            overview: "Plot.".into(),
            minutes: Some(95),
            poster_tag: tag.map(str::to_owned),
            is_folder: tag.is_none(),
            kind: "Episode".into(),
            series_id: Some("s1".into()),
            series_name: "Series".into(),
            season: Some(2),
            episode: Some(5),
            position_ticks: 1_200_000_000,
            played: false,
            backdrop_id: Some("s1".into()),
            backdrop_tag: Some("bt".into()),
            rating: "PG".into(),
            premiere: Some("2020-03-03".into()),
        }
    }

    /// `PERF-9`: what is written is what comes back; junk gives nothing.
    #[test]
    fn the_rows_survive_the_file() {
        let rows = Rows {
            resume: vec![item("a", Some("t1"))],
            next_up: Vec::new(),
            latest: vec![item("b", Some("t2")), item("c", None)],
            views: vec![item("v", None)],
        };
        assert_eq!(decode(encode(&rows).as_bytes()), Some(rows));
        assert_eq!(decode(b"not json"), None);
        assert_eq!(decode(b"[1]"), None);
        assert_eq!(decode(b"{}"), Some(Rows::default()));
    }

    /// `PERF-9`: write, read and forget on the real cache folder of a private `XDG_CACHE_HOME`
    /// would need the environment; the path is checked instead.
    #[test]
    fn the_file_is_named_by_the_server() {
        crate::test_support::warm_up();
        assert!(
            file("srv 1/..")
                .path()
                .unwrap()
                .ends_with("jellybean/home-srv_1___.json")
        );
    }
}
