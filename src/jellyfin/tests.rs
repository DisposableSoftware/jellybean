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
                        .find(|(route, _)| key.starts_with(route.as_str()));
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
            is_folder: false
        }
    );
    assert!(views[1].poster_tag.is_none() && views[1].is_folder && views[1].year.is_none());
    assert_eq!(run(c.resume(&s.address, "TOK", "u 1")).unwrap().len(), 2);
    let (items, total) = run(c.library(&s.address, "TOK", "u 1", "p1", 100)).unwrap();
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
        "sortBy=SortName",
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
        &run(c.poster(&s.address, "TOK", "a1", "t1")).unwrap()[..],
        b"PNGBYTES"
    );
    let gone = fake(&[("GET /UserViews", &[(401, "")])]);
    assert_eq!(
        run(c.views(&gone.address, "TOK", "u")),
        Err(Error::Unauthorized)
    );
    assert_eq!(
        run(c.poster(&closed_port(), "TOK", "a1", "t1")),
        Err(Error::Unreachable)
    );
    assert_eq!(
        run(c.resume(&closed_port(), "TOK", "u")),
        Err(Error::Unreachable)
    );
}

/// `PERF-10`: Next Up answers with `Items`, Latest with a bare list; both ask for 20.
#[test]
fn next_up_and_latest_are_read() {
    let s = fake(&[
        ("GET /Shows/NextUp?userId=u%201", &[(200, ITEMS)]),
        (
            "GET /Items/Latest?userId=u%201",
            &[(200, r#"[{"Id":"l1","Name":"Newest"},{"Name":"no id"}]"#)],
        ),
    ]);
    let c = Client::new("d");
    assert_eq!(run(c.next_up(&s.address, "TOK", "u 1")).unwrap().len(), 2);
    let latest = run(c.latest(&s.address, "TOK", "u 1")).unwrap();
    assert_eq!(latest.len(), 1);
    assert_eq!(latest[0].name, "Newest");
    let reqs = s.reqs.lock().unwrap();
    assert!(reqs.iter().all(|r| r.line.contains("limit=20")));
}

/// `PERF-2`: the image tag goes with the poster request.
#[test]
fn a_poster_request_carries_the_image_tag() {
    let s = fake(&[("GET /Items/a1/Images/Primary", &[(200, "PNG")])]);
    let c = Client::new("d");
    run(c.poster(&s.address, "TOK", "a1", "9f 3")).unwrap();
    let reqs = s.reqs.lock().unwrap();
    assert!(
        reqs[0].line.contains("maxWidth=400&tag=9f%203"),
        "{}",
        reqs[0].line
    );
}
