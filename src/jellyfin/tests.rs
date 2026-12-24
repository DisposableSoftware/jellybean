use super::*;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

type Answers = (Vec<(u16, String)>, usize);

#[derive(Clone, Debug)]
pub struct Req {
    pub line: String,
    pub auth: String,
    pub body: String,
}

pub struct Fake {
    pub address: String,
    pub reqs: Arc<Mutex<Vec<Req>>>,
}

impl Fake {
    pub fn count(&self, prefix: &str) -> usize {
        self.reqs
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.line.starts_with(prefix))
            .count()
    }
}

/// A Jellyfin stand-in on 127.0.0.1 (libsoup 3 has no server of its own). Each route is
/// `"METHOD /path"` with answers used in order, the last one repeating. Status 0 never
/// answers.
pub fn fake(routes: &[(&str, &[(u16, &str)])]) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let reqs = Arc::new(Mutex::new(Vec::new()));
    let table: Arc<Mutex<HashMap<String, Answers>>> = Arc::new(Mutex::new(
        routes
            .iter()
            .map(|(k, v)| {
                (
                    (*k).to_owned(),
                    (v.iter().map(|(s, b)| (*s, (*b).to_owned())).collect(), 0),
                )
            })
            .collect(),
    ));
    let log = reqs.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let (table, log) = (table.clone(), log.clone());
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let (mut auth, mut len) = (String::new(), 0usize);
                loop {
                    let mut h = String::new();
                    reader.read_line(&mut h).unwrap();
                    let h = h.trim_end().to_owned();
                    if h.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = h.split_once(':') {
                        match k.to_ascii_lowercase().as_str() {
                            "authorization" => auth = v.trim().to_owned(),
                            "content-length" => len = v.trim().parse().unwrap_or(0),
                            _ => {}
                        }
                    }
                }
                let mut body = vec![0; len];
                reader.read_exact(&mut body).unwrap();
                let mut parts = line.split_whitespace();
                let key = format!(
                    "{} {}",
                    parts.next().unwrap_or(""),
                    parts.next().unwrap_or("")
                );
                log.lock().unwrap().push(Req {
                    line: key.clone(),
                    auth,
                    body: String::from_utf8_lossy(&body).into_owned(),
                });
                let answer = {
                    let mut table = table.lock().unwrap();
                    let found = table
                        .iter_mut()
                        .filter(|(route, _)| key.starts_with(route.as_str()))
                        .max_by_key(|(route, _)| route.len());
                    found.map(|(_, (answers, next))| {
                        let a = answers[(*next).min(answers.len() - 1)].clone();
                        *next += 1;
                        a
                    })
                };
                let (status, body) = answer.unwrap_or((404, String::new()));
                if status == 0 {
                    std::thread::sleep(Duration::from_secs(5));
                    return;
                }
                let mut out = stream;
                let _ = write!(
                    out,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    Fake { address, reqs }
}

pub fn run<T>(f: impl std::future::Future<Output = T>) -> T {
    let ctx = glib::MainContext::new();
    ctx.with_thread_default(|| ctx.block_on(f)).unwrap()
}

fn closed_port() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    format!("http://{}", l.local_addr().unwrap())
}

const AUTH: &str = r#"{"AccessToken":"TOK","User":{"Id":"U1","Name":"jellyfan"}}"#;
const MS: Duration = Duration::from_millis(20);

