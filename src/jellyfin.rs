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
    NotPlayable,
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
            Error::NotPlayable => "The server can't play this file".into(),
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
        query: &LibraryQuery,
    ) -> Result<(Vec<Item>, u64), Error> {
        let path = library_path(user_id, parent_id, start, query);
        let v = self
            .request("GET", address, &path, Some(token), None)
            .await?;
        let total = v["TotalRecordCount"].as_u64().unwrap_or(0);
        Ok((parse_items(&v), total))
    }

    /// `POST /UserItems/{id}/UserData` with a saved position of 0 (`BRW-14`): the title
    /// leaves Continue Watching.
    pub async fn reset_position(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
        id: &str,
    ) -> Result<(), Error> {
        let path = format!(
            "/UserItems/{}/UserData?userId={}",
            escape(id),
            escape(user_id)
        );
        self.request(
            "POST",
            address,
            &path,
            Some(token),
            Some(json!({ "PlaybackPositionTicks": 0 })),
        )
        .await
        .map(|_| ())
    }

    /// `GET /Items?searchTerm=` (`BRW-10`): titles, series and episodes that match.
    pub async fn search(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
        term: &str,
    ) -> Result<Vec<Item>, Error> {
        let path = format!(
            "/Items?userId={}&searchTerm={}&recursive=true&includeItemTypes=Movie,Series,Episode&limit={SEARCH_LIMIT}&fields=Overview",
            escape(user_id),
            escape(term)
        );
        let v = self
            .request("GET", address, &path, Some(token), None)
            .await?;
        Ok(parse_items(&v))
    }

    /// `GET /Shows/{id}/Seasons` (`BRW-8`).
    pub async fn seasons(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
        series_id: &str,
    ) -> Result<Vec<Item>, Error> {
        let path = format!(
            "/Shows/{}/Seasons?userId={}",
            escape(series_id),
            escape(user_id)
        );
        let v = self
            .request("GET", address, &path, Some(token), None)
            .await?;
        Ok(parse_items(&v))
    }

    /// `GET /Shows/{id}/Episodes` (`BRW-8`, `PLAY-8`): one season's, or with no season all of
    /// the series', in order across seasons.
    pub async fn episodes(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
        series_id: &str,
        season_id: Option<&str>,
    ) -> Result<Vec<Item>, Error> {
        let mut path = format!(
            "/Shows/{}/Episodes?userId={}&fields=Overview",
            escape(series_id),
            escape(user_id)
        );
        if let Some(season) = season_id {
            path.push_str(&format!("&seasonId={}", escape(season)));
        }
        let v = self
            .request("GET", address, &path, Some(token), None)
            .await?;
        Ok(parse_items(&v))
    }

    /// `POST` or `DELETE /UserPlayedItems/{id}` (`BRW-9`).
    pub async fn set_played(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
        id: &str,
        played: bool,
    ) -> Result<(), Error> {
        let path = format!("/UserPlayedItems/{}?userId={}", escape(id), escape(user_id));
        let method = if played { "POST" } else { "DELETE" };
        self.request(method, address, &path, Some(token), None)
            .await
            .map(|_| ())
    }

    /// `GET /Items?ids=` (`BRW-7`): one item as it is now, with its user data.
    pub async fn item(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
        id: &str,
    ) -> Result<Item, Error> {
        let path = format!(
            "/Items?userId={}&ids={}&fields=Overview",
            escape(user_id),
            escape(id)
        );
        let v = self
            .request("GET", address, &path, Some(token), None)
            .await?;
        parse_items(&v).into_iter().next().ok_or(Error::Status(404))
    }

    /// `GET /Items/{id}?userId=` (`GL-100`, `GL-102`): one item with its `People`, or a person.
    pub async fn item_detail(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
        id: &str,
    ) -> Result<(Item, Vec<Person>), Error> {
        let path = format!("/Items/{}?userId={}", escape(id), escape(user_id));
        let v = self
            .request("GET", address, &path, Some(token), None)
            .await?;
        let item = parse_items(&json!([v]))
            .into_iter()
            .next()
            .ok_or(Error::Status(404))?;
        Ok((item, parse_people(&v)))
    }

    /// `GET /Items/{id}/Similar` (`GL-106`): the titles the server finds like `id`, cleaned up.
    pub async fn similar(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
        id: &str,
    ) -> Result<Vec<Item>, Error> {
        let path = similar_path(user_id, id);
        let v = self
            .request("GET", address, &path, Some(token), None)
            .await?;
        Ok(clean_similar(parse_items(&v), id))
    }

    /// `GET /Items/{personId}?userId=` (`GL-102`): a person's page.
    pub async fn person(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
        id: &str,
    ) -> Result<PersonInfo, Error> {
        let path = format!("/Items/{}?userId={}", escape(id), escape(user_id));
        let v = self
            .request("GET", address, &path, Some(token), None)
            .await?;
        parse_person(&v).ok_or(Error::Status(404))
    }

    /// `GET /Items?personIds=` (`GL-102`): one page of the titles a person is in, newest
    /// first, and how many there are.
    pub async fn person_titles(
        &self,
        address: &str,
        token: &str,
        user_id: &str,
        person_id: &str,
        start: u64,
    ) -> Result<(Vec<Item>, u64), Error> {
        let path = person_titles_path(user_id, person_id, start);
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
        width: u32,
    ) -> Result<glib::Bytes, Error> {
        let path = format!(
            "/Items/{}/Images/Primary?maxWidth={width}&tag={}",
            escape(id),
            escape(tag)
        );
        self.send("GET", address, &path, Some(token), None).await
    }

    /// `GET /Items/{id}/Images/Backdrop` (`LOOK-13`): wide art, at most `max_width` px across.
    pub async fn backdrop(
        &self,
        address: &str,
        token: &str,
        id: &str,
        tag: &str,
        max_width: u32,
    ) -> Result<glib::Bytes, Error> {
        let path = format!(
            "/Items/{}/Images/Backdrop?maxWidth={max_width}&tag={}",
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

/// The most results a search shows (`BRW-10`).
pub const SEARCH_LIMIT: u64 = 60;

/// What a library is sorted by (`BRW-11`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Sort {
    #[default]
    Name,
    Added,
    Year,
    Rating,
}

impl Sort {
    pub const ALL: [Sort; 4] = [Sort::Name, Sort::Added, Sort::Year, Sort::Rating];

    pub fn label(self) -> &'static str {
        match self {
            Sort::Name => "Name",
            Sort::Added => "Date added",
            Sort::Year => "Release year",
            Sort::Rating => "Rating",
        }
    }

    fn api(self) -> &'static str {
        match self {
            Sort::Name => "SortName",
            Sort::Added => "DateCreated,SortName",
            Sort::Year => "ProductionYear,SortName",
            Sort::Rating => "CommunityRating,SortName",
        }
    }
}

