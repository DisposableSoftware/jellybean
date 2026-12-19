//! Audio and subtitle tracks (`PLAY-6`): their names, the way Jellyfin's stream indexes
//! map to libmpv's track ids, and what is chosen first.

use crate::config::SubtitleMode;
use crate::jellyfin::{PlayInfo, Stream, StreamKind};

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
pub fn first_choice(info: &PlayInfo) -> (Option<i64>, Option<i64>) {
    first_choice_with(info, &crate::settings::track_prefs())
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
