//! Remote subtitles through the server's providers (`PLAY-14` to `PLAY-17`).

use super::*;

/// One answer of `GET /Items/{id}/RemoteSearch/Subtitles/{language}`.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteSubtitle {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub format: String,
    pub language: String,
    pub rating: Option<f64>,
    pub downloads: Option<i64>,
    pub hearing_impaired: bool,
    pub forced: bool,
    pub machine_translated: bool,
}

pub fn parse_remote_subtitles(v: &Value) -> Vec<RemoteSubtitle> {
    let text = |m: &Value, k: &str| m[k].as_str().unwrap_or_default().to_owned();
    let flag = |m: &Value, k: &str| m[k].as_bool().unwrap_or(false);
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| {
                    let id = m["Id"].as_str().filter(|i| !i.is_empty())?.to_owned();
                    Some(RemoteSubtitle {
                        id,
                        name: text(m, "Name"),
                        provider: text(m, "ProviderName"),
                        format: text(m, "Format"),
                        language: text(m, "ThreeLetterISOLanguageName"),
                        rating: m["CommunityRating"].as_f64().filter(|r| *r > 0.0),
                        downloads: m["DownloadCount"].as_i64().filter(|d| *d > 0),
                        hearing_impaired: flag(m, "HearingImpaired"),
                        forced: flag(m, "Forced"),
                        machine_translated: flag(m, "MachineTranslated") || flag(m, "AiTranslated"),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// What `GET /Users/Me` says of the account (`PLAY-14`, `PLAY-17`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Account {
    pub manages_subtitles: bool,
    pub is_admin: bool,
}

pub fn parse_account(v: &Value) -> Account {
    Account {
        manages_subtitles: v["Policy"]["EnableSubtitleManagement"].as_bool() != Some(false),
        is_admin: v["Policy"]["IsAdministrator"].as_bool() == Some(true),
    }
}

/// `LibraryOptions.SaveSubtitlesWithMedia` of the library that holds `path`, from
/// `GET /Library/VirtualFolders` (`PLAY-17`). The longest matching location wins.
pub fn save_with_media(folders: &Value, path: &str) -> Option<bool> {
    let mut best: Option<(usize, bool)> = None;
    for f in folders.as_array()? {
        let Some(on) = f["LibraryOptions"]["SaveSubtitlesWithMedia"].as_bool() else {
            continue;
        };
        for l in f["Locations"].as_array().into_iter().flatten() {
            let l = l.as_str().unwrap_or_default().trim_end_matches('/');
            let held = !l.is_empty() && path.strip_prefix(l).is_some_and(|r| r.starts_with('/'));
            if held && best.is_none_or(|(n, _)| l.len() > n) {
                best = Some((l.len(), on));
            }
        }
    }
    best.map(|(_, on)| on)
}

impl Client {
    /// `GET /Users/Me`.
    pub async fn account(&self, address: &str, token: &str) -> Result<Account, Error> {
        let v = self
            .request("GET", address, "/Users/Me", Some(token), None)
            .await?;
        Ok(parse_account(&v))
    }

    /// `GET /Items/{id}/RemoteSearch/Subtitles/{language}` (`PLAY-15`).
    pub async fn search_subtitles(
        &self,
        address: &str,
        token: &str,
        item_id: &str,
        language: &str,
    ) -> Result<Vec<RemoteSubtitle>, Error> {
        let path = format!(
            "/Items/{}/RemoteSearch/Subtitles/{}",
            escape(item_id),
            escape(language)
        );
        let v = self
            .request("GET", address, &path, Some(token), None)
            .await?;
        Ok(parse_remote_subtitles(&v))
    }

    /// `POST /Items/{id}/RemoteSearch/Subtitles/{subtitleId}` (`PLAY-16`).
    pub async fn download_subtitle(
        &self,
        address: &str,
        token: &str,
        item_id: &str,
        subtitle_id: &str,
    ) -> Result<(), Error> {
        let path = format!(
            "/Items/{}/RemoteSearch/Subtitles/{}",
            escape(item_id),
            escape(subtitle_id)
        );
        self.request("POST", address, &path, Some(token), None)
            .await
            .map(|_| ())
    }

    /// `GET /Library/VirtualFolders`, for an administrator (`PLAY-17`).
    pub async fn virtual_folders(&self, address: &str, token: &str) -> Result<Value, Error> {
        self.request("GET", address, "/Library/VirtualFolders", Some(token), None)
            .await
    }
}