/// Which items a library shows (`BRW-11`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Filter {
    #[default]
    All,
    Unwatched,
    Favorites,
}

impl Filter {
    pub const ALL: [Filter; 3] = [Filter::All, Filter::Unwatched, Filter::Favorites];

    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Unwatched => "Unwatched",
            Filter::Favorites => "Favorites",
        }
    }
}

/// How a library is read: sort, order, filter, and the letter it starts at (`BRW-11`, `BRW-12`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LibraryQuery {
    pub sort: Sort,
    pub descending: bool,
    pub filter: Filter,
    /// Start at the first name of this letter, `#` for digits and symbols.
    pub from_letter: Option<char>,
}

/// The request for one page of a library (`BRW-2`, `BRW-11`, `BRW-12`).
pub fn library_path(user_id: &str, parent_id: &str, start: u64, q: &LibraryQuery) -> String {
    let mut path = format!(
        "/Items?userId={}&parentId={}&recursive=true&includeItemTypes=Movie,Series,BoxSet&sortBy={}&sortOrder={}&startIndex={start}&limit={LIBRARY_PAGE}&fields=Overview",
        escape(user_id),
        escape(parent_id),
        q.sort.api(),
        if q.descending {
            "Descending"
        } else {
            "Ascending"
        },
    );
    match q.filter {
        Filter::All => {}
        Filter::Unwatched => path.push_str("&filters=IsUnplayed"),
        Filter::Favorites => path.push_str("&filters=IsFavorite"),
    }
    if let Some(l) = q.from_letter {
        match (q.descending, l) {
            (false, '#') => {}
            (false, l) => path.push_str(&format!("&nameStartsWithOrGreater={l}")),
            (true, '#') => path.push_str("&nameLessThan=A"),
            (true, l) => path.push_str(&format!(
                "&nameLessThan={}",
                escape(&char::from_u32(u32::from(l) + 1).unwrap_or('~').to_string())
            )),
        }
    }
    path
}

/// Items per library request (`PERF-5`).
pub const LIBRARY_PAGE: u64 = 100;

fn escape(s: &str) -> String {
    glib::Uri::escape_string(s, None, false).to_string()
}

