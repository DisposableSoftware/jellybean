//! The player's lists (`GL-43`, `GL-44`): audio and subtitle tracks, and the subtitle
//! finder. This is state and rows; the player acts on what `act` returns.

use crate::input::Action;
use crate::listcard::{self, Row};
use crate::nav::Dir;
use jellybean::jellyfin::{PlayInfo, RemoteSubtitle, StreamKind};
use jellybean::tracks;

/// What a choice row does when picked.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    None,
    Audio(i64),
    Subtitle(Option<i64>),
    Find,
    Language,
    Result(usize),
    Back,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Finder {
    Searching,
    Results(Vec<RemoteSubtitle>),
    Message(String),
    Downloading,
}

#[derive(Debug, PartialEq)]
pub enum Pick {
    None,
    Close,
    Audio(i64),
    Subtitle(Option<i64>),
    OpenFinder,
    NextLanguage,
    Download(usize),
}

pub struct Picker {
    pub finder: Option<Finder>,
    pub language: String,
    pub save_note: Option<&'static str>,
    pub focus: usize,
    pub rows: Vec<Row>,
    entries: Vec<Entry>,
}

/// The audio tracks, then the subtitle tracks with `Off` first, then `Find subtitles` (`PLAY-6`,
/// `PLAY-14`). A transcode holds the one audio track the server chose, and only the subtitle
/// files it delivers; `Off` and the rest are asked of the server again (`STRM-7`).
pub fn track_rows(
    info: &PlayInfo,
    audio: Option<i64>,
    subtitle: Option<i64>,
    can_find: bool,
) -> (Vec<Row>, Vec<Entry>) {
    let mut rows = Vec::new();
    let mut entries = Vec::new();
    let mut push = |r: Row, e: Entry| {
        rows.push(r);
        entries.push(e);
    };
    let audios = tracks::in_mpv_order(&info.streams, StreamKind::Audio);
    if !audios.is_empty() {
        push(Row::Head("Audio".into()), Entry::None);
        for s in audios {
            push(
                Row::choice(tracks::label(s), audio == Some(s.index)),
                Entry::Audio(s.index),
            );
        }
    }
    push(Row::Head("Subtitles".into()), Entry::None);
    push(
        Row::choice("Off", subtitle.is_none()),
        Entry::Subtitle(None),
    );
    for s in tracks::in_mpv_order(&info.streams, StreamKind::Subtitle) {
        push(
            Row::choice(tracks::label(s), subtitle == Some(s.index)),
            Entry::Subtitle(Some(s.index)),
        );
    }
    if can_find {
        push(Row::choice("Find subtitles", false), Entry::Find);
    }
    (rows, entries)
}

/// The finder's rows (`PLAY-15`, `PLAY-17`): the language, the save note, then the results
/// or one line of state with `Back`.
pub fn finder_rows(language: &str, note: Option<&str>, state: &Finder) -> (Vec<Row>, Vec<Entry>) {
    let mut rows = vec![Row::choice(
        format!("Language: {}", tracks::language_name(language)),
        false,
    )];
    let mut entries = vec![Entry::Language];
    if let Some(n) = note {
        rows.push(Row::Line(n.to_owned()));
        entries.push(Entry::None);
    }
    match state {
        Finder::Results(list) => {
            for (i, r) in list.iter().enumerate() {
                rows.push(Row::choice(tracks::remote_label(r), false));
                entries.push(Entry::Result(i));
            }
        }
        other => {
            let line = match other {
                Finder::Searching => "Searching...".to_owned(),
                Finder::Downloading => "Downloading...".to_owned(),
                Finder::Message(m) => m.clone(),
                Finder::Results(_) => String::new(),
            };
            rows.push(Row::Line(line));
            entries.push(Entry::None);
            if !matches!(other, Finder::Downloading) {
                rows.push(Row::choice("Back", false));
                entries.push(Entry::Back);
            }
        }
    }
    (rows, entries)
}

impl Picker {
    pub fn tracks(
        info: &PlayInfo,
        audio: Option<i64>,
        subtitle: Option<i64>,
        can_find: bool,
    ) -> Self {
        let (rows, entries) = track_rows(info, audio, subtitle, can_find);
        Self {
            finder: None,
            language: String::new(),
            save_note: None,
            focus: listcard::first_choice(&rows),
            rows,
            entries,
        }
    }

    pub fn title(&self) -> &'static str {
        if self.finder.is_some() {
            "Find subtitles"
        } else {
            "Audio and subtitles"
        }
    }

    /// Shows the finder in `state` (`PLAY-15`), keeping the focus where it is when the rows
    /// still reach it.
    pub fn set_finder(&mut self, state: Finder) {
        let first = self.finder.is_none();
        let (rows, entries) = finder_rows(&self.language, self.save_note, &state);
        self.rows = rows;
        self.entries = entries;
        self.finder = Some(state);
        if first || self.focus >= self.rows.len() || !self.rows[self.focus].selectable() {
            self.focus = listcard::first_choice(&self.rows);
        }
    }

    pub fn act(&mut self, a: Action) -> Pick {
        match a {
            Action::Move(d @ (Dir::Up | Dir::Down)) => {
                self.focus = listcard::step(&self.rows, self.focus, d == Dir::Down);
                Pick::None
            }
            Action::Back | Action::Options => Pick::Close,
            Action::Accept => match self.entries.get(self.focus) {
                Some(Entry::Audio(i)) => Pick::Audio(*i),
                Some(Entry::Subtitle(s)) => Pick::Subtitle(*s),
                Some(Entry::Find) => Pick::OpenFinder,
                Some(Entry::Language) => Pick::NextLanguage,
                Some(Entry::Result(i)) => Pick::Download(*i),
                Some(Entry::Back) => Pick::Close,
                _ => Pick::None,
            },
            _ => Pick::None,
        }
    }
}

