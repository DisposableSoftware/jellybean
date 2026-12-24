//! Audio and subtitle tracks (`PLAY-6`): their names, the way Jellyfin's stream indexes
//! map to libmpv's track ids, and what is chosen first.

use crate::config::SubtitleMode;
use crate::jellyfin::{PlayInfo, RemoteSubtitle, Stream, StreamKind};

pub fn language_name(code: &str) -> String {
    let name = match code.to_ascii_lowercase().as_str() {
        "eng" | "en" => "English",
        "fra" | "fre" | "fr" => "French",
        "deu" | "ger" | "de" => "German",
        "spa" | "es" => "Spanish",
        "ita" | "it" => "Italian",
        "por" | "pt" => "Portuguese",
        "nld" | "dut" | "nl" => "Dutch",
        "swe" | "sv" => "Swedish",
        "nor" | "nob" | "no" => "Norwegian",
        "dan" | "da" => "Danish",
        "fin" | "fi" => "Finnish",
        "pol" | "pl" => "Polish",
        "rus" | "ru" => "Russian",
        "tur" | "tr" => "Turkish",
        "ara" | "ar" => "Arabic",
        "heb" | "he" => "Hebrew",
        "hin" | "hi" => "Hindi",
        "jpn" | "ja" => "Japanese",
        "kor" | "ko" => "Korean",
        "zho" | "chi" | "zh" => "Chinese",
        "" | "und" => "Unknown",
        other => return other.to_uppercase(),
    };
    name.to_owned()
}

fn codec_name(codec: &str) -> String {
    match codec.to_ascii_lowercase().as_str() {
        "subrip" | "srt" => "SRT".into(),
        "pgssub" | "hdmv_pgs_subtitle" => "PGS".into(),
        "dvdsub" | "dvd_subtitle" => "DVD".into(),
        "dvbsub" | "dvb_subtitle" => "DVB".into(),
        "eac3" => "EAC3".into(),
        "truehd" => "TrueHD".into(),
        "" => String::new(),
        other => other.to_uppercase(),
    }
}

fn layout(channels: i64) -> Option<String> {
    Some(match channels {
        1 => "Mono".into(),
        2 => "2.0".into(),
        6 => "5.1".into(),
        8 => "7.1".into(),
        n if n > 0 => format!("{n} ch"),
        _ => return None,
    })
}

/// `English · AC3 5.1 · default` for an audio track, `English · SRT · external` for a
/// subtitle one.
pub fn label(s: &Stream) -> String {
    let mut parts = vec![language_name(&s.language)];
    let mut codec = codec_name(&s.codec);
    if s.kind == StreamKind::Audio
        && let Some(l) = s.channels.and_then(layout)
    {
        codec = if codec.is_empty() {
            l
        } else {
            format!("{codec} {l}")
        };
    }
    if !codec.is_empty() {
        parts.push(codec);
    }
    if s.external_url.is_some() {
        parts.push("external".into());
    }
    if s.is_default {
        parts.push("default".into());
    }
    parts.join(" · ")
}

/// The tracks of one kind in the order libmpv numbers them: a file's own subtitle tracks
/// first, then the external files added after it.
pub fn in_mpv_order(streams: &[Stream], kind: StreamKind) -> Vec<&Stream> {
    let mut v: Vec<&Stream> = streams.iter().filter(|s| s.kind == kind).collect();
    v.sort_by_key(|s| s.external_url.is_some());
    v
}

/// libmpv's track id (from 1) for Jellyfin's stream `index`.
pub fn mpv_id(streams: &[Stream], kind: StreamKind, index: i64) -> Option<i64> {
    in_mpv_order(streams, kind)
        .iter()
        .position(|s| s.index == index)
        .map(|p| p as i64 + 1)
}

/// libmpv's subtitle track id for Jellyfin's stream `index`. A transcode has no subtitle
/// tracks of its own: only the text ones the server delivers as files are there, added in
/// order (`STRM-7`).
pub fn mpv_subtitle_id(info: &PlayInfo, index: i64) -> Option<i64> {
    if info.method != crate::jellyfin::PlayMethod::Transcode {
        return mpv_id(&info.streams, StreamKind::Subtitle, index);
    }
    info.streams
        .iter()
        .filter(|s| s.kind == StreamKind::Subtitle && s.external_url.is_some())
        .position(|s| s.index == index)
        .map(|p| p as i64 + 1)
}

