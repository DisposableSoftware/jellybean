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
        let session = soup::Session::new();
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
            200..=299 => Ok(serde_json::from_slice(&bytes).unwrap_or(Value::Null)),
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
