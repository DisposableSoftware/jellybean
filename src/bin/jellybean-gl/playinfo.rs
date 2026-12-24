//! Asking the server how to play (`PLAY-2`, `STRM-6` to `STRM-8`), for the first start and for
//! a restart after a track change or a download.

use crate::app::Srv;
use jellybean::jellyfin::{
    Error, PlayInfo, PlayMethod, PlaybackRequest, StreamKind, is_bitmap_subtitle,
};
use jellybean::{config, tracks};

/// `[playback] max_bitrate` in bits per second; none for no limit (`STRM-6`).
pub fn max_bitrate() -> Option<i64> {
    let m = config::get().max_bitrate_mbps;
    (m > 0).then(|| i64::from(m) * 1_000_000)
}

/// Whether a transcode must be asked again so the server burns the chosen subtitle into the
/// picture: a bitmap subtitle has no text to deliver (`STRM-8`).
pub fn needs_burn_in(info: &PlayInfo, subtitle: Option<i64>) -> bool {
    info.method == PlayMethod::Transcode
        && subtitle
            .and_then(|i| {
                info.streams
                    .iter()
                    .find(|s| s.index == i && s.kind == StreamKind::Subtitle)
            })
            .is_some_and(|s| is_bitmap_subtitle(&s.codec))
}

/// `PlaybackInfo` for `item_id`. With `keep`, `req` carries the tracks already chosen.
pub async fn ask(
    srv: &Srv,
    item_id: &str,
    mut req: PlaybackRequest,
    keep: bool,
) -> Result<PlayInfo, Error> {
    req.max_bitrate = max_bitrate();
    let go = |req: PlaybackRequest| async move {
        srv.client
            .playback_info_for(&srv.address, &srv.token, &srv.user_id, item_id, &req)
            .await
    };
    let mut result = go(req.clone()).await;
    if let Ok(info) = &result
        && info.method == PlayMethod::Transcode
        && !req.transcode
    {
        let (audio, subtitle) = if keep {
            (req.audio, req.subtitle.flatten())
        } else {
            tracks::first_choice_with(info, &tracks::prefs_from_config())
        };
        if needs_burn_in(info, subtitle) {
            req.transcode = true;
            req.audio = audio;
            req.subtitle = Some(subtitle);
            result = go(req).await;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellybean::jellyfin::Stream;

    fn info(method: PlayMethod, codec: &str) -> PlayInfo {
        PlayInfo {
            item_id: "i".into(),
            media_source_id: "m".into(),
            path: String::new(),
            play_session_id: "p".into(),
            url: String::new(),
            method,
            streams: vec![Stream {
                index: 3,
                kind: StreamKind::Subtitle,
                language: "eng".into(),
                codec: codec.into(),
                title: String::new(),
                channels: None,
                is_default: false,
                external_url: None,
            }],
            default_audio: None,
            default_subtitle: None,
        }
    }

    #[test]
    fn only_a_bitmap_subtitle_in_a_transcode_is_burnt_in() {
        assert!(needs_burn_in(
            &info(PlayMethod::Transcode, "PGSSUB"),
            Some(3)
        ));
        assert!(!needs_burn_in(
            &info(PlayMethod::Transcode, "subrip"),
            Some(3)
        ));
        assert!(!needs_burn_in(
            &info(PlayMethod::DirectPlay, "PGSSUB"),
            Some(3)
        ));
        assert!(!needs_burn_in(&info(PlayMethod::Transcode, "PGSSUB"), None));
    }
}
