use gtk::{gio, glib};
use serde_json::{Value, json};
use soup::prelude::*;
use std::time::Duration;

#[derive(Debug, PartialEq)]
pub enum Error {
    Unreachable,
    Timeout,
    Tls,
    NoTls,
    NotJellyfin,
    Unauthorized,
    Status(u32),
}

impl Error {
    /// The line shown to the user (`ACCT-7`, `ACCT-17`); `who` is the server or address.
    pub fn describe(&self, who: &str) -> String {
        match self {
            Error::Unreachable => format!("Can't reach {who}"),
            Error::Timeout => format!("{who} took too long to answer"),
            Error::Tls => format!("Can't verify {who}'s certificate"),
            Error::NoTls => "This build can't make https connections".into(),
            Error::NotJellyfin => "That isn't a Jellyfin server".into(),
            Error::Unauthorized => "Your session ended. Sign in again.".into(),
            Error::Status(code) => format!("{who} answered with error {code}"),
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct PublicInfo {
    pub id: String,
    pub name: String,
}

#[derive(Debug, PartialEq)]
pub struct Code {
    pub code: String,
    pub secret: String,
}

#[derive(Debug, PartialEq)]
pub struct Auth {
    pub token: String,
    pub user_id: String,
    pub user_name: String,
}

pub struct Client {
    session: soup::Session,
    device_id: String,
    device_name: String,
}

impl Client {
    pub fn new(device_id: &str) -> Self {
        Self::with_timeout(device_id, 15)
    }

    /// `ACCT-16`: requests time out after `seconds`.
    pub fn with_timeout(device_id: &str, seconds: u32) -> Self {
        // libsoup allows 2 connections to a host by default, so the home rows and four posters
        // would queue behind each other (`PERF-8`).
        let session = soup::Session::builder()
            .max_conns_per_host(8)
            .max_conns(16)
            .build();
        session.set_timeout(seconds);
        session.set_idle_timeout(seconds);
        Self {
            session,
            device_id: device_id.to_owned(),
            device_name: glib::host_name().to_string(),
        }
    }

    /// The `Authorization` header (`ACCT-14`).
    pub fn auth_header(&self, token: Option<&str>) -> String {
        let clean = |s: &str| s.replace(['"', '\\'], "");
        let mut h = format!(
            "MediaBrowser Client=\"Jellybean\", Device=\"{}\", DeviceId=\"{}\", Version=\"{}\"",
            clean(&self.device_name),
            clean(&self.device_id),
            env!("CARGO_PKG_VERSION")
        );
        if let Some(token) = token {
            h.push_str(&format!(", Token=\"{}\"", clean(token)));
        }
        h
    }

    async fn request(
        &self,
        method: &str,
        address: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> Result<Value, Error> {
        let bytes = self.send(method, address, path, token, body).await?;
        Ok(serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn send(
        &self,
        method: &str,
        address: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> Result<glib::Bytes, Error> {
        let msg = soup::Message::new(method, &format!("{address}{path}"))
            .map_err(|_| Error::Unreachable)?;
        if let Some(headers) = msg.request_headers() {
            headers.append("Authorization", &self.auth_header(token));
            headers.append("Accept", "application/json");
        }
        if let Some(body) = body {
            msg.set_request_body_from_bytes(
                Some("application/json"),
                Some(&glib::Bytes::from_owned(body.to_string().into_bytes())),
            );
        }
        let bytes = self
            .session
            .send_and_read_future(&msg, glib::Priority::DEFAULT)
            .await
            .map_err(|e| classify(&e))?;
        match msg.status_code() {
            200..=299 => Ok(bytes),
            401 => Err(Error::Unauthorized),
            code => Err(Error::Status(code)),
        }
    }

    /// `GET /System/Info/Public` (`ACCT-7`).
    pub async fn public_info(&self, address: &str) -> Result<PublicInfo, Error> {
        let v = self
            .request("GET", address, "/System/Info/Public", None, None)
            .await?;
        match (v["Id"].as_str(), v["ServerName"].as_str()) {
            (Some(id), name) if !id.is_empty() => Ok(PublicInfo {
                id: id.to_owned(),
                name: name.unwrap_or(address).to_owned(),
            }),
            _ => Err(Error::NotJellyfin),
        }
    }

    /// `GET /QuickConnect/Enabled`; a failure counts as off (`ACCT-9`).
    pub async fn quick_connect_enabled(&self, address: &str) -> bool {
        matches!(
            self.request("GET", address, "/QuickConnect/Enabled", None, None)
                .await,
            Ok(Value::Bool(true))
        )
    }

    async fn initiate(&self, address: &str) -> Result<Code, Error> {
        let v = self
            .request("POST", address, "/QuickConnect/Initiate", None, None)
            .await?;
        match (v["Code"].as_str(), v["Secret"].as_str()) {
            (Some(code), Some(secret)) => Ok(Code {
                code: code.to_owned(),
                secret: secret.to_owned(),
            }),
            _ => Err(Error::NotJellyfin),
        }
    }

    async fn authenticated(&self, address: &str, secret: &str) -> Result<bool, Error> {
        let v = self
            .request(
                "GET",
                address,
                &format!(
                    "/QuickConnect/Connect?secret={}",
                    glib::Uri::escape_string(secret, None, false)
                ),
                None,
                None,
            )
            .await?;
        Ok(v["Authenticated"].as_bool().unwrap_or(false))
    }

    fn auth_result(v: &Value) -> Result<Auth, Error> {
        match (v["AccessToken"].as_str(), v["User"]["Id"].as_str()) {
            (Some(token), Some(user_id)) => Ok(Auth {
                token: token.to_owned(),
                user_id: user_id.to_owned(),
                user_name: v["User"]["Name"].as_str().unwrap_or_default().to_owned(),
            }),
            _ => Err(Error::NotJellyfin),
        }
    }

    /// Quick Connect (`ACCT-10`): asks for a code, calls `on_code` with it, then polls
    /// every `interval` until the user approves it on another device. An expired code is
    /// replaced by a new one (`on_code` again). Drop or abort the future to stop.
    pub async fn quick_connect(
        &self,
        address: &str,
        interval: Duration,
        on_code: impl Fn(&str),
    ) -> Result<Auth, Error> {
        let mut code = self.initiate(address).await?;
        on_code(&code.code);
        loop {
            glib::timeout_future(interval).await;
            match self.authenticated(address, &code.secret).await {
                Ok(true) => {
                    let v = self
                        .request(
                            "POST",
                            address,
                            "/Users/AuthenticateWithQuickConnect",
                            None,
                            Some(json!({ "Secret": code.secret })),
                        )
                        .await?;
                    return Self::auth_result(&v);
                }
                Ok(false) => {}
                Err(Error::Unreachable | Error::Timeout | Error::Tls | Error::NoTls) => {}
                // The server no longer knows the secret: ask for a new code once.
                Err(_) => {
                    code = self.initiate(address).await?;
                    on_code(&code.code);
                }
            }
        }
    }

    /// `POST /Users/AuthenticateByName` (`ACCT-11`).
    pub async fn sign_in(&self, address: &str, user: &str, password: &str) -> Result<Auth, Error> {
        let v = self
            .request(
                "POST",
                address,
                "/Users/AuthenticateByName",
                None,
                Some(json!({ "Username": user, "Pw": password })),
            )
            .await?;
        Self::auth_result(&v)
    }

    /// `GET /UserViews` (`BRW-1`): the libraries.
    pub async fn views(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
    ) -> Result<Vec<Item>, Error> {
        let path = format!("/UserViews?userId={}", escape(user_id));
        let v = self
            .request("GET", address, &path, Some(token), None)
            .await?;
        Ok(parse_items(&v))
    }

    /// `GET /UserItems/Resume` (`BRW-1`): Continue Watching.
    pub async fn resume(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
    ) -> Result<Vec<Item>, Error> {
        let path = format!(
            "/UserItems/Resume?userId={}&limit=20&fields=Overview&mediaTypes=Video",
            escape(user_id)
        );
        let v = self
            .request("GET", address, &path, Some(token), None)
            .await?;
        Ok(parse_items(&v))
    }

    /// `GET /Shows/NextUp` (`PERF-10`): the next episode of each series being watched.
    pub async fn next_up(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
    ) -> Result<Vec<Item>, Error> {
        let path = format!(
            "/Shows/NextUp?userId={}&limit=20&fields=Overview",
            escape(user_id)
        );
        let v = self
            .request("GET", address, &path, Some(token), None)
            .await?;
        Ok(parse_items(&v))
    }

    /// `GET /Items/Latest` (`PERF-10`): what was added lately.
    pub async fn latest(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
    ) -> Result<Vec<Item>, Error> {
        let path = format!(
            "/Items/Latest?userId={}&limit=20&fields=Overview",
            escape(user_id)
        );
        let v = self
            .request("GET", address, &path, Some(token), None)
            .await?;
        Ok(parse_items(&v))
    }

    /// `GET /Items` (`BRW-2`, `PERF-5`): one page of a library, by name, and the number of
    /// items the library has.
    pub async fn library(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
        parent_id: &str,
        start: u64,
    ) -> Result<(Vec<Item>, u64), Error> {
        let path = format!(
            "/Items?userId={}&parentId={}&recursive=true&includeItemTypes=Movie,Series,BoxSet&sortBy=SortName&startIndex={start}&limit={LIBRARY_PAGE}&fields=Overview",
            escape(user_id),
            escape(parent_id)
        );
        let v = self
            .request("GET", address, &path, Some(token), None)
            .await?;
        let total = v["TotalRecordCount"].as_u64().unwrap_or(0);
        Ok((parse_items(&v), total))
    }

    /// `GET /Items/{id}/Images/Primary` (`BRW-3`, `PERF-2`).
    pub async fn poster(
        &self,
        address: &str,
        token: &str,
        id: &str,
        tag: &str,
    ) -> Result<glib::Bytes, Error> {
        let path = format!(
            "/Items/{}/Images/Primary?maxWidth={POSTER_WIDTH}&tag={}",
            escape(id),
            escape(tag)
        );
        self.send("GET", address, &path, Some(token), None).await
    }

    /// `GET /Users/Me` (`ACCT-12`).
    pub async fn check_session(&self, address: &str, token: &str) -> Result<(), Error> {
        self.request("GET", address, "/Users/Me", Some(token), None)
            .await
            .map(|_| ())
    }

    /// `POST /Sessions/Logout` (`ACCT-13`).
    pub async fn sign_out(&self, address: &str, token: &str) -> Result<(), Error> {
        self.request("POST", address, "/Sessions/Logout", Some(token), None)
            .await
            .map(|_| ())
    }
}

/// Items per library request (`PERF-5`).
pub const LIBRARY_PAGE: u64 = 100;

/// The width asked for when fetching a poster (`BRW-3`).
pub const POSTER_WIDTH: u32 = 400;

fn escape(s: &str) -> String {
    glib::Uri::escape_string(s, None, false).to_string()
}

/// What the browse screens need of a Jellyfin item (`BRW-3`, `BRW-4`).
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub year: Option<i64>,
    pub overview: String,
    pub minutes: Option<i64>,
    /// The image tag of the primary image, when the item has one (`PERF-2`).
    pub poster_tag: Option<String>,
    pub is_folder: bool,
}

impl Item {
    /// The item as the server writes it, for the home cache (`PERF-9`); `parse_items` reads
    /// it back.
    pub fn to_json(&self) -> Value {
        let mut v = json!({
            "Id": self.id,
            "Name": self.name,
            "Overview": self.overview,
            "IsFolder": self.is_folder,
        });
        if let Some(y) = self.year {
            v["ProductionYear"] = json!(y);
        }
        if let Some(m) = self.minutes {
            v["RunTimeTicks"] = json!(m * 600_000_000);
        }
        if let Some(t) = &self.poster_tag {
            v["ImageTags"] = json!({ "Primary": t });
        }
        v
    }
}

/// Items from `{"Items": [...]}`, or from a bare list as `GET /Items/Latest` sends.
pub fn parse_items(v: &Value) -> Vec<Item> {
    v["Items"]
        .as_array()
        .or(v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|i| {
                    Some(Item {
                        id: i["Id"].as_str()?.to_owned(),
                        name: i["Name"].as_str()?.to_owned(),
                        year: i["ProductionYear"].as_i64(),
                        overview: i["Overview"].as_str().unwrap_or_default().to_owned(),
                        minutes: i["RunTimeTicks"].as_i64().map(|t| t / 600_000_000),
                        poster_tag: i["ImageTags"]["Primary"].as_str().map(str::to_owned),
                        is_folder: i["IsFolder"].as_bool().unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn classify(e: &glib::Error) -> Error {
    if e.matches(gio::TlsError::Unavailable) {
        Error::NoTls
    } else if e.matches(gio::TlsError::BadCertificate)
        || e.matches(gio::TlsError::CertificateRequired)
        || e.matches(gio::TlsError::NotTls)
        || e.matches(gio::TlsError::Handshake)
        || e.matches(gio::TlsError::Misc)
        || e.domain() == gio::TlsError::domain()
    {
        Error::Tls
    } else if e.matches(gio::IOErrorEnum::TimedOut) {
        Error::Timeout
    } else {
        Error::Unreachable
    }
}

#[cfg(test)]
mod tests;