/// The finder's state for a search that failed (`PLAY-15`), in the words of the spec.
pub fn search_failure(status: Option<u32>, reason: &str) -> String {
    match status {
        Some(403) => "This account may not search for subtitles".to_owned(),
        _ => format!("Can't search for subtitles: {reason}"),
    }
}

/// The state for an empty answer: a server with no provider answers the same (`PLAY-15`).
pub fn nothing_found(language: &str) -> String {
    format!(
        "No subtitles found for {}. If the server has no subtitle provider, it answers the same; an administrator adds one in the server's plugins.",
        tracks::language_name(language)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellybean::jellyfin::Stream;

    fn stream(index: i64, kind: StreamKind, lang: &str, codec: &str, ext: bool) -> Stream {
        Stream {
            index,
            kind,
            language: lang.into(),
            codec: codec.into(),
            title: String::new(),
            channels: Some(6),
            is_default: index == 1,
            external_url: ext.then(|| "/s".to_owned()),
        }
    }

    fn info() -> PlayInfo {
        PlayInfo {
            item_id: "i".into(),
            media_source_id: "m".into(),
            path: String::new(),
            play_session_id: "p".into(),
            url: String::new(),
            method: jellybean::jellyfin::PlayMethod::DirectPlay,
            streams: vec![
                stream(0, StreamKind::Video, "", "h264", false),
                stream(1, StreamKind::Audio, "eng", "ac3", false),
                stream(2, StreamKind::Audio, "fra", "aac", false),
                stream(3, StreamKind::Subtitle, "eng", "subrip", false),
                stream(4, StreamKind::Subtitle, "deu", "subrip", true),
            ],
            default_audio: Some(1),
            default_subtitle: None,
        }
    }

    #[test]
    fn audio_comes_first_then_subtitles_with_off_first() {
        let (rows, entries) = track_rows(&info(), Some(1), None, true);
        let labels: Vec<String> = rows
            .iter()
            .map(|r| match r {
                Row::Head(h) => format!("# {h}"),
                Row::Choice { label, current } => {
                    format!("{}{label}", if *current { "*" } else { "" })
                }
                Row::Line(l) => l.clone(),
            })
            .collect();
        assert_eq!(
            labels,
            [
                "# Audio",
                "*English · AC3 5.1 · default",
                "French · AAC 5.1",
                "# Subtitles",
                "*Off",
                "English · SRT",
                "German · SRT · external",
                "Find subtitles"
            ]
        );
        assert_eq!(entries[7], Entry::Find);
        assert_eq!(entries[5], Entry::Subtitle(Some(3)));
    }

    #[test]
    fn find_subtitles_is_left_out_when_the_account_may_not() {
        let (rows, _) = track_rows(&info(), None, None, false);
        assert!(
            !rows
                .iter()
                .any(|r| matches!(r, Row::Choice { label, .. } if label == "Find subtitles"))
        );
    }

    #[test]
    fn a_pick_follows_the_focused_row() {
        let mut p = Picker::tracks(&info(), Some(1), None, true);
        assert_eq!(p.focus, 1);
        p.act(Action::Move(Dir::Down));
        assert_eq!(p.act(Action::Accept), Pick::Audio(2));
        for _ in 0..3 {
            p.act(Action::Move(Dir::Down));
        }
        assert_eq!(p.act(Action::Accept), Pick::Subtitle(Some(4)));
        p.act(Action::Move(Dir::Down));
        assert_eq!(p.act(Action::Accept), Pick::OpenFinder);
        assert_eq!(p.act(Action::Back), Pick::Close);
    }

    #[test]
    fn the_finder_shows_results_or_one_line_with_back() {
        let r = RemoteSubtitle {
            id: "a".into(),
            name: "Rel".into(),
            provider: "OpenSubtitles".into(),
            format: "srt".into(),
            language: "eng".into(),
            rating: Some(8.5),
            downloads: Some(1204),
            hearing_impaired: true,
            forced: false,
            machine_translated: false,
        };
        let mut p = Picker::tracks(&info(), None, None, true);
        p.language = "eng".into();
        p.set_finder(Finder::Searching);
        assert_eq!(p.rows.len(), 3, "language, the line, Back");
        assert_eq!(p.act(Action::Accept), Pick::NextLanguage);
        p.save_note = Some("Saved next to the video");
        p.set_finder(Finder::Results(vec![r]));
        assert_eq!(p.rows.len(), 3, "language, the note, one result");
        p.act(Action::Move(Dir::Down));
        assert_eq!(p.act(Action::Accept), Pick::Download(0));
        p.set_finder(Finder::Downloading);
        assert_eq!(p.rows.len(), 3, "language, note, the line; no Back");
    }

    #[test]
    fn failures_read_as_the_spec_says() {
        assert_eq!(
            search_failure(Some(403), "x"),
            "This account may not search for subtitles"
        );
        assert_eq!(
            search_failure(None, "Can't reach Fake"),
            "Can't search for subtitles: Can't reach Fake"
        );
        assert!(nothing_found("fra").starts_with("No subtitles found for French."));
    }
}