/// What the browse screens need of a Jellyfin item (`BRW-3`, `BRW-4`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub year: Option<i64>,
    pub overview: String,
    pub minutes: Option<i64>,
    /// The image tag of the primary image, when the item has one (`PERF-2`).
    pub poster_tag: Option<String>,
    pub is_folder: bool,
    /// Jellyfin's `Type`: `Movie`, `Series`, `Season`, `Episode` and so on.
    pub kind: String,
    pub series_id: Option<String>,
    pub series_name: String,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    /// `UserData`: where the user stopped, in ticks, and whether it counts as watched.
    pub position_ticks: i64,
    pub played: bool,
    /// The item whose backdrop to show: its own, else its series' or parent's (`LOOK-13`).
    pub backdrop_id: Option<String>,
    /// The image tag of that backdrop (`PERF-2`).
    pub backdrop_tag: Option<String>,
    /// `OfficialRating`, such as `PG-13` (`LOOK-15`).
    pub rating: String,
    /// `PremiereDate` as `YYYY-MM-DD`: the air date of an episode (`GL-48`).
    pub premiere: Option<String>,
}

/// Which item has the art to show behind this one, and its image tag (`LOOK-13`).
fn backdrop(i: &Value) -> (Option<String>, Option<String>) {
    let first = |k: &str| {
        i[k].as_array()
            .and_then(|a| a.first())
            .and_then(Value::as_str)
    };
    if let Some(tag) = first("BackdropImageTags") {
        (i["Id"].as_str().map(str::to_owned), Some(tag.to_owned()))
    } else if let Some(tag) = first("ParentBackdropImageTags") {
        (
            i["ParentBackdropItemId"].as_str().map(str::to_owned),
            Some(tag.to_owned()),
        )
    } else {
        (None, None)
    }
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
        v["Type"] = json!(self.kind);
        v["SeriesName"] = json!(self.series_name);
        v["OfficialRating"] = json!(self.rating);
        if let Some(d) = &self.premiere {
            v["PremiereDate"] = json!(d);
        }
        v["UserData"] =
            json!({ "PlaybackPositionTicks": self.position_ticks, "Played": self.played });
        if let Some(s) = &self.series_id {
            v["SeriesId"] = json!(s);
        }
        if let Some(n) = self.season {
            v["ParentIndexNumber"] = json!(n);
        }
        if let Some(n) = self.episode {
            v["IndexNumber"] = json!(n);
        }
        if let (Some(id), Some(tag)) = (&self.backdrop_id, &self.backdrop_tag) {
            if *id == self.id {
                v["BackdropImageTags"] = json!([tag]);
            } else {
                v["ParentBackdropImageTags"] = json!([tag]);
                v["ParentBackdropItemId"] = json!(id);
            }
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
                    let (backdrop_id, backdrop_tag) = backdrop(i);
                    Some(Item {
                        id: i["Id"].as_str()?.to_owned(),
                        name: i["Name"].as_str()?.to_owned(),
                        year: i["ProductionYear"].as_i64(),
                        overview: i["Overview"].as_str().unwrap_or_default().to_owned(),
                        minutes: i["RunTimeTicks"].as_i64().map(|t| t / 600_000_000),
                        poster_tag: i["ImageTags"]["Primary"].as_str().map(str::to_owned),
                        is_folder: i["IsFolder"].as_bool().unwrap_or(false),
                        kind: i["Type"].as_str().unwrap_or_default().to_owned(),
                        series_id: i["SeriesId"].as_str().map(str::to_owned),
                        series_name: i["SeriesName"].as_str().unwrap_or_default().to_owned(),
                        season: i["ParentIndexNumber"].as_i64(),
                        episode: i["IndexNumber"].as_i64(),
                        position_ticks: i["UserData"]["PlaybackPositionTicks"]
                            .as_i64()
                            .unwrap_or(0),
                        played: i["UserData"]["Played"].as_bool().unwrap_or(false),
                        backdrop_id,
                        backdrop_tag,
                        rating: i["OfficialRating"].as_str().unwrap_or_default().to_owned(),
                        premiere: i["PremiereDate"]
                            .as_str()
                            .and_then(|d| d.get(..10))
                            .map(str::to_owned),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// One entry of an item's `People` (`GL-100`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    pub id: String,
    pub name: String,
    /// The character an actor plays, empty otherwise.
    pub role: String,
    /// Jellyfin's `PersonKind`: `Actor`, `Director`, `Writer`, `GuestStar`, `Producer` and so on.
    pub kind: String,
    pub image_tag: Option<String>,
}

impl Person {
    /// The line under the name: the character, else the kind (`GL-100`).
    pub fn caption(&self) -> String {
        if !self.role.trim().is_empty() {
            self.role.trim().to_owned()
        } else {
            self.kind.clone()
        }
    }
}

/// The most people the cast row shows (`GL-100`).
pub const CAST_LIMIT: usize = 100;

/// `People` of an item as the server writes it, in the server's order.
pub fn parse_people(v: &Value) -> Vec<Person> {
    v["People"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    Some(Person {
                        id: p["Id"].as_str()?.to_owned(),
                        name: p["Name"].as_str()?.to_owned(),
                        role: p["Role"].as_str().unwrap_or_default().to_owned(),
                        kind: p["Type"].as_str().unwrap_or_default().to_owned(),
                        image_tag: p["PrimaryImageTag"]
                            .as_str()
                            .filter(|t| !t.is_empty())
                            .map(str::to_owned),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The cast row's order (`GL-100`): directors, writers, actors and guest stars in the
/// server's order, then the rest; a person once; at most `CAST_LIMIT`.
pub fn order_cast(people: Vec<Person>) -> Vec<Person> {
    let group = |p: &Person| match p.kind.as_str() {
        "Director" => 0,
        "Writer" => 1,
        "Actor" | "GuestStar" => 2,
        _ => 3,
    };
    let mut idx: Vec<usize> = (0..people.len()).collect();
    idx.sort_by_key(|&i| group(&people[i]));
    let mut seen = std::collections::HashSet::new();
    idx.into_iter()
        .filter(|&i| seen.insert(people[i].id.clone()))
        .take(CAST_LIMIT)
        .map(|i| people[i].clone())
        .collect()
}

/// A person's own item (`GL-102`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PersonInfo {
    pub id: String,
    pub name: String,
    pub overview: String,
    pub born: Option<i64>,
    pub died: Option<i64>,
    pub place: String,
    pub image_tag: Option<String>,
}

impl PersonInfo {
    /// `Born 1937 in Tyne and Wear, England`, `Born 1937 · Died 2016`; empty with no dates.
    pub fn life_line(&self) -> String {
        let mut parts = Vec::new();
        match (self.born, self.place.is_empty()) {
            (Some(y), false) => parts.push(format!("Born {y} in {}", self.place)),
            (Some(y), true) => parts.push(format!("Born {y}")),
            (None, false) => parts.push(format!("Born in {}", self.place)),
            (None, true) => {}
        }
        if let Some(y) = self.died {
            parts.push(format!("Died {y}"));
        }
        parts.join("  ·  ")
    }
}

fn year_of(v: &Value) -> Option<i64> {
    v.as_str()?.get(..4)?.parse().ok().filter(|y| *y > 0)
}

pub fn parse_person(v: &Value) -> Option<PersonInfo> {
    Some(PersonInfo {
        id: v["Id"].as_str()?.to_owned(),
        name: v["Name"].as_str()?.to_owned(),
        overview: v["Overview"].as_str().unwrap_or_default().to_owned(),
        born: year_of(&v["PremiereDate"]),
        died: year_of(&v["EndDate"]),
        place: v["ProductionLocations"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        image_tag: v["ImageTags"]["Primary"].as_str().map(str::to_owned),
    })
}

/// The most titles the `More Like This` row asks for and shows (`GL-106`).
pub const SIMILAR_LIMIT: usize = 20;

/// The request for the titles like `id` (`GL-106`).
pub fn similar_path(user_id: &str, id: &str) -> String {
    format!(
        "/Items/{}/Similar?userId={}&limit={SIMILAR_LIMIT}&fields=Overview",
        escape(id),
        escape(user_id),
    )
}

/// What the row keeps of the server's answer: movies and series, not the page's own item or an
/// episode of it, each once, in the server's order, at most `SIMILAR_LIMIT` (`GL-106`).
pub fn clean_similar(items: Vec<Item>, own: &str) -> Vec<Item> {
    let mut seen = std::collections::HashSet::new();
    items
        .into_iter()
        .filter(|i| matches!(i.kind.as_str(), "Movie" | "Series"))
        .filter(|i| i.id != own && i.series_id.as_deref() != Some(own))
        .filter(|i| seen.insert(i.id.clone()))
        .take(SIMILAR_LIMIT)
        .collect()
}

/// The request for one page of a person's titles (`GL-102`).
pub fn person_titles_path(user_id: &str, person_id: &str, start: u64) -> String {
    format!(
        "/Items?userId={}&personIds={}&recursive=true&includeItemTypes=Movie,Series&sortBy=PremiereDate,SortName&sortOrder=Descending&startIndex={start}&limit={LIBRARY_PAGE}&fields=Overview",
        escape(user_id),
        escape(person_id),
    )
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

pub mod playback;
pub use playback::*;
pub mod subtitles;
pub use subtitles::*;

#[cfg(test)]
mod tests;