/// The languages the subtitle finder steps through (`PLAY-15`): Settings' list without `Server default`.
pub const SUBTITLE_SEARCH_LANGUAGES: [&str; 12] = [
    "eng", "fra", "deu", "spa", "ita", "por", "nld", "swe", "rus", "jpn", "kor", "zho",
];

/// The three-letter code Jellyfin's subtitle search takes (`PLAY-15`).
pub fn search_language(code: &str) -> String {
    let c = code.to_ascii_lowercase();
    match c.as_str() {
        "" | "server" => "eng".into(),
        "en" => "eng".into(),
        "fr" | "fre" => "fra".into(),
        "de" | "ger" => "deu".into(),
        "es" => "spa".into(),
        "it" => "ita".into(),
        "pt" => "por".into(),
        "nl" | "dut" => "nld".into(),
        "sv" => "swe".into(),
        "ru" => "rus".into(),
        "ja" => "jpn".into(),
        "ko" => "kor".into(),
        "zh" | "chi" => "zho".into(),
        _ => c,
    }
}

/// The next language in Settings' list after `current` (`PLAY-15`).
pub fn next_search_language(current: &str) -> String {
    let list = SUBTITLE_SEARCH_LANGUAGES;
    let at = list.iter().position(|l| *l == current);
    list[at.map_or(0, |i| (i + 1) % list.len())].to_owned()
}

fn thousands(n: i64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `Name · OpenSubtitles · SRT · 8.5 · 1,204 downloads · hearing impaired` (`PLAY-15`).
pub fn remote_label(s: &RemoteSubtitle) -> String {
    let mut parts = vec![if s.name.is_empty() {
        "Unnamed".to_owned()
    } else {
        s.name.clone()
    }];
    if !s.provider.is_empty() {
        parts.push(s.provider.clone());
    }
    if !s.format.is_empty() {
        parts.push(s.format.to_uppercase());
    }
    if let Some(r) = s.rating {
        parts.push(format!("{r:.1}"));
    }
    if let Some(d) = s.downloads {
        parts.push(format!("{} downloads", thousands(d)));
    }
    for (on, text) in [
        (s.hearing_impaired, "hearing impaired"),
        (s.forced, "forced"),
        (s.machine_translated, "machine translated"),
    ] {
        if on {
            parts.push(text.into());
        }
    }
    parts.join(" · ")
}

/// The subtitle file a download added (`PLAY-16`): none until there are more files than
/// before. A server that renumbers its streams changes every address, so the file in the
/// downloaded language that was not listed before wins, else the last one in that language.
pub fn new_subtitle(before: &[Stream], after: &[Stream], language: &str) -> Option<i64> {
    let files = |s: &[Stream]| -> Vec<Stream> {
        s.iter()
            .filter(|s| s.kind == StreamKind::Subtitle && s.external_url.is_some())
            .cloned()
            .collect()
    };
    let (old, new) = (files(before), files(after));
    if new.len() <= old.len() {
        return None;
    }
    let in_language: Vec<&Stream> = new
        .iter()
        .filter(|s| same_language(&s.language, language))
        .collect();
    let pool = if in_language.is_empty() {
        new.iter().collect()
    } else {
        in_language
    };
    pool.iter()
        .find(|s| !old.iter().any(|o| o.external_url == s.external_url))
        .or(pool.last())
        .map(|s| s.index)
}

/// The finder's line about where the file goes (`PLAY-17`).
pub fn save_note(on: Option<bool>) -> Option<&'static str> {
    match on? {
        true => Some("Saved next to the video"),
        false => Some(
            "The server keeps it in its own data folder, not next to the video. An administrator can turn on \"Save subtitles with media\" in the library settings.",
        ),
    }
}

/// What the user wants chosen first (`PLAY-12`).
#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub audio_language: String,
    pub subtitle_language: String,
    pub subtitles: SubtitleMode,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            audio_language: String::new(),
            subtitle_language: String::new(),
            subtitles: SubtitleMode::Auto,
        }
    }
}

/// `en` and `eng` are the same language.
fn same_language(a: &str, b: &str) -> bool {
    !a.is_empty() && !b.is_empty() && language_name(a) == language_name(b)
}

fn first_in_language(streams: &[Stream], kind: StreamKind, language: &str) -> Option<i64> {
    let tracks = in_mpv_order(streams, kind);
    tracks
        .iter()
        .find(|s| same_language(&s.language, language) && s.is_default)
        .or_else(|| tracks.iter().find(|s| same_language(&s.language, language)))
        .map(|s| s.index)
}