#[test]
fn every_request_carries_the_device_header() {
    crate::test_support::warm_up();
    let c = Client::new("dev-1");
    let h = c.auth_header(None);
    assert!(
        h.starts_with("MediaBrowser Client=\"Jellybean\", Device=\""),
        "{h}"
    );
    assert!(h.contains(", DeviceId=\"dev-1\", Version=\""), "{h}");
    assert!(!h.contains("Token"));
    assert!(c.auth_header(Some("abc")).ends_with(", Token=\"abc\""));
    let s = fake(&[(
        "GET /System/Info/Public",
        &[(200, r#"{"Id":"i","ServerName":"S"}"#)],
    )]);
    run(async { Client::new("dev-1").public_info(&s.address).await.unwrap() });
    assert!(
        s.reqs.lock().unwrap()[0]
            .auth
            .starts_with("MediaBrowser Client=\"Jellybean\"")
    );
}

#[test]
fn public_info() {
    crate::test_support::warm_up();
    let ok = fake(&[(
        "GET /System/Info/Public",
        &[(200, r#"{"Id":"abc","ServerName":"Home"}"#)],
    )]);
    let c = Client::new("d");
    let info = run(c.public_info(&ok.address)).unwrap();
    assert_eq!((info.id.as_str(), info.name.as_str()), ("abc", "Home"));
    let html = fake(&[("GET /System/Info/Public", &[(200, "<html></html>")])]);
    assert_eq!(run(c.public_info(&html.address)), Err(Error::NotJellyfin));
    let empty = fake(&[("GET /System/Info/Public", &[(200, "{}")])]);
    assert_eq!(run(c.public_info(&empty.address)), Err(Error::NotJellyfin));
    assert_eq!(run(c.public_info(&closed_port())), Err(Error::Unreachable));
}

#[test]
fn quick_connect_enabled_or_not() {
    crate::test_support::warm_up();
    let c = Client::new("d");
    for (status, body, want) in [(200, "true", true), (200, "false", false), (500, "", false)] {
        let s = fake(&[("GET /QuickConnect/Enabled", &[(status, body)])]);
        assert_eq!(
            run(c.quick_connect_enabled(&s.address)),
            want,
            "{status} {body}"
        );
    }
    assert!(!run(c.quick_connect_enabled(&closed_port())));
}

#[test]
fn quick_connect_waits_for_approval_then_signs_in() {
    crate::test_support::warm_up();
    let s = fake(&[
        (
            "POST /QuickConnect/Initiate",
            &[(200, r#"{"Code":"123456","Secret":"sec ret"}"#)],
        ),
        (
            "GET /QuickConnect/Connect",
            &[
                (200, r#"{"Authenticated":false}"#),
                (200, r#"{"Authenticated":true}"#),
            ],
        ),
        ("POST /Users/AuthenticateWithQuickConnect", &[(200, AUTH)]),
    ]);
    let codes = std::cell::RefCell::new(Vec::new());
    let c = Client::new("d");
    let auth = run(c.quick_connect(&s.address, MS, |code| {
        codes.borrow_mut().push(code.to_owned())
    }))
    .unwrap();
    assert_eq!(codes.into_inner(), ["123456"]);
    assert_eq!(
        auth,
        Auth {
            token: "TOK".into(),
            user_id: "U1".into(),
            user_name: "jellyfan".into()
        }
    );
    assert_eq!(
        s.count("GET /QuickConnect/Connect?secret=sec%20ret"),
        2,
        "polled until approved"
    );
    let reqs = s.reqs.lock().unwrap();
    assert!(reqs.last().unwrap().body.contains(r#""Secret":"sec ret""#));
    assert!(reqs.iter().all(|r| r.auth.starts_with("MediaBrowser")));
}

#[test]
fn an_expired_code_is_replaced() {
    crate::test_support::warm_up();
    let s = fake(&[
        (
            "POST /QuickConnect/Initiate",
            &[
                (200, r#"{"Code":"111111","Secret":"a"}"#),
                (200, r#"{"Code":"222222","Secret":"b"}"#),
            ],
        ),
        (
            "GET /QuickConnect/Connect",
            &[(404, ""), (200, r#"{"Authenticated":true}"#)],
        ),
        ("POST /Users/AuthenticateWithQuickConnect", &[(200, AUTH)]),
    ]);
    let codes = std::cell::RefCell::new(Vec::new());
    let c = Client::new("d");
    run(c.quick_connect(&s.address, MS, |code| {
        codes.borrow_mut().push(code.to_owned())
    }))
    .unwrap();
    assert_eq!(codes.into_inner(), ["111111", "222222"]);
    assert!(
        s.reqs
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .body
            .contains(r#""Secret":"b""#)
    );
}

#[test]
fn leaving_the_screen_stops_polling() {
    crate::test_support::warm_up();
    let s = fake(&[
        (
            "POST /QuickConnect/Initiate",
            &[(200, r#"{"Code":"123456","Secret":"s"}"#)],
        ),
        (
            "GET /QuickConnect/Connect",
            &[(200, r#"{"Authenticated":false}"#)],
        ),
    ]);
    let ctx = glib::MainContext::new();
    ctx.with_thread_default(|| {
        let address = s.address.clone();
        let handle = ctx.spawn_local(async move {
            let _ = Client::new("d").quick_connect(&address, MS, |_| {}).await;
        });
        let until = std::time::Instant::now() + Duration::from_millis(300);
        while std::time::Instant::now() < until {
            ctx.iteration(false);
        }
        handle.abort();
        let seen = s.count("GET /QuickConnect/Connect");
        assert!(seen > 0, "it polled");
        let until = std::time::Instant::now() + Duration::from_millis(300);
        while std::time::Instant::now() < until {
            ctx.iteration(false);
        }
        assert_eq!(
            s.count("GET /QuickConnect/Connect"),
            seen,
            "no polling after abort"
        );
    })
    .unwrap();
}

#[test]
fn password_sign_in() {
    crate::test_support::warm_up();
    let s = fake(&[("POST /Users/AuthenticateByName", &[(200, AUTH)])]);
    let c = Client::new("d");
    let auth = run(c.sign_in(&s.address, "jellyfan", "")).unwrap();
    assert_eq!(auth.token, "TOK");
    let body = s.reqs.lock().unwrap()[0].body.clone();
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({"Username": "jellyfan", "Pw": ""}),
        "an empty password is sent"
    );
    let bad = fake(&[("POST /Users/AuthenticateByName", &[(401, "")])]);
    assert_eq!(
        run(c.sign_in(&bad.address, "w", "x")),
        Err(Error::Unauthorized)
    );
}

#[test]
fn session_check_and_sign_out() {
    crate::test_support::warm_up();
    let c = Client::new("d");
    let ok = fake(&[
        ("GET /Users/Me", &[(200, "{}")]),
        ("POST /Sessions/Logout", &[(204, "")]),
    ]);
    assert_eq!(run(c.check_session(&ok.address, "TOK")), Ok(()));
    assert_eq!(run(c.sign_out(&ok.address, "TOK")), Ok(()));
    assert!(
        ok.reqs
            .lock()
            .unwrap()
            .iter()
            .all(|r| r.auth.ends_with(", Token=\"TOK\""))
    );
    let gone = fake(&[("GET /Users/Me", &[(401, "")])]);
    assert_eq!(
        run(c.check_session(&gone.address, "TOK")),
        Err(Error::Unauthorized)
    );
    assert_eq!(
        run(c.check_session(&closed_port(), "TOK")),
        Err(Error::Unreachable)
    );
}

#[test]
fn a_silent_server_times_out() {
    crate::test_support::warm_up();
    let s = fake(&[("GET /System/Info/Public", &[(0, "")])]);
    let c = Client::with_timeout("d", 1);
    let started = std::time::Instant::now();
    assert_eq!(run(c.public_info(&s.address)), Err(Error::Timeout));
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[test]
fn errors_read_well() {
    crate::test_support::warm_up();
    assert_eq!(Error::Unreachable.describe("Home"), "Can't reach Home");
    assert_eq!(
        Error::NotJellyfin.describe("x"),
        "That isn't a Jellyfin server"
    );
    assert_eq!(
        Error::Tls.describe("Home"),
        "Can't verify Home's certificate"
    );
    let e = glib::Error::new(gio::TlsError::BadCertificate, "bad");
    assert_eq!(classify(&e), Error::Tls);
    let none = glib::Error::new(gio::TlsError::Unavailable, "no backend");
    assert_eq!(classify(&none), Error::NoTls);
    assert_eq!(
        classify(&glib::Error::new(gio::IOErrorEnum::TimedOut, "t")),
        Error::Timeout
    );
}

/// `BRW-11`, `BRW-12`: the sort, order, filter and letter in the request.
#[test]
fn a_library_request_carries_sort_filter_and_letter() {
    let q = |sort, descending, filter, from_letter| {
        library_path(
            "u",
            "p",
            0,
            &LibraryQuery {
                sort,
                descending,
                filter,
                from_letter,
            },
        )
    };
    let p = q(Sort::Year, true, Filter::Unwatched, None);
    assert!(
        p.contains("sortBy=ProductionYear,SortName&sortOrder=Descending"),
        "{p}"
    );
    assert!(p.contains("&filters=IsUnplayed"), "{p}");
    let p = q(Sort::Added, false, Filter::Favorites, None);
    assert!(
        p.contains("sortBy=DateCreated,SortName&sortOrder=Ascending"),
        "{p}"
    );
    assert!(p.contains("&filters=IsFavorite"), "{p}");
    assert!(q(Sort::Rating, false, Filter::All, None).contains("sortBy=CommunityRating,SortName"));
    assert!(!q(Sort::Name, false, Filter::All, None).contains("filters="));
    assert!(q(Sort::Name, false, Filter::All, Some('D')).contains("&nameStartsWithOrGreater=D"));
    assert!(!q(Sort::Name, false, Filter::All, Some('#')).contains("name"));
    assert!(q(Sort::Name, true, Filter::All, Some('D')).contains("&nameLessThan=E"));
    assert!(q(Sort::Name, true, Filter::All, Some('#')).contains("&nameLessThan=A"));
}

/// `BRW-14`: a saved position of 0 is posted.
#[test]
fn a_position_is_reset_with_a_post() {
    let s = fake(&[("POST /UserItems/a1/UserData?userId=u", &[(200, "{}")])]);
    run(Client::new("d").reset_position(&s.address, "TOK", "u", "a1")).unwrap();
    let reqs = s.reqs.lock().unwrap();
    assert!(
        reqs[0].body.contains("\"PlaybackPositionTicks\":0"),
        "{:?}",
        reqs[0].body
    );
}

const ITEMS: &str = r#"{"Items":[
  {"Id":"a1","Name":"Alien","ProductionYear":1979,"Overview":"In space.","RunTimeTicks":71400000000,"ImageTags":{"Primary":"t1"},"IsFolder":false},
  {"Id":"b2","Name":"Blank","IsFolder":true},
  {"Name":"No id"}],"TotalRecordCount":250}"#;

#[test]
fn browsing_reads_libraries_continue_watching_and_a_library() {
    let s = fake(&[
        ("GET /UserViews?userId=u%201", &[(200, ITEMS)]),
        ("GET /UserItems/Resume?userId=u%201", &[(200, ITEMS)]),
        ("GET /Items?userId=u%201&parentId=p1", &[(200, ITEMS)]),
    ]);
    let c = Client::new("d");
    let views = run(c.views(&s.address, "TOK", "u 1")).unwrap();
    assert_eq!(views.len(), 2, "an item without an id is skipped");
    assert_eq!(
        views[0],
        Item {
            id: "a1".into(),
            name: "Alien".into(),
            year: Some(1979),
            overview: "In space.".into(),
            minutes: Some(119),
            poster_tag: Some("t1".into()),
            is_folder: false,
            ..Default::default()
        }
    );
    assert!(views[1].poster_tag.is_none() && views[1].is_folder && views[1].year.is_none());
    assert_eq!(run(c.resume(&s.address, "TOK", "u 1")).unwrap().len(), 2);
    let (items, total) = run(c.library(
        &s.address,
        "TOK",
        "u 1",
        "p1",
        100,
        &LibraryQuery::default(),
    ))
    .unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(total, 250, "250 in the library, 2 loaded");
    let reqs = s.reqs.lock().unwrap();
    assert!(
        reqs.iter().all(|r| r.auth.ends_with(", Token=\"TOK\"")),
        "the token is sent"
    );
    let lib = reqs
        .iter()
        .find(|r| r.line.contains("parentId=p1"))
        .unwrap();
    for part in [
        "recursive=true",
        "includeItemTypes=Movie,Series,BoxSet",
        "sortBy=SortName&sortOrder=Ascending",
        "startIndex=100&limit=100",
    ] {
        assert!(lib.line.contains(part), "{part}: {}", lib.line);
    }
}

#[test]
fn a_poster_is_the_raw_bytes_and_failures_are_told_apart() {
    let s = fake(&[(
        "GET /Items/a1/Images/Primary?maxWidth=400",
        &[(200, "PNGBYTES")],
    )]);
    let c = Client::new("d");
    assert_eq!(
        &run(c.poster(&s.address, "TOK", "a1", "t1", 400)).unwrap()[..],
        b"PNGBYTES"
    );
    let gone = fake(&[("GET /UserViews", &[(401, "")])]);
    assert_eq!(
        run(c.views(&gone.address, "TOK", "u")),
        Err(Error::Unauthorized)
    );
    assert_eq!(
        run(c.poster(&closed_port(), "TOK", "a1", "t1", 400)),
        Err(Error::Unreachable)
    );
    assert_eq!(
        run(c.resume(&closed_port(), "TOK", "u")),
        Err(Error::Unreachable)
    );
}

/// `LOOK-13`, `LOOK-15`: a backdrop is a request for wide art; an item names the item whose
/// art to show, and its rating.
#[test]
fn a_backdrop_is_wide_art_and_an_item_names_whose_to_show() {
    let s = fake(&[(
        "GET /Items/a1/Images/Backdrop?maxWidth=1280",
        &[(200, "JPEG")],
    )]);
    let c = Client::new("d");
    assert_eq!(
        &run(c.backdrop(&s.address, "TOK", "a1", "bt", 1280)).unwrap()[..],
        b"JPEG"
    );
    let v: Value = serde_json::from_str(
        r#"{"Items":[
 {"Id":"m","Name":"Own","BackdropImageTags":["x"],"OfficialRating":"PG-13"},
 {"Id":"e","Name":"Episode","BackdropImageTags":[],"ParentBackdropImageTags":["y"],"ParentBackdropItemId":"series"},
 {"Id":"n","Name":"None","BackdropImageTags":[]}]}"#,
    )
    .unwrap();
    let items = parse_items(&v);
    assert_eq!(items[0].backdrop_id.as_deref(), Some("m"));
    assert_eq!(items[0].rating, "PG-13");
    assert_eq!(items[1].backdrop_id.as_deref(), Some("series"));
    assert_eq!(items[2].backdrop_id, None);
}

const DIRECT: &str = r#"{"PlaySessionId":"ps1","MediaSources":[{"Id":"ms1","SupportsDirectPlay":true,"SupportsDirectStream":true,"DefaultAudioStreamIndex":1,"DefaultSubtitleStreamIndex":-1,"MediaStreams":[
 {"Index":0,"Type":"Video","Codec":"h264"},
 {"Index":1,"Type":"Audio","Language":"eng","Codec":"ac3","Channels":6,"IsDefault":true},
 {"Index":2,"Type":"Subtitle","Language":"eng","Codec":"subrip","IsExternal":true,"DeliveryUrl":"/Videos/it1/ms1/Subtitles/2/0/Stream.srt"}]}]}"#;
const TRANSCODE: &str = r#"{"PlaySessionId":"ps2","MediaSources":[{"Id":"ms9","SupportsDirectPlay":false,"SupportsDirectStream":false,"TranscodingUrl":"/videos/it1/master.m3u8?MediaSourceId=ms9","MediaStreams":[]}]}"#;

#[test]
fn playback_info_asks_with_a_profile_and_plays_the_file_directly() {
    crate::test_support::warm_up();
    let f = fake(&[("POST /Items/it1/PlaybackInfo", &[(200, DIRECT)])]);
    let c = Client::new("dev");
    let info = run(c.playback_info(&f.address, "tok", "u1", "it1", 123)).unwrap();
    let req = f.reqs.lock().unwrap()[0].clone();
    assert!(req.auth.contains("Token=\"tok\""));
    let body: Value = serde_json::from_str(&req.body).unwrap();
    assert_eq!(body["UserId"], "u1");
    assert_eq!(body["StartTimeTicks"], 123);
    assert_eq!(
        body["DeviceProfile"]["DirectPlayProfiles"][0]["Type"],
        "Video"
    );
    assert_eq!(info.method, PlayMethod::DirectPlay);
    assert_eq!(info.play_session_id, "ps1");
    assert_eq!(
        info.url,
        format!(
            "{}/Videos/it1/stream?static=true&mediaSourceId=ms1&playSessionId=ps1",
            f.address
        )
    );
    assert!(!info.url.contains("tok") && !info.url.contains("api_key"));
    assert_eq!(info.default_audio, Some(1));
    assert_eq!(info.default_subtitle, None);
    assert_eq!(info.streams.len(), 3);
    assert_eq!(
        info.streams[2].external_url.as_deref(),
        Some(format!("{}/Videos/it1/ms1/Subtitles/2/0/Stream.srt", f.address).as_str())
    );
}

#[test]
fn a_source_the_server_transcodes_plays_its_transcoding_url() {
    crate::test_support::warm_up();
    let f = fake(&[("POST /Items/it1/PlaybackInfo", &[(200, TRANSCODE)])]);
    let c = Client::new("dev");
    let info = run(c.playback_info(&f.address, "tok", "u1", "it1", 0)).unwrap();
    assert_eq!(info.method, PlayMethod::Transcode);
    assert_eq!(
        info.url,
        format!("{}/videos/it1/master.m3u8?MediaSourceId=ms9", f.address)
    );
    assert!(!info.url.contains("tok"));
}

#[test]
fn no_playable_source_and_refusals_are_told_apart() {
    crate::test_support::warm_up();
    let f = fake(&[
        (
            "POST /Items/none/PlaybackInfo",
            &[(200, r#"{"MediaSources":[]}"#)],
        ),
        ("POST /Items/gone/PlaybackInfo", &[(401, "")]),
        ("POST /Items/boom/PlaybackInfo", &[(500, "")]),
    ]);
    let c = Client::new("dev");
    assert_eq!(
        run(c.playback_info(&f.address, "t", "u", "none", 0)),
        Err(Error::NotPlayable)
    );
    assert_eq!(
        run(c.playback_info(&f.address, "t", "u", "gone", 0)),
        Err(Error::Unauthorized)
    );
    assert_eq!(
        run(c.playback_info(&f.address, "t", "u", "boom", 0)),
        Err(Error::Status(500))
    );
    assert_eq!(
        Error::NotPlayable.describe("x"),
        "The server can't play this file"
    );
}

#[test]
fn reports_say_what_is_watched_and_how() {
    crate::test_support::warm_up();
    let f = fake(&[
        ("POST /Sessions/Playing", &[(204, "")]),
        ("POST /Sessions/Playing/Progress", &[(204, "")]),
        ("POST /Sessions/Playing/Stopped", &[(204, "")]),
    ]);
    let c = Client::new("dev");
    let mut r = Report {
        item_id: "it1".into(),
        media_source_id: "ms1".into(),
        play_session_id: "ps1".into(),
        position_ticks: 450_000_000,
        paused: true,
        audio: Some(2),
        subtitle: None,
        method: PlayMethod::DirectStream,
        failed: false,
    };
    run(c.report(&f.address, "tok", ReportKind::Start, &r)).unwrap();
    run(c.report(&f.address, "tok", ReportKind::Progress, &r)).unwrap();
    r.subtitle = Some(4);
    r.failed = true;
    run(c.report(&f.address, "tok", ReportKind::Stopped, &r)).unwrap();
    let reqs = f.reqs.lock().unwrap();
    let body = |line: &str| -> Value {
        let r = reqs.iter().find(|r| r.line == line).unwrap();
        assert!(r.auth.contains("Token=\"tok\""));
        serde_json::from_str(&r.body).unwrap()
    };
    let start = body("POST /Sessions/Playing");
    assert_eq!(start["ItemId"], "it1");
    assert_eq!(start["MediaSourceId"], "ms1");
    assert_eq!(start["PlaySessionId"], "ps1");
    assert_eq!(start["PositionTicks"], 450_000_000);
    assert_eq!(start["IsPaused"], true);
    assert_eq!(start["AudioStreamIndex"], 2);
    assert_eq!(start["SubtitleStreamIndex"], -1, "off");
    assert_eq!(start["PlayMethod"], "DirectStream");
    assert_eq!(
        body("POST /Sessions/Playing/Progress")["PositionTicks"],
        450_000_000
    );
    let stopped = body("POST /Sessions/Playing/Stopped");
    assert_eq!(stopped["PositionTicks"], 450_000_000);
    assert_eq!(stopped["Failed"], true);
    assert!(stopped.get("IsPaused").is_none());
}

#[test]
fn an_item_comes_with_its_user_data() {
    crate::test_support::warm_up();
    let f = fake(&[(
        "GET /Items?userId=u1&ids=e1",
        &[(
            200,
            r#"{"Items":[{"Id":"e1","Name":"Pilot","Type":"Episode","SeriesId":"s1","SeriesName":"Show","ParentIndexNumber":1,"IndexNumber":3,"UserData":{"PlaybackPositionTicks":9000000000,"Played":false}}],"TotalRecordCount":1}"#,
        )],
    )]);
    let c = Client::new("d");
    let item = run(c.item(&f.address, "t", "u1", "e1")).unwrap();
    assert_eq!(item.kind, "Episode");
    assert_eq!(item.series_id.as_deref(), Some("s1"));
    assert_eq!((item.season, item.episode), (Some(1), Some(3)));
    assert_eq!(item.position_ticks, 9_000_000_000);
    assert!(!item.played);
    let none = fake(&[("GET /Items", &[(200, r#"{"Items":[]}"#)])]);
    assert_eq!(
        run(c.item(&none.address, "t", "u1", "x")),
        Err(Error::Status(404))
    );
}

#[test]
fn seasons_and_episodes_come_in_order_and_one_season_can_be_asked_for() {
    crate::test_support::warm_up();
    let f = fake(&[
        (
            "GET /Shows/s1/Seasons?userId=u1",
            &[(
                200,
                r#"{"Items":[{"Id":"a","Name":"Season 1","Type":"Season","IndexNumber":1},{"Id":"b","Name":"Season 2","Type":"Season","IndexNumber":2}]}"#,
            )],
        ),
        (
            "GET /Shows/s1/Episodes?userId=u1&fields=Overview&seasonId=b",
            &[(
                200,
                r#"{"Items":[{"Id":"e1","Name":"Pilot","Type":"Episode","SeriesId":"s1","ParentIndexNumber":2,"IndexNumber":1,"UserData":{"PlaybackPositionTicks":0,"Played":true}}]}"#,
            )],
        ),
        (
            "GET /Shows/s1/Episodes?userId=u1&fields=Overview",
            &[(
                200,
                r#"{"Items":[{"Id":"x","Name":"X","Type":"Episode"},{"Id":"e1","Name":"Pilot","Type":"Episode"}]}"#,
            )],
        ),
    ]);
    let c = Client::new("d");
    let seasons = run(c.seasons(&f.address, "t", "u1", "s1")).unwrap();
    assert_eq!(
        seasons
            .iter()
            .map(|s| (s.name.as_str(), s.season))
            .collect::<Vec<_>>(),
        [("Season 1", None), ("Season 2", None)],
        "a season's own number is its IndexNumber, not the parent's"
    );
    assert_eq!(seasons[1].episode, Some(2));
    let eps = run(c.episodes(&f.address, "t", "u1", "s1", Some("b"))).unwrap();
    assert_eq!(eps.len(), 1);
    assert_eq!((eps[0].season, eps[0].episode), (Some(2), Some(1)));
    assert!(eps[0].played);
    let all = run(c.episodes(&f.address, "t", "u1", "s1", None)).unwrap();
    assert_eq!(
        all.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
        ["x", "e1"]
    );
}

#[test]
fn watched_and_unwatched_are_a_post_and_a_delete() {
    crate::test_support::warm_up();
    let f = fake(&[
        ("POST /UserPlayedItems/it1?userId=u1", &[(200, "{}")]),
        ("DELETE /UserPlayedItems/it1?userId=u1", &[(200, "{}")]),
        ("POST /UserPlayedItems/bad", &[(500, "")]),
    ]);
    let c = Client::new("d");
    run(c.set_played(&f.address, "tok", "u1", "it1", true)).unwrap();
    run(c.set_played(&f.address, "tok", "u1", "it1", false)).unwrap();
    assert_eq!(f.count("POST /UserPlayedItems/it1"), 1);
    assert_eq!(f.count("DELETE /UserPlayedItems/it1"), 1);
    assert_eq!(
        run(c.set_played(&f.address, "tok", "u1", "bad", true)),
        Err(Error::Status(500))
    );
}

#[test]
fn a_search_asks_for_matching_titles_series_and_episodes_with_the_term_escaped() {
    crate::test_support::warm_up();
    let f = fake(&[(
        "GET /Items?userId=u%201&searchTerm=",
        &[(
            200,
            r#"{"Items":[{"Id":"s1","Name":"Severance","Type":"Series","IsFolder":true},{"Id":"e1","Name":"Pilot","Type":"Episode","SeriesName":"Severance"}]}"#,
        )],
    )]);
    let c = Client::new("d");
    let items = run(c.search(&f.address, "tok", "u 1", "a&b c")).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[1].series_name, "Severance");
    let req = f.reqs.lock().unwrap()[0].clone();
    for part in [
        "searchTerm=a%26b%20c",
        "recursive=true",
        "includeItemTypes=Movie,Series,Episode",
        "limit=60",
    ] {
        assert!(req.line.contains(part), "{part}: {}", req.line);
    }
    assert!(req.auth.contains("Token=\"tok\""));
}

#[test]
fn playback_info_sends_the_bitrate_cap() {
    crate::test_support::warm_up();
    let f = fake(&[("POST /Items/it1/PlaybackInfo", &[(200, DIRECT)])]);
    let c = Client::new("dev");
    let capped = PlaybackRequest {
        max_bitrate: Some(8_000_000),
        ..PlaybackRequest::default()
    };
    run(c.playback_info_for(&f.address, "tok", "u1", "it1", &capped)).unwrap();
    run(c.playback_info(&f.address, "tok", "u1", "it1", 0)).unwrap();
    let reqs = f.reqs.lock().unwrap().clone();
    let body: Value = serde_json::from_str(&reqs[0].body).unwrap();
    assert_eq!(body["MaxStreamingBitrate"], 8_000_000);
    assert_eq!(body["DeviceProfile"]["MaxStreamingBitrate"], 8_000_000);
    let none: Value = serde_json::from_str(&reqs[1].body).unwrap();
    assert!(
        none.get("MaxStreamingBitrate").is_none(),
        "no cap, no field"
    );
    assert_eq!(none["DeviceProfile"]["MaxStreamingBitrate"], 1_000_000_000);
}

#[test]
fn playback_info_sends_the_chosen_streams() {
    crate::test_support::warm_up();
    let f = fake(&[("POST /Items/it1/PlaybackInfo", &[(200, TRANSCODE)])]);
    let c = Client::new("dev");
    let req = PlaybackRequest {
        start_ticks: 600_000_000,
        audio: Some(2),
        subtitle: Some(Some(5)),
        ..PlaybackRequest::default()
    };
    run(c.playback_info_for(&f.address, "tok", "u1", "it1", &req)).unwrap();
    let off = PlaybackRequest {
        subtitle: Some(None),
        ..PlaybackRequest::default()
    };
    run(c.playback_info_for(&f.address, "tok", "u1", "it1", &off)).unwrap();
    let reqs = f.reqs.lock().unwrap().clone();
    let a: Value = serde_json::from_str(&reqs[0].body).unwrap();
    assert_eq!(a["AudioStreamIndex"], 2);
    assert_eq!(a["SubtitleStreamIndex"], 5);
    assert_eq!(a["StartTimeTicks"], 600_000_000);
    let b: Value = serde_json::from_str(&reqs[1].body).unwrap();
    assert_eq!(b["SubtitleStreamIndex"], -1, "off is -1");
    assert!(b.get("AudioStreamIndex").is_none());
}

#[test]
fn a_transcode_request_leaves_bitmap_subtitles_to_the_server() {
    let formats = |p: &Value, method: &str| -> Vec<String> {
        p["SubtitleProfiles"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s["Method"] == method)
            .map(|s| s["Format"].as_str().unwrap().to_owned())
            .collect()
    };
    let direct = profile(None, false);
    assert!(formats(&direct, "Embed").contains(&"pgssub".to_owned()));
    let xcode = profile(None, true);
    for bitmap in ["pgssub", "dvdsub", "dvbsub"] {
        for method in ["Embed", "External"] {
            assert!(
                !formats(&xcode, method).contains(&bitmap.to_owned()),
                "{bitmap} {method}"
            );
        }
    }
    assert!(
        formats(&xcode, "External").contains(&"srt".to_owned()),
        "text stays deliverable"
    );
    assert!(formats(&xcode, "Embed").is_empty());
    assert!(is_bitmap_subtitle("PGSSUB") && is_bitmap_subtitle("hdmv_pgs_subtitle"));
    assert!(!is_bitmap_subtitle("subrip") && !is_bitmap_subtitle("ass"));
}

#[test]
fn a_transcode_counts_a_delivered_text_subtitle_as_a_file() {
    let v: Value = serde_json::from_str(
        r#"{"PlaySessionId":"p","MediaSources":[{"Id":"m","TranscodingUrl":"/videos/i/master.m3u8","MediaStreams":[
 {"Index":3,"Type":"Subtitle","Codec":"subrip","IsExternal":false,"DeliveryMethod":"External","DeliveryUrl":"/Videos/i/m/Subtitles/3/0/Stream.srt"}]}]}"#,
    )
    .unwrap();
    let info = parse_play_info("http://s", "i", &v).unwrap();
    assert_eq!(
        info.streams[0].external_url.as_deref(),
        Some("http://s/Videos/i/m/Subtitles/3/0/Stream.srt")
    );
    let direct = DIRECT.replace(
        "\"IsExternal\":true",
        "\"IsExternal\":false,\"DeliveryMethod\":\"External\"",
    );
    let info = parse_play_info("http://s", "i", &serde_json::from_str(&direct).unwrap()).unwrap();
    assert!(
        info.streams[2].external_url.is_none(),
        "a direct play keeps its embedded track"
    );
}

#[test]
fn a_real_servers_answer_gives_the_subtitle_file_without_the_token() {
    // Recorded from Jellyfin 12.4 (scripts/manual/real-jellyfin.sh): the external file is
    // stream 0, before the video, and its DeliveryUrl carries ApiKey=.
    let v: Value =
        serde_json::from_str(include_str!("fixtures/playback-info-direct.json")).unwrap();
    let info = parse_play_info("http://s", "i", &v).unwrap();
    assert_eq!(info.method, PlayMethod::DirectPlay);
    assert!(info.url.contains("static=true") && !info.url.to_lowercase().contains("apikey"));
    let file = info.streams.iter().find(|s| s.index == 0).unwrap();
    let url = file.external_url.as_deref().unwrap();
    assert!(url.ends_with("/Subtitles/0/0/Stream.subrip"), "{url}");
    assert_eq!(info.default_subtitle, Some(0));
    assert_eq!(info.default_audio, Some(2));
    assert_eq!(
        without_token("http://s/a.m3u8?x=1&api_key=T&y=2"),
        "http://s/a.m3u8?x=1&y=2"
    );
}

#[test]
fn subtitles_are_searched_and_downloaded_by_item_and_language() {
    crate::test_support::warm_up();
    let f = fake(&[
        (
            "GET /Items/it1/RemoteSearch/Subtitles/eng",
            &[(
                200,
                r#"[{"Id":"s1","Name":"N","ProviderName":"OpenSubtitles","Format":"srt","ThreeLetterISOLanguageName":"eng"}]"#,
            )],
        ),
        ("POST /Items/it1/RemoteSearch/Subtitles/s1", &[(204, "")]),
        ("GET /Items/it2/RemoteSearch/Subtitles/eng", &[(403, "")]),
        (
            "GET /Users/Me",
            &[(
                200,
                r#"{"Policy":{"EnableSubtitleManagement":false,"IsAdministrator":true}}"#,
            )],
        ),
    ]);
    let c = Client::new("dev");
    let found = run(c.search_subtitles(&f.address, "tok", "it1", "eng")).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].provider, "OpenSubtitles");
    run(c.download_subtitle(&f.address, "tok", "it1", &found[0].id)).unwrap();
    assert!(f.reqs.lock().unwrap()[0].auth.contains("Token=\"tok\""));
    let denied = run(c.search_subtitles(&f.address, "tok", "it2", "eng"));
    assert!(matches!(denied, Err(Error::Status(403))));
    let a = run(c.account(&f.address, "tok")).unwrap();
    assert!(!a.manages_subtitles && a.is_admin);
    assert!(parse_account(&serde_json::json!({})).manages_subtitles);
}

fn person(id: &str, kind: &str, role: &str) -> Person {
    Person {
        id: id.into(),
        name: id.into(),
        role: role.into(),
        kind: kind.into(),
        image_tag: None,
    }
}

#[test]
fn people_are_read_from_the_item() {
    let v = serde_json::json!({"People": [
        {"Name": "A", "Id": "a", "Role": "Ripley", "Type": "Actor", "PrimaryImageTag": "t1"},
        {"Name": "B", "Id": "b", "Type": "Director", "PrimaryImageTag": ""},
        {"Name": "no id"}]});
    let p = parse_people(&v);
    assert_eq!(p.len(), 2);
    assert_eq!(p[0].image_tag.as_deref(), Some("t1"));
    assert_eq!(p[1].image_tag, None, "an empty tag is no image");
    assert_eq!(p[0].caption(), "Ripley");
    assert_eq!(p[1].caption(), "Director", "no role: the kind");
    assert!(parse_people(&serde_json::json!({})).is_empty());
}

#[test]
fn the_cast_is_directors_writers_actors_then_the_rest_once_each() {
    let ordered = order_cast(vec![
        person("p1", "Producer", ""),
        person("a1", "Actor", "X"),
        person("w1", "Writer", ""),
        person("a2", "GuestStar", "Y"),
        person("d1", "Director", ""),
        person("w1", "Writer", ""),
        person("d1", "Writer", ""),
        person("a3", "Actor", "Z"),
    ]);
    let ids: Vec<_> = ordered.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["d1", "w1", "a1", "a2", "a3", "p1"]);
    let many: Vec<_> = (0..250)
        .map(|n| person(&format!("x{n}"), "Actor", ""))
        .collect();
    assert_eq!(order_cast(many).len(), CAST_LIMIT);
}

#[test]
fn a_person_has_a_life_line_and_a_titles_request() {
    let v = serde_json::json!({"Id": "p", "Name": "N", "Overview": "bio",
        "PremiereDate": "1937-11-30T00:00:00.0000000Z", "EndDate": "2016-01-02T00:00:00Z",
        "ProductionLocations": ["Tyne and Wear, England"], "ImageTags": {"Primary": "x"}});
    let p = parse_person(&v).unwrap();
    assert_eq!(
        p.life_line(),
        "Born 1937 in Tyne and Wear, England  ·  Died 2016"
    );
    assert_eq!(p.image_tag.as_deref(), Some("x"));
    let bare = parse_person(&serde_json::json!({"Id": "p", "Name": "N"})).unwrap();
    assert_eq!(bare.life_line(), "");
    assert_eq!(
        person_titles_path("U1", "p-1", 100),
        "/Items?userId=U1&personIds=p-1&recursive=true&includeItemTypes=Movie,Series&sortBy=PremiereDate,SortName&sortOrder=Descending&startIndex=100&limit=100&fields=Overview"
    );
}

#[test]
fn similar_titles_are_asked_for_once_and_cleaned() {
    assert_eq!(
        similar_path("U 1", "m1"),
        "/Items/m1/Similar?userId=U%201&limit=20&fields=Overview"
    );
    let it = |id: &str, kind: &str, series: Option<&str>| Item {
        id: id.into(),
        name: id.into(),
        kind: kind.into(),
        series_id: series.map(str::to_owned),
        ..Item::default()
    };
    let got = clean_similar(
        vec![
            it("b", "Movie", None),
            it("me", "Movie", None),
            it("p", "Person", None),
            it("e", "Episode", Some("me")),
            it("x", "Episode", Some("other")),
            it("a", "Series", None),
            it("b", "Movie", None),
            it("au", "Audio", None),
            it("bs", "BoxSet", None),
            it("c", "Movie", Some("me")),
        ],
        "me",
    );
    let ids: Vec<&str> = got.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["b", "a"], "in the server's order, each once");
    let many: Vec<Item> = (0..30)
        .map(|n| it(&format!("m{n}"), "Movie", None))
        .collect();
    assert_eq!(clean_similar(many, "me").len(), SIMILAR_LIMIT);
}
