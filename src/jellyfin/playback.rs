//! `PlaybackInfo`: how to play a title (`PLAY-2`).

use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlayMethod {
    DirectPlay,
    DirectStream,
    Transcode,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StreamKind {
    Video,
    Audio,
    Subtitle,
}

/// One stream of a media source. `index` is Jellyfin's, counted over every stream in the
/// file.
#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    pub index: i64,
    pub kind: StreamKind,
    pub language: String,
    pub codec: String,
    pub title: String,
    pub channels: Option<i64>,
    pub is_default: bool,
    /// The address of an external subtitle file.
    pub external_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayInfo {
    pub item_id: String,
    pub media_source_id: String,
    /// The file on the server, for `PLAY-17`.
    pub path: String,
    pub play_session_id: String,
    /// What libmpv plays; it never holds the token (`PLAY-2`).
    pub url: String,
    pub method: PlayMethod,
    pub streams: Vec<Stream>,
    pub default_audio: Option<i64>,
    pub default_subtitle: Option<i64>,
}

/// What a `PlaybackInfo` request asks for besides the title (`PLAY-2`, `STRM-6`, `STRM-7`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlaybackRequest {
    pub start_ticks: i64,
    /// The user's cap in bits per second; `None` is no limit.
    pub max_bitrate: Option<i64>,
    pub audio: Option<i64>,
    /// `None` leaves the choice to the server, `Some(None)` is subtitles off.
    pub subtitle: Option<Option<i64>>,
    /// The title is already a transcode (a track change): the server must put a bitmap
    /// subtitle into the picture (`STRM-8`).
    pub transcode: bool,
}

/// The bitmap subtitle codecs: no text for a transcode to deliver (`STRM-8`).
pub fn is_bitmap_subtitle(codec: &str) -> bool {
    matches!(
        codec.to_ascii_lowercase().as_str(),
        "pgssub"
            | "hdmv_pgs_subtitle"
            | "pgs"
            | "dvdsub"
            | "dvd_subtitle"
            | "dvbsub"
            | "dvb_subtitle"
    )
}

/// The device profile of `PLAY-2`: libmpv with FFmpeg plays any container and codec, so
/// the server direct-plays everything, and a transcode is only the server's own fallback.
/// With the user's cap (`STRM-6`). For a transcode no subtitle is embedded: text comes as a
/// file and a bitmap one is left to the server to burn in (`STRM-8`).
pub fn profile(max_bitrate: Option<i64>, transcode: bool) -> Value {
    let embedded = [
        "ass", "ssa", "srt", "subrip", "vtt", "sub", "pgssub", "dvdsub", "dvbsub",
    ];
    let mut subs: Vec<Value> = if transcode {
        Vec::new()
    } else {
        embedded
            .iter()
            .map(|f| json!({ "Format": f, "Method": "Embed" }))
            .collect()
    };
    for f in ["ass", "ssa", "srt", "subrip", "vtt", "sub"] {
        subs.push(json!({ "Format": f, "Method": "External" }));
    }
    json!({
        "Name": "Jellybean",
        "MaxStreamingBitrate": max_bitrate.unwrap_or(1_000_000_000),
        "DirectPlayProfiles": [{ "Type": "Video" }],
        "TranscodingProfiles": [{
            "Container": "ts",
            "Type": "Video",
            "Protocol": "hls",
            "Context": "Streaming",
            "VideoCodec": "h264",
            "AudioCodec": "aac",
            "MaxAudioChannels": "6",
        }],
        "SubtitleProfiles": subs,
    })
}

impl PlaybackRequest {
    pub fn body(&self, user_id: &str) -> Value {
        let mut v = json!({
            "UserId": user_id,
            "StartTimeTicks": self.start_ticks,
            "AutoOpenLiveStream": false,
            "DeviceProfile": profile(self.max_bitrate, self.transcode),
        });
        if let Some(b) = self.max_bitrate {
            v["MaxStreamingBitrate"] = json!(b);
        }
        if let Some(a) = self.audio {
            v["AudioStreamIndex"] = json!(a);
        }
        if let Some(s) = self.subtitle {
            v["SubtitleStreamIndex"] = json!(s.unwrap_or(-1));
        }
        v
    }
}

pub fn parse_play_info(address: &str, item_id: &str, v: &Value) -> Result<PlayInfo, Error> {
    let session = v["PlaySessionId"].as_str().unwrap_or_default().to_owned();
    let sources = v["MediaSources"].as_array().ok_or(Error::NotPlayable)?;
    for s in sources {
        let direct = s["SupportsDirectPlay"].as_bool().unwrap_or(false);
        let stream = s["SupportsDirectStream"].as_bool().unwrap_or(false);
        let transcode = s["TranscodingUrl"].as_str().filter(|u| !u.is_empty());
        let Some(ms) = s["Id"].as_str() else { continue };
        let (url, method) = if direct || stream {
            (
                format!(
                    "{address}/Videos/{}/stream?static=true&mediaSourceId={}&playSessionId={}",
                    escape(item_id),
                    escape(ms),
                    escape(&session)
                ),
                if direct {
                    PlayMethod::DirectPlay
                } else {
                    PlayMethod::DirectStream
                },
            )
        } else if let Some(t) = transcode {
            (join(address, t), PlayMethod::Transcode)
        } else {
            continue;
        };
        let streams = s["MediaStreams"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|m| parse_stream(address, m, method == PlayMethod::Transcode))
                    .collect()
            })
            .unwrap_or_default();
        return Ok(PlayInfo {
            item_id: item_id.to_owned(),
            media_source_id: ms.to_owned(),
            path: s["Path"].as_str().unwrap_or_default().to_owned(),
            play_session_id: session,
            url,
            method,
            streams,
            default_audio: s["DefaultAudioStreamIndex"].as_i64(),
            default_subtitle: s["DefaultSubtitleStreamIndex"].as_i64().filter(|i| *i >= 0),
        });
    }
    Err(Error::NotPlayable)
}