/// What plays at first, with the user's preferences in front of the server's default
/// (`PLAY-12`).
/// The preferences in `config.ini` as the app started (the GL app has no live settings).
pub fn prefs_from_config() -> Prefs {
    let c = crate::config::get();
    Prefs {
        audio_language: c.audio_language.clone(),
        subtitle_language: c.subtitle_language.clone(),
        subtitles: c.subtitles,
    }
}

pub fn first_choice_with(info: &PlayInfo, prefs: &Prefs) -> (Option<i64>, Option<i64>) {
    let (server_audio, server_subtitle) = server_choice(info);
    let audio =
        first_in_language(&info.streams, StreamKind::Audio, &prefs.audio_language).or(server_audio);
    let wanted = |streams: &[Stream]| {
        first_in_language(streams, StreamKind::Subtitle, &prefs.subtitle_language)
    };
    let subtitle = match prefs.subtitles {
        SubtitleMode::Off => None,
        SubtitleMode::Always => wanted(&info.streams).or(server_subtitle),
        SubtitleMode::Auto => server_subtitle.or_else(|| {
            let heard = audio
                .and_then(|i| info.streams.iter().find(|s| s.index == i))
                .map(|s| s.language.as_str())
                .unwrap_or_default();
            if same_language(heard, &prefs.subtitle_language) {
                None
            } else {
                wanted(&info.streams)
            }
        }),
    };
    (audio, subtitle)
}