/// Jellyfin puts the access token into the delivery and transcoding URLs it hands out
/// (`ApiKey=` or `api_key=`); libmpv sends it in a header (`PLAY-2`), so it must not
/// stay in a URL that mpv logs.
pub(super) fn without_token(url: &str) -> String {
    let Some((base, query)) = url.split_once('?') else {
        return url.to_owned();
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|p| {
            let name = p.split('=').next().unwrap_or_default().to_ascii_lowercase();
            name != "apikey" && name != "api_key"
        })
        .collect();
    if kept.is_empty() {
        base.to_owned()
    } else {
        format!("{base}?{}", kept.join("&"))
    }
}

fn join(address: &str, path: &str) -> String {
    let url = if path.starts_with("http://") || path.starts_with("https://") {
        path.to_owned()
    } else {
        format!("{address}/{}", path.trim_start_matches('/'))
    };
    without_token(&url)
}

fn parse_stream(address: &str, m: &Value, transcode: bool) -> Option<Stream> {
    let kind = match m["Type"].as_str()? {
        "Video" => StreamKind::Video,
        "Audio" => StreamKind::Audio,
        "Subtitle" => StreamKind::Subtitle,
        _ => return None,
    };
    let text = |k: &str| m[k].as_str().unwrap_or_default().to_owned();
    Some(Stream {
        index: m["Index"].as_i64()?,
        kind,
        language: text("Language"),
        codec: text("Codec"),
        title: text("Title"),
        channels: m["Channels"].as_i64(),
        is_default: m["IsDefault"].as_bool().unwrap_or(false),
        // A transcode has no subtitle tracks of its own, so a text one it delivers as a file
        // counts as external.
        external_url: (m["IsExternal"].as_bool() == Some(true)
            || (transcode && m["DeliveryMethod"].as_str() == Some("External")))
        .then(|| m["DeliveryUrl"].as_str().map(|u| join(address, u)))
        .flatten(),
    })
}

impl Client {
    /// `POST /Items/{id}/PlaybackInfo` (`PLAY-2`).
    #[cfg(test)]
    pub async fn playback_info(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
        item_id: &str,
        start_ticks: i64,
    ) -> Result<PlayInfo, Error> {
        let req = PlaybackRequest {
            start_ticks,
            ..PlaybackRequest::default()
        };
        self.playback_info_for(address, token, user_id, item_id, &req)
            .await
    }

    /// `PlaybackInfo` with the user's cap and chosen streams (`STRM-6`, `STRM-7`).
    pub async fn playback_info_for(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
        item_id: &str,
        req: &PlaybackRequest,
    ) -> Result<PlayInfo, Error> {
        let path = format!("/Items/{}/PlaybackInfo", escape(item_id));
        let v = self
            .request("POST", address, &path, Some(token), Some(req.body(user_id)))
            .await?;
        parse_play_info(address, item_id, &v)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ReportKind {
    Start,
    Progress,
    Stopped,
}

impl ReportKind {
    fn path(self) -> &'static str {
        match self {
            ReportKind::Start => "/Sessions/Playing",
            ReportKind::Progress => "/Sessions/Playing/Progress",
            ReportKind::Stopped => "/Sessions/Playing/Stopped",
        }
    }
}

impl PlayMethod {
    fn as_str(self) -> &'static str {
        match self {
            PlayMethod::DirectPlay => "DirectPlay",
            PlayMethod::DirectStream => "DirectStream",
            PlayMethod::Transcode => "Transcode",
        }
    }
}

/// What the server is told about a playing title (`PLAY-7`).
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub item_id: String,
    pub media_source_id: String,
    pub play_session_id: String,
    pub position_ticks: i64,
    pub paused: bool,
    pub audio: Option<i64>,
    /// `None` is subtitles off.
    pub subtitle: Option<i64>,
    pub method: PlayMethod,
    pub failed: bool,
}

impl Report {
    pub fn body(&self, kind: ReportKind) -> Value {
        let mut v = json!({
            "ItemId": self.item_id,
            "MediaSourceId": self.media_source_id,
            "PlaySessionId": self.play_session_id,
            "PositionTicks": self.position_ticks,
        });
        if kind == ReportKind::Stopped {
            if self.failed {
                v["Failed"] = json!(true);
            }
            return v;
        }
        v["IsPaused"] = json!(self.paused);
        v["CanSeek"] = json!(true);
        v["PlayMethod"] = json!(self.method.as_str());
        if let Some(a) = self.audio {
            v["AudioStreamIndex"] = json!(a);
        }
        v["SubtitleStreamIndex"] = json!(self.subtitle.unwrap_or(-1));
        v
    }
}

impl Client {
    /// `POST /Sessions/Playing`, `/Progress` and `/Stopped` (`PLAY-7`).
    pub async fn report(
        &self,
        address: &str,
        token: &str,
        kind: ReportKind,
        report: &Report,
    ) -> Result<(), Error> {
        self.request(
            "POST",
            address,
            kind.path(),
            Some(token),
            Some(report.body(kind)),
        )
        .await
        .map(|_| ())
    }
}