/// The server's first choice: its default audio (else the file's default, else the first
/// track), and its default subtitles, or none.
fn server_choice(info: &PlayInfo) -> (Option<i64>, Option<i64>) {
    let audio = info
        .default_audio
        .filter(|i| mpv_id(&info.streams, StreamKind::Audio, *i).is_some())
        .or_else(|| {
            let tracks = in_mpv_order(&info.streams, StreamKind::Audio);
            tracks
                .iter()
                .find(|s| s.is_default)
                .or(tracks.first())
                .map(|s| s.index)
        });
    let subtitle = info
        .default_subtitle
        .filter(|i| mpv_id(&info.streams, StreamKind::Subtitle, *i).is_some());
    (audio, subtitle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jellyfin::PlayMethod;

    fn stream(index: i64, kind: StreamKind, lang: &str, codec: &str) -> Stream {
        Stream {
            index,
            kind,
            language: lang.into(),
            codec: codec.into(),
            title: String::new(),
            channels: None,
            is_default: false,
            external_url: None,
        }
    }

    fn info(streams: Vec<Stream>, audio: Option<i64>, sub: Option<i64>) -> PlayInfo {
        PlayInfo {
            item_id: "i".into(),
            media_source_id: "m".into(),
            path: String::new(),
            play_session_id: "p".into(),
            url: String::new(),
            method: PlayMethod::DirectPlay,
            streams,
            default_audio: audio,
            default_subtitle: sub,
        }
    }

    #[test]
    fn a_track_reads_like_language_codec_layout_default() {
        let mut a = stream(1, StreamKind::Audio, "eng", "ac3");
        a.channels = Some(6);
        a.is_default = true;
        assert_eq!(label(&a), "English · AC3 5.1 · default");
        let mut b = stream(2, StreamKind::Audio, "fra", "aac");
        b.channels = Some(2);
        assert_eq!(label(&b), "French · AAC 2.0");
        let mut s = stream(3, StreamKind::Subtitle, "", "subrip");
        s.external_url = Some("http://x/s.srt".into());
        assert_eq!(label(&s), "Unknown · SRT · external");
        assert_eq!(
            label(&stream(4, StreamKind::Subtitle, "xyz", "pgssub")),
            "XYZ · PGS"
        );
    }

    #[test]
    fn a_transcode_has_only_the_subtitle_files_it_delivers() {
        let mut file = stream(5, StreamKind::Subtitle, "eng", "subrip");
        file.external_url = Some("http://x/5.srt".into());
        let streams = vec![
            stream(1, StreamKind::Audio, "eng", "aac"),
            stream(4, StreamKind::Subtitle, "fra", "pgssub"),
            file,
        ];
        let mut i = info(streams, Some(1), None);
        assert_eq!(
            mpv_subtitle_id(&i, 4),
            Some(1),
            "a direct play counts the file's own"
        );
        i.method = PlayMethod::Transcode;
        assert_eq!(mpv_subtitle_id(&i, 5), Some(1), "the first file added");
        assert_eq!(mpv_subtitle_id(&i, 4), None, "a bitmap one is burnt in");
    }

    #[test]
    fn jellyfin_indexes_map_to_mpv_ids_per_kind_with_external_subtitles_last() {
        let mut ext = stream(2, StreamKind::Subtitle, "eng", "subrip");
        ext.external_url = Some("http://x".into());
        let streams = vec![
            stream(0, StreamKind::Video, "", "h264"),
            stream(1, StreamKind::Audio, "eng", "aac"),
            ext,
            stream(3, StreamKind::Audio, "fra", "aac"),
            stream(4, StreamKind::Subtitle, "fra", "subrip"),
        ];
        assert_eq!(mpv_id(&streams, StreamKind::Audio, 1), Some(1));
        assert_eq!(mpv_id(&streams, StreamKind::Audio, 3), Some(2));
        assert_eq!(
            mpv_id(&streams, StreamKind::Subtitle, 4),
            Some(1),
            "embedded first"
        );
        assert_eq!(
            mpv_id(&streams, StreamKind::Subtitle, 2),
            Some(2),
            "external after"
        );
        assert_eq!(mpv_id(&streams, StreamKind::Audio, 9), None);
        assert_eq!(
            mpv_id(&streams, StreamKind::Subtitle, 1),
            None,
            "an audio index"
        );
    }

    #[test]
    fn the_first_choice_is_the_servers_then_the_files_default_then_the_first_track() {
        let mut a2 = stream(2, StreamKind::Audio, "fra", "aac");
        let streams = vec![
            stream(1, StreamKind::Audio, "eng", "aac"),
            a2.clone(),
            stream(3, StreamKind::Subtitle, "eng", "subrip"),
        ];
        assert_eq!(
            first_choice_with(&info(streams.clone(), Some(2), Some(3)), &Prefs::default()),
            (Some(2), Some(3))
        );
        assert_eq!(
            first_choice_with(&info(streams.clone(), None, None), &Prefs::default()),
            (Some(1), None)
        );
        a2.is_default = true;
        let s2 = vec![streams[0].clone(), a2, streams[2].clone()];
        assert_eq!(
            first_choice_with(&info(s2, None, None), &Prefs::default()),
            (Some(2), None)
        );
        assert_eq!(
            first_choice_with(&info(streams, Some(99), Some(98)), &Prefs::default()),
            (Some(1), None),
            "an index that is not a track falls back"
        );
    }

    #[test]
    fn language_preferences_come_before_the_servers_default() {
        let streams = vec![
            stream(1, StreamKind::Audio, "eng", "aac"),
            stream(2, StreamKind::Audio, "jpn", "aac"),
            stream(3, StreamKind::Subtitle, "eng", "subrip"),
            stream(4, StreamKind::Subtitle, "fra", "subrip"),
        ];
        let i = info(streams.clone(), Some(1), None);
        let prefs = |a: &str, s: &str, m| Prefs {
            audio_language: a.into(),
            subtitle_language: s.into(),
            subtitles: m,
        };
        let auto = SubtitleMode::Auto;
        assert_eq!(
            first_choice_with(&i, &Prefs::default()),
            (Some(1), None),
            "nothing set"
        );
        assert_eq!(
            first_choice_with(&i, &prefs("ja", "", auto)).0,
            Some(2),
            "ja is jpn"
        );
        assert_eq!(
            first_choice_with(&i, &prefs("deu", "", auto)).0,
            Some(1),
            "none: the server's"
        );
        assert_eq!(
            first_choice_with(&i, &prefs("jpn", "eng", auto)),
            (Some(2), Some(3)),
            "auto: foreign audio gets subtitles"
        );
        assert_eq!(
            first_choice_with(&i, &prefs("eng", "eng", auto)),
            (Some(1), None),
            "auto: audio already in the language"
        );
        assert_eq!(
            first_choice_with(&i, &prefs("eng", "fre", SubtitleMode::Always)),
            (Some(1), Some(4))
        );
        let served = info(streams, Some(1), Some(3));
        assert_eq!(first_choice_with(&served, &prefs("", "", auto)).1, Some(3));
        assert_eq!(
            first_choice_with(&served, &prefs("", "fra", auto)).1,
            Some(3),
            "auto keeps the server's"
        );
        assert_eq!(
            first_choice_with(&served, &prefs("", "fra", SubtitleMode::Always)).1,
            Some(4)
        );
        assert_eq!(
            first_choice_with(&served, &prefs("", "", SubtitleMode::Always)).1,
            Some(3)
        );
        assert_eq!(
            first_choice_with(&served, &prefs("", "fra", SubtitleMode::Off)).1,
            None
        );
        assert_eq!(
            first_choice_with(&served, &prefs("", "zzz", SubtitleMode::Always)).1,
            Some(3),
            "no such track"
        );
    }
}

#[cfg(test)]
mod remote_tests {
    use super::*;
    use crate::jellyfin::{parse_remote_subtitles, save_with_media};
    use serde_json::json;

    fn file(index: i64, lang: &str, url: &str) -> Stream {
        Stream {
            index,
            kind: StreamKind::Subtitle,
            language: lang.into(),
            codec: "subrip".into(),
            title: String::new(),
            channels: None,
            is_default: false,
            external_url: Some(url.into()),
        }
    }

    #[test]
    fn a_result_reads_with_provider_rating_downloads_and_flags() {
        let v = json!([{
            "Id": "a", "Name": "Alien.1979.BluRay", "ProviderName": "OpenSubtitles",
            "Format": "srt", "ThreeLetterISOLanguageName": "eng", "CommunityRating": 8.46,
            "DownloadCount": 1204567, "HearingImpaired": true, "AiTranslated": true
        }, { "Id": "", "Name": "no id" }, { "Id": "b" }]);
        let r = parse_remote_subtitles(&v);
        assert_eq!(r.len(), 2);
        assert_eq!(
            remote_label(&r[0]),
            "Alien.1979.BluRay · OpenSubtitles · SRT · 8.5 · 1,204,567 downloads · hearing impaired · machine translated"
        );
        assert_eq!(remote_label(&r[1]), "Unnamed");
    }

    #[test]
    fn the_search_language_is_three_letters_and_steps_through_the_list() {
        assert_eq!(search_language("en"), "eng");
        assert_eq!(search_language("server"), "eng");
        assert_eq!(search_language(""), "eng");
        assert_eq!(search_language("fra"), "fra");
        assert_eq!(next_search_language("eng"), "fra");
        assert_eq!(next_search_language("zho"), "eng");
        assert_eq!(next_search_language("xxx"), "eng");
    }

    #[test]
    fn the_new_subtitle_is_the_file_that_was_not_listed_before() {
        let before = vec![file(3, "eng", "u3")];
        assert_eq!(new_subtitle(&before, &before, "eng"), None);
        let after = vec![
            file(3, "eng", "u3"),
            file(4, "fra", "u4"),
            file(5, "eng", "u5"),
        ];
        assert_eq!(new_subtitle(&before, &after, "eng"), Some(5));
        assert_eq!(new_subtitle(&before, &after, "fra"), Some(4));
        // The server renumbered every stream: each address changed, the last one in the
        // language wins.
        let renumbered = vec![file(4, "eng", "v4"), file(5, "eng", "v5")];
        assert_eq!(new_subtitle(&before, &renumbered, "eng"), Some(4));
    }

    #[test]
    fn the_save_location_follows_the_library_option() {
        let folders = json!([
            {"Locations": ["/media"], "LibraryOptions": {"SaveSubtitlesWithMedia": false}},
            {"Locations": ["/media/movies/"], "LibraryOptions": {"SaveSubtitlesWithMedia": true}},
        ]);
        let p = "/media/movies/Alien (1979)/Alien.mkv";
        assert_eq!(save_with_media(&folders, p), Some(true));
        assert_eq!(save_with_media(&folders, "/media/shows/a.mkv"), Some(false));
        assert_eq!(save_with_media(&folders, "/mediax/a.mkv"), None);
        assert_eq!(save_with_media(&json!(null), p), None);
        assert_eq!(save_note(Some(true)), Some("Saved next to the video"));
        assert!(
            save_note(Some(false))
                .unwrap()
                .contains("not next to the video")
        );
        assert_eq!(save_note(None), None);
    }
}

#[cfg(test)]
mod real_server_tests {
    use super::*;
    use crate::jellyfin::parse_play_info;

    #[test]
    fn a_real_servers_subtitle_file_is_added_after_the_embedded_tracks() {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("jellyfin/fixtures/playback-info-direct.json"))
                .unwrap();
        let info = parse_play_info("http://s", "i", &v).unwrap();
        assert_eq!(mpv_id(&info.streams, StreamKind::Subtitle, 0), Some(2));
        assert_eq!(mpv_id(&info.streams, StreamKind::Subtitle, 4), Some(1));
    }
}
