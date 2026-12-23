use super::*;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};

fn run<T>(f: impl std::future::Future<Output = T>) -> T {
    crate::test_support::warm_up();
    let ctx = glib::MainContext::new();
    ctx.with_thread_default(|| ctx.block_on(f)).unwrap()
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "jellybean-test-update-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn sha(bytes: &[u8]) -> String {
    glib::compute_checksum_for_data(glib::ChecksumType::Sha256, bytes)
        .unwrap()
        .to_string()
}

// ---- a fake GitHub on 127.0.0.1 ----------------------------------------------------

#[derive(Clone)]
struct Route {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    slow: bool,
}

fn ok(body: impl Into<Vec<u8>>) -> Route {
    Route {
        status: 200,
        headers: vec![],
        body: body.into(),
        slow: false,
    }
}

struct Fake {
    origin: String,
    log: Arc<Mutex<Vec<String>>>,
}

impl Fake {
    fn requests(&self, prefix: &str) -> usize {
        self.log
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l.starts_with(prefix))
            .count()
    }
}

/// A 129-byte static x86-64 ELF that does one thing: exits 0 (`"true"`), exits 1 (`"false"`) or
/// never ends (`"yes"`). The AppImage type 2 marker sits in the ELF header's padding, where
/// the real runtime puts it, so no program of the host is needed (a Nix sandbox has few).
fn fake_appimage(marker: bool, program: &str) -> Vec<u8> {
    let code: &[u8] = match program {
        "true" => &[0x31, 0xff, 0xb8, 0x3c, 0, 0, 0, 0x0f, 0x05],
        "false" => &[0xbf, 1, 0, 0, 0, 0xb8, 0x3c, 0, 0, 0, 0x0f, 0x05],
        "yes" => &[0xeb, 0xfe],
        other => panic!("no fake for {other}"),
    };
    let total = 120 + code.len() as u64;
    let mut b = Vec::new();
    b.extend_from_slice(b"\x7fELF\x02\x01\x01\x00");
    b.extend_from_slice(if marker {
        b"AI\x02\0\0\0\0\0"
    } else {
        &[0u8; 8]
    });
    b.extend_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    b.extend_from_slice(&0x3eu16.to_le_bytes()); // x86-64
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&0x400078u64.to_le_bytes()); // entry
    b.extend_from_slice(&64u64.to_le_bytes()); // program headers
    b.extend_from_slice(&0u64.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    for v in [64u16, 56, 1, 0, 0, 0] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&1u32.to_le_bytes()); // PT_LOAD
    b.extend_from_slice(&5u32.to_le_bytes()); // R+X
    for v in [0u64, 0x400000, 0x400000, total, total, 0x1000] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(code);
    b
}

const VERSION_NOW: &str = "0.1.0";

/// The `releases/latest` answer for `tag`, its assets on `origin`.
fn release(
    origin: &str,
    tag: &str,
    image: &[u8],
    sums_hash: &str,
    digest: Option<String>,
    size: Option<usize>,
) -> Value {
    let name = format!("Jellybean-{}-x86_64.AppImage", tag.trim_start_matches('v'));
    let sums = format!("{sums_hash}  {name}\n");
    let mut image_asset = json!({
        "name": name, "size": size.unwrap_or(image.len()),
        "browser_download_url": format!("{origin}/download/{tag}/{name}"),
    });
    if let Some(d) = digest {
        image_asset["digest"] = json!(format!("sha256:{d}"));
    }
    json!({
        "tag_name": tag, "draft": false, "prerelease": false,
        "name": "SECRET NAME", "body": "SECRET RELEASE NOTES",
        "assets": [image_asset, {
            "name": "SHA256SUMS", "size": sums.len(),
            "browser_download_url": format!("{origin}/download/{tag}/SHA256SUMS"),
        }],
    })
}

struct Setup {
    fake: Fake,
    dir: PathBuf,
    appimage: PathBuf,
    old: Vec<u8>,
}

/// A fake release server for `tag` and an installed old AppImage in a temp folder.
fn setup(
    name: &str,
    tag: &str,
    image: Vec<u8>,
    sums_hash: Option<String>,
    digest: Option<String>,
    size: Option<usize>,
) -> Setup {
    let dir = temp(name);
    let old = fake_appimage(true, "true");
    let appimage = dir.join("Jellybean.AppImage");
    std::fs::write(&appimage, &old).unwrap();
    std::fs::set_permissions(&appimage, std::fs::Permissions::from_mode(0o755)).unwrap();
    let version = tag.trim_start_matches('v');
    let image_name = format!("Jellybean-{version}-x86_64.AppImage");
    let hash = sums_hash.unwrap_or_else(|| sha(&image));
    let fake = serve_release(tag, &image_name, image, hash, digest, size);
    Setup {
        fake,
        dir,
        appimage,
        old,
    }
}

fn serve_release(
    tag: &str,
    image_name: &str,
    image: Vec<u8>,
    hash: String,
    digest: Option<String>,
    size: Option<usize>,
) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let json = release(&origin, tag, &image, &hash, digest, size).to_string();
    let sums = format!("{hash}  {image_name}\n");
    let routes: Vec<(String, Route)> = vec![
        ("/releases/latest".into(), ok(json)),
        (format!("/download/{tag}/SHA256SUMS"), ok(sums)),
        (format!("/download/{tag}/{image_name}"), ok(image)),
    ];
    serve_on(listener, routes)
}

fn serve_on(listener: TcpListener, routes: Vec<(String, Route)>) -> Fake {
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let log = Arc::new(Mutex::new(Vec::new()));
    let routes = Arc::new(routes);
    let l2 = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let (routes, log) = (routes.clone(), l2.clone());
            std::thread::spawn(move || respond(stream, &routes, &log));
        }
    });
    Fake { origin, log }
}

fn respond(stream: std::net::TcpStream, routes: &[(String, Route)], log: &Mutex<Vec<String>>) {
    let mut r = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    if r.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    loop {
        let mut h = String::new();
        r.read_line(&mut h).unwrap();
        if h.trim().is_empty() {
            break;
        }
    }
    let path = line.split_whitespace().nth(1).unwrap_or("").to_owned();
    log.lock().unwrap().push(path.clone());
    let route = routes
        .iter()
        .find(|(k, _)| path.starts_with(k.as_str()))
        .map(|(_, v)| v.clone());
    let route = route.unwrap_or(Route {
        status: 404,
        headers: vec![],
        body: vec![],
        slow: false,
    });
    let mut out = stream;
    let mut head = format!(
        "HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n",
        route.status,
        route.body.len()
    );
    for (k, v) in &route.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let _ = out.write_all(head.as_bytes());
    if route.slow {
        for chunk in route.body.chunks(4096) {
            if out.write_all(chunk).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    } else {
        let _ = out.write_all(&route.body);
    }
}

fn updater(s: &Setup, check_at_start: bool) -> Rc<Updater> {
    let src = Source::local(format!("{}/releases/latest", s.fake.origin)).unwrap();
    Updater::new(
        src,
        Some(s.appimage.clone()),
        s.dir.join("state/jellybean"),
        VERSION_NOW,
        check_at_start,
    )
}

fn good_image() -> Vec<u8> {
    let mut b = fake_appimage(true, "true");
    b.extend_from_slice(b"NEW VERSION");
    b
}

// ---- tests -------------------------------------------------------------------------

#[test]
fn versions_compare_as_numbers_and_never_go_down() {
    assert!(is_newer("0.10.0", "0.9.0"));
    assert!(is_newer("v1.0.0", "0.99.99"));
    assert!(!is_newer("0.1.0", "0.1.0"));
    assert!(!is_newer("0.1.0", "0.2.0"));
    assert!(!is_newer("0.2.0-rc1", "0.1.0"));
    assert!(!is_newer("1.0", "0.1.0"));
    assert!(!is_newer("x.y.z", "0.1.0"));
    assert_eq!(parse_version("v1.2.3"), Some(vec![1, 2, 3]));
}

#[test]
fn only_a_writable_appimage_is_supported() {
    use std::ffi::OsStr;
    let dir = temp("support");
    let file = dir.join("J.AppImage");
    std::fs::write(&file, b"x").unwrap();
    assert_eq!(supported(Some(file.as_os_str())), Some(file.clone()));
    assert!(
        !dir.join(".jellybean-write-test-1").exists(),
        "the probe file is gone"
    );
    assert!(supported(None).is_none());
    assert!(supported(Some(OsStr::new("relative.AppImage"))).is_none());
    assert!(supported(Some(dir.join("missing").as_os_str())).is_none());
    assert!(supported(Some(dir.as_os_str())).is_none(), "a folder");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();
    if !nix_root() {
        assert!(
            supported(Some(file.as_os_str())).is_none(),
            "a read-only file"
        );
    }
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    if !nix_root() {
        assert!(
            supported(Some(file.as_os_str())).is_none(),
            "a read-only folder"
        );
    }
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn nix_root() -> bool {
    std::fs::metadata("/proc/self")
        .map(|m| std::os::unix::fs::MetadataExt::uid(&m) == 0)
        .unwrap_or(false)
}

#[test]
fn a_release_is_read_strictly() {
    let src = Source::local("http://127.0.0.1:5000/releases/latest".into()).unwrap();
    let good = release(
        "http://127.0.0.1:5000",
        "v0.2.0",
        b"img",
        &sha(b"img"),
        None,
        None,
    );
    let r = parse_release(&good, &src).unwrap().unwrap();
    assert_eq!(
        (r.version.as_str(), r.image.name.as_str()),
        ("0.2.0", "Jellybean-0.2.0-x86_64.AppImage")
    );
    let bad = |edit: &dyn Fn(&mut Value)| {
        let mut v = good.clone();
        edit(&mut v);
        parse_release(&v, &src)
    };
    assert!(
        bad(&|v| v["assets"][0]["browser_download_url"] = json!("http://evil.example/x")).is_err(),
        "a foreign host"
    );
    assert!(
        bad(&|v| v["assets"][0]["browser_download_url"] = json!("http://127.0.0.1:5001/x"))
            .is_err(),
        "another port"
    );
    assert!(
        bad(&|v| v["assets"][0]["size"] = json!(0)).is_err(),
        "no size"
    );
    assert!(
        bad(&|v| v["assets"][0]["size"] = json!(2u64 << 30)).is_err(),
        "over 1 GiB"
    );
    assert!(
        bad(&|v| v["assets"][0]["size"] = json!("big")).is_err(),
        "a text size"
    );
    assert!(
        bad(&|v| v["assets"][0]["digest"] = json!("sha256:zz")).is_err(),
        "a broken digest"
    );
    assert!(bad(&|v| v["assets"][0]["digest"] = json!("md5:abcd")).is_err());
    assert!(
        bad(&|v| {
            let a = v["assets"][0].clone();
            v["assets"].as_array_mut().unwrap().push(a);
        })
        .is_err(),
        "the AppImage twice"
    );
    assert!(
        bad(&|v| {
            v["assets"].as_array_mut().unwrap().pop();
        })
        .is_err(),
        "no SHA256SUMS"
    );
    assert!(
        bad(&|v| v["tag_name"] = json!("0.2.0")).is_err(),
        "a tag without v"
    );
    assert!(bad(&|v| v["tag_name"] = json!("v0.2")).is_err());
    assert_eq!(bad(&|v| v["draft"] = json!(true)), Ok(None));
    assert_eq!(bad(&|v| v["prerelease"] = json!(true)), Ok(None));
    // On GitHub the asset URLs are exactly the release's own downloads.
    let gh = Source {
        api: "x".into(),
        local: None,
    };
    let mut v = release(
        "https://github.com/DisposableSoftware/jellybean/releases/download/v0.2.0",
        "v0.2.0",
        b"i",
        &sha(b"i"),
        None,
        None,
    );
    v["assets"][0]["browser_download_url"] = json!(
        "https://github.com/DisposableSoftware/jellybean/releases/download/v0.2.0/Jellybean-0.2.0-x86_64.AppImage"
    );
    v["assets"][1]["browser_download_url"] = json!(
        "https://github.com/DisposableSoftware/jellybean/releases/download/v0.2.0/SHA256SUMS"
    );
    assert!(parse_release(&v, &gh).unwrap().is_some());
    v["assets"][1]["browser_download_url"] =
        json!("https://github.com/other/repo/releases/download/v0.2.0/SHA256SUMS");
    assert!(parse_release(&v, &gh).is_err(), "another repo");
    v["assets"][1]["browser_download_url"] =
        json!("http://github.com/DisposableSoftware/jellybean/releases/download/v0.2.0/SHA256SUMS");
    assert!(parse_release(&v, &gh).is_err(), "plain http");
    v["assets"][1]["browser_download_url"] = json!(
        "https://u:p@github.com/DisposableSoftware/jellybean/releases/download/v0.2.0/SHA256SUMS"
    );
    assert!(parse_release(&v, &gh).is_err(), "user info");
    assert!(Source::local("http://127.0.0.1:80/".into()).is_some());
    assert!(Source::local("http://localhost:80/x".into()).is_none());
    assert!(Source::local("https://127.0.0.1:80/x".into()).is_none());
    assert!(
        Source::local("http://127.0.0.1:80".into()).is_none(),
        "no path"
    );
}

#[test]
fn no_text_of_a_release_is_shown() {
    let src = Source::local("http://127.0.0.1:5000/x".into()).unwrap();
    let r = parse_release(
        &release(
            "http://127.0.0.1:5000",
            "v0.2.0",
            b"i",
            &sha(b"i"),
            None,
            None,
        ),
        &src,
    )
    .unwrap()
    .unwrap();
    let shown = format!("{r:?}");
    assert!(!shown.contains("SECRET"), "{shown}");
}

#[test]
fn the_check_finds_only_a_newer_stable_release() {
    for (tag, newer) in [
        ("v0.2.0", true),
        ("v0.1.0", false),
        ("v0.0.9", false),
        ("v0.10.0", true),
    ] {
        let s = setup("check", tag, good_image(), None, None, None);
        let u = updater(&s, true);
        run(u.check(true));
        assert_eq!(
            u.state() == State::Available(tag[1..].into()),
            newer,
            "{tag}: {:?}",
            u.state()
        );
    }
    // Offline: no change, no error.
    let s = setup("offline", "v0.2.0", good_image(), None, None, None);
    let u = Updater::new(
        Source::local("http://127.0.0.1:1/x".into()).unwrap(),
        Some(s.appimage.clone()),
        s.dir.join("state/jellybean"),
        VERSION_NOW,
        true,
    );
    run(u.check(true));
    assert_eq!(u.state(), State::UpToDate);
}

#[test]
fn hourly_at_start_always_by_hand_and_never_when_unsupported() {
    let s = setup("hourly", "v0.2.0", good_image(), None, None, None);
    let u = updater(&s, true);
    run(u.check(false));
    assert_eq!(
        s.fake.requests("/releases/latest"),
        1,
        "one request at start"
    );
    // The next start within the hour remembers the version and asks nothing.
    let u2 = updater(&s, true);
    run(u2.check(false));
    assert_eq!(
        s.fake.requests("/releases/latest"),
        1,
        "none within the hour"
    );
    assert_eq!(
        u2.state(),
        State::Available("0.2.0".into()),
        "the remembered version shows"
    );
    // By hand it asks again.
    let u3 = updater(&s, true);
    run(u3.check(true));
    assert_eq!(s.fake.requests("/releases/latest"), 2);
    // `[updates] check = false`: nothing at start, by hand still works.
    let s2 = setup("off", "v0.2.0", good_image(), None, None, None);
    let off = updater(&s2, false);
    run(off.check(false));
    assert_eq!(s2.fake.requests("/releases/latest"), 0);
    assert_eq!(off.state(), State::UpToDate);
    run(off.check(true));
    assert_eq!(s2.fake.requests("/releases/latest"), 1);
    // Unsupported: no request at all.
    let none = Updater::new(
        Source::local(format!("{}/releases/latest", s2.fake.origin)).unwrap(),
        None,
        s2.dir.join("st"),
        VERSION_NOW,
        true,
    );
    run(none.check(true));
    assert_eq!(none.state(), State::Unsupported);
    assert_eq!(s2.fake.requests("/releases/latest"), 1);
}

#[test]
fn an_update_downloads_checks_and_swaps() {
    let image = good_image();
    let s = setup(
        "swap",
        "v0.2.0",
        image.clone(),
        None,
        Some(sha(&image)),
        None,
    );
    let record = s.dir.join("state/jellybean-installer/files.sha256");
    std::fs::create_dir_all(record.parent().unwrap()).unwrap();
    std::fs::write(
        &record,
        format!("{}  {}\nabc  /other\n", sha(&s.old), s.appimage.display()),
    )
    .unwrap();
    let u = updater(&s, true);
    u.run_check.set(!binfmt_appimage());
    let open = std::fs::File::open(&s.appimage).unwrap();
    let progress = Rc::new(RefCell::new(Vec::new()));
    let p = progress.clone();
    u.subscribe(move |st| {
        if let State::Downloading(d, t) = st {
            p.borrow_mut().push((*d, *t));
        }
        true
    });
    run(u.check(true));
    run(u.update());
    assert_eq!(u.state(), State::Ready("0.2.0".into()));
    assert_eq!(
        std::fs::read(&s.appimage).unwrap(),
        image,
        "the new file is at the path"
    );
    assert_eq!(
        std::fs::read(with_suffix(&s.appimage, ".previous")).unwrap(),
        s.old,
        ".previous is a copy of the old one"
    );
    assert!(!with_suffix(&s.appimage, ".new").exists(), "no .new left");
    let mut old_read = Vec::new();
    std::io::Read::read_to_end(&mut &open, &mut old_read).unwrap();
    assert_eq!(
        old_read, s.old,
        "a handle opened before still reads the old file"
    );
    assert_eq!(
        std::fs::metadata(&s.appimage).unwrap().permissions().mode() & 0o111,
        0o111,
        "executable"
    );
    let progress = progress.borrow();
    assert!(
        progress
            .iter()
            .any(|(d, t)| *d > 0 && *t == image.len() as u64),
        "progress: {progress:?}"
    );
    let rec = std::fs::read_to_string(&record).unwrap();
    assert!(
        rec.contains(&format!("{}  {}", sha(&image), s.appimage.display())),
        "the record has the new hash: {rec}"
    );
    assert!(rec.contains("abc  /other"), "other lines stay");
    assert!(!rec.contains(&sha(&s.old)));
    assert!(
        !std::fs::read_dir(record.parent().unwrap())
            .unwrap()
            .any(|e| e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("self-update")),
        "no temp file"
    );
}

fn fails(
    name: &str,
    image: Vec<u8>,
    sums_hash: Option<String>,
    digest: Option<String>,
    size: Option<usize>,
    limit: Option<Duration>,
) -> (Setup, Rc<Updater>) {
    let s = setup(name, "v0.2.0", image, sums_hash, digest, size);
    let u = updater(&s, true);
    u.run_check.set(!binfmt_appimage());
    if let Some(l) = limit {
        u.verify_limit.set(l);
    }
    run(u.check(true));
    run(u.update());
    (s, u)
}

fn assert_untouched(s: &Setup, u: &Rc<Updater>, why: &str) {
    assert!(
        matches!(u.state(), State::Failed(ref m) if m.starts_with("Could not update Jellybean")),
        "{why}: {:?}",
        u.state()
    );
    assert_eq!(
        std::fs::read(&s.appimage).unwrap(),
        s.old,
        "{why}: the AppImage is untouched"
    );
    assert!(
        !with_suffix(&s.appimage, ".new").exists(),
        "{why}: the download is deleted"
    );
    assert!(
        !with_suffix(&s.appimage, ".previous").exists(),
        "{why}: nothing was kept"
    );
}

#[test]
fn a_bad_download_is_deleted_and_the_appimage_stays() {
    let img = good_image();
    let other = sha(b"something else");
    for (why, sums, digest, size) in [
        ("SHA256SUMS disagrees", Some(other.clone()), None, None),
        ("the digest disagrees", None, Some(other.clone()), None),
        ("the size is wrong", None, None, Some(img.len() + 10)),
    ] {
        let (s, u) = fails("bad", img.clone(), sums, digest, size, None);
        assert_untouched(&s, &u, why);
    }
    // A hash both lists agree on that the file does not have.
    let (s, u) = fails(
        "bad2",
        img.clone(),
        Some(other.clone()),
        Some(other.clone()),
        None,
        None,
    );
    assert_untouched(&s, &u, "both lists agree on a hash the file misses");
    // Not ELF, no type 2 marker, exit status 1, and a hang.
    let mut text = b"#!/bin/sh\nexit 0\n".to_vec();
    text.resize(64, 0);
    let (s, u) = fails("elf", text, None, None, None, None);
    assert_untouched(&s, &u, "not ELF");
    let (s, u) = fails(
        "magic",
        fake_appimage(false, "true"),
        None,
        None,
        None,
        None,
    );
    assert_untouched(&s, &u, "no type 2 marker");
    if !binfmt_appimage() {
        let (s, u) = fails("exit", fake_appimage(true, "false"), None, None, None, None);
        assert_untouched(&s, &u, "exit status 1");
        let started = std::time::Instant::now();
        let (s, u) = fails(
            "hang",
            fake_appimage(true, "yes"),
            None,
            None,
            None,
            Some(Duration::from_secs(1)),
        );
        assert_untouched(&s, &u, "a hang");
        assert!(
            started.elapsed() < Duration::from_secs(8),
            "stopped after the limit"
        );
    }
}

#[test]
fn a_missing_sums_line_and_a_foreign_redirect_fail() {
    let img = good_image();
    let s = setup("noline", "v0.2.0", img.clone(), None, None, None);
    // SHA256SUMS that names another file.
    let u = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", l.local_addr().unwrap());
        let json = release(&origin, "v0.2.0", &img, &sha(&img), None, None).to_string();
        let fake = serve_on(
            l,
            vec![
                ("/releases/latest".into(), ok(json)),
                (
                    "/download/v0.2.0/SHA256SUMS".into(),
                    ok(format!("{}  Other.AppImage\n", sha(&img))),
                ),
                (
                    "/download/v0.2.0/Jellybean-0.2.0-x86_64.AppImage".into(),
                    ok(img.clone()),
                ),
            ],
        );
        let src = Source::local(format!("{}/releases/latest", fake.origin)).unwrap();
        Updater::new(
            src,
            Some(s.appimage.clone()),
            s.dir.join("state/jellybean"),
            VERSION_NOW,
            true,
        )
    };
    run(u.check(true));
    run(u.update());
    assert_untouched(&s, &u, "no line for the file");

    // The AppImage URL redirects away from the test origin: refused before any request.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", l.local_addr().unwrap());
    let json = release(&origin, "v0.2.0", &img, &sha(&img), None, None).to_string();
    let mut redirect = ok(vec![]);
    redirect.status = 302;
    redirect.headers = vec![("Location".into(), "http://127.0.0.1:9/evil".into())];
    let fake = serve_on(
        l,
        vec![
            ("/releases/latest".into(), ok(json)),
            (
                "/download/v0.2.0/SHA256SUMS".into(),
                ok(format!("{}  Jellybean-0.2.0-x86_64.AppImage\n", sha(&img))),
            ),
            (
                "/download/v0.2.0/Jellybean-0.2.0-x86_64.AppImage".into(),
                redirect,
            ),
        ],
    );
    let src = Source::local(format!("{}/releases/latest", fake.origin)).unwrap();
    let u = Updater::new(
        src,
        Some(s.appimage.clone()),
        s.dir.join("state/jellybean"),
        VERSION_NOW,
        true,
    );
    run(u.check(true));
    run(u.update());
    assert_untouched(&s, &u, "a redirect away from the origin");
    let State::Failed(m) = u.state() else {
        panic!()
    };
    assert!(m.contains("redirect"), "{m}");
}

#[test]
fn cancelling_deletes_the_partial_download() {
    let img = {
        let mut b = good_image();
        b.resize(400_000, 7);
        b
    };
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", l.local_addr().unwrap());
    let json = release(&origin, "v0.2.0", &img, &sha(&img), None, None).to_string();
    let mut slow = ok(img.clone());
    slow.slow = true;
    let fake = serve_on(
        l,
        vec![
            ("/releases/latest".into(), ok(json)),
            (
                "/download/v0.2.0/SHA256SUMS".into(),
                ok(format!("{}  Jellybean-0.2.0-x86_64.AppImage\n", sha(&img))),
            ),
            (
                "/download/v0.2.0/Jellybean-0.2.0-x86_64.AppImage".into(),
                slow,
            ),
        ],
    );
    let dir = temp("cancel");
    let appimage = dir.join("Jellybean.AppImage");
    std::fs::write(&appimage, fake_appimage(true, "true")).unwrap();
    let src = Source::local(format!("{}/releases/latest", fake.origin)).unwrap();
    let u = Updater::new(
        src,
        Some(appimage.clone()),
        dir.join("state/jellybean"),
        VERSION_NOW,
        true,
    );
    crate::test_support::warm_up();
    let ctx = glib::MainContext::new();
    ctx.with_thread_default(|| {
        let u2 = u.clone();
        let handle = ctx.spawn_local(async move { u2.update().await });
        let new = with_suffix(&appimage, ".new");
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while !matches!(u.state(), State::Downloading(d, _) if d > 0)
            && std::time::Instant::now() < until
        {
            ctx.iteration(false);
        }
        assert!(new.exists(), "a partial download is on disk");
        handle.abort();
        drop(handle); // the future, and its partial-file guard, go with the handle
        let until = std::time::Instant::now() + Duration::from_secs(3);
        while new.exists() && std::time::Instant::now() < until {
            ctx.iteration(false);
        }
        assert!(!new.exists(), "cancelling deleted it");
        assert_eq!(
            std::fs::read(&appimage).unwrap(),
            fake_appimage(true, "true")
        );
    })
    .unwrap();
}

#[test]
fn a_swap_needs_the_checked_file_and_stale_files_go_at_start() {
    let dir = temp("swapfile");
    let appimage = dir.join("J.AppImage");
    let new = with_suffix(&appimage, ".new");
    std::fs::write(&appimage, fake_appimage(true, "true")).unwrap();
    let image = good_image();
    std::fs::write(&new, &image).unwrap();
    let checked = run(verify_appimage(
        &new,
        &sha(&image),
        Duration::from_secs(5),
        !binfmt_appimage(),
    ))
    .unwrap();
    // The file changes after the check: the swap refuses.
    std::fs::write(&new, b"changed").unwrap();
    assert!(run(swap(&appimage, &new, &checked, None)).is_err());
    assert_eq!(
        std::fs::read(&appimage).unwrap(),
        fake_appimage(true, "true"),
        "nothing changed"
    );
    assert!(!with_suffix(&appimage, ".previous").exists());
    // At start: a young .new stays, an old one goes.
    assert!(new.exists());
    run(tidy(
        appimage.clone(),
        dir.join("rec"),
        Duration::from_millis(10),
    ));
    assert!(new.exists(), "a young .new stays");
    let f = std::fs::OpenOptions::new().write(true).open(&new).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
    run(tidy(
        appimage.clone(),
        dir.join("rec"),
        Duration::from_millis(10),
    ));
    assert!(!new.exists(), "an old .new goes");
    // .previous stays until the settle time, then goes.
    let previous = with_suffix(&appimage, ".previous");
    std::fs::write(&previous, b"old").unwrap();
    let ctx = glib::MainContext::new();
    crate::test_support::warm_up();
    ctx.with_thread_default(|| {
        let a = appimage.clone();
        let rec = dir.join("rec");
        let h = ctx.spawn_local(async move { tidy(a, rec, Duration::from_millis(600)).await });
        let t = std::time::Instant::now();
        while t.elapsed() < Duration::from_millis(300) {
            ctx.iteration(false);
        }
        assert!(previous.exists(), "kept while the new version settles");
        let t = std::time::Instant::now();
        while previous.exists() && t.elapsed() < Duration::from_secs(5) {
            ctx.iteration(false);
        }
        assert!(!previous.exists(), "gone after the settle time");
        drop(h);
    })
    .unwrap();
}

#[test]
fn the_installers_record_follows_the_swap() {
    let dir = temp("record");
    let rec = dir.join("files.sha256");
    let app = Path::new("/home/u/Applications/Jellybean.AppImage");
    let other = "f".repeat(64);
    let (old, new) = ("a".repeat(64), "b".repeat(64));
    std::fs::write(
        &rec,
        format!("{old}  {}\n{other}  /home/u/.icon\n", app.display()),
    )
    .unwrap();
    assert_eq!(update_record(&rec, app, &old, &new), Ok(true));
    let text = std::fs::read_to_string(&rec).unwrap();
    assert_eq!(
        text,
        format!("{new}  {}\n{other}  /home/u/.icon\n", app.display()),
        "only that line's hash changed"
    );
    // A line with another hash is the user's replacement: stays.
    assert_eq!(update_record(&rec, app, &old, &"c".repeat(64)), Ok(false));
    assert_eq!(std::fs::read_to_string(&rec).unwrap(), text);
    // No record at all is fine.
    assert_eq!(update_record(&dir.join("none"), app, &old, &new), Ok(false));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temp file");
    // A swap cut off before the record was told: the record names .previous's hash.
    let appimage = dir.join("J.AppImage");
    std::fs::write(&appimage, b"new content").unwrap();
    std::fs::write(with_suffix(&appimage, ".previous"), b"old content").unwrap();
    std::fs::write(
        &rec,
        format!("{}  {}\n", sha(b"old content"), appimage.display()),
    )
    .unwrap();
    recover_record(&rec, &appimage);
    assert_eq!(
        std::fs::read_to_string(&rec).unwrap(),
        format!("{}  {}\n", sha(b"new content"), appimage.display())
    );
}

#[test]
fn restart_waits_for_the_process_and_drops_the_appimage_variables() {
    // The program the restart runs: it writes its arguments to a file.
    let dir = temp("restart");
    let program = dir.join("J.AppImage");
    let out = dir.join("out");
    std::fs::write(
        &program,
        format!("#!/bin/sh\necho \"$@\" > {}\n", out.display()),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut child = std::process::Command::new("sleep")
        .arg("1.2")
        .spawn()
        .unwrap();
    restart_after(child.id(), &program, &["--flag".into(), "x y".into()]).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(!out.exists(), "it waits for the process to end");
    child.wait().unwrap();
    for _ in 0..50 {
        if out.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        std::fs::read_to_string(&out).unwrap(),
        "--flag x y\n",
        "the same arguments"
    );
    // The environment it gets.
    let mut cmd = std::process::Command::new("/bin/sh");
    scrub_env(
        &mut cmd,
        Some("/tmp/.mount_x"),
        Some("/tmp/.mount_x/usr/bin:/usr/bin:/tmp/.mount_xy/bin:/bin"),
    );
    let envs: std::collections::HashMap<_, _> = cmd
        .get_envs()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.map(|v| v.to_string_lossy().into_owned()),
            )
        })
        .collect();
    for var in ["APPIMAGE", "APPDIR", "ARGV0", "OWD"] {
        assert_eq!(envs.get(var), Some(&None), "{var} is removed");
    }
    assert_eq!(
        envs["PATH"].as_deref(),
        Some("/usr/bin:/bin"),
        "the mount leaves PATH"
    );
    assert!(
        !envs.contains_key("SteamGameId") && !envs.contains_key("XDG_CURRENT_DESKTOP"),
        "Game Mode's variables are not touched"
    );
}

/// NixOS with `programs.appimage.binfmt` hands every file with the AppImage type 2 marker to
/// `appimage-run`, so `--appimage-version` cannot be answered by the fake there. The check
/// that runs the file is tested on its own (`the_version_check_...`) and by
/// `scripts/manual/self-update.sh`, in a namespace without the handler.
fn binfmt_appimage() -> bool {
    static WORKS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let works = *WORKS.get_or_init(|| {
        // Behaviour, not a list: a handler registered on the host also catches the file in a
        // sandbox that cannot reach the handler (the exec then fails with ENOENT).
        let dir = temp("binfmt-probe");
        let p = dir.join("probe");
        std::fs::write(&p, fake_appimage(true, "true")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::process::Command::new(&p)
            .arg("--appimage-version")
            .status()
            .is_ok_and(|s| s.success())
    });
    if !works {
        eprintln!(
            "note: a file with the AppImage marker does not run here (a binfmt handler), so the run check is skipped"
        );
    }
    !works
}

#[test]
fn the_version_check_needs_status_zero_within_the_limit() {
    let dir = temp("vcheck");
    let check = |program: &str, limit: Duration| {
        let p = dir.join(program);
        std::fs::write(&p, fake_appimage(false, program)).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        run(version_check(&p, limit))
    };
    assert!(check("true", Duration::from_secs(5)).is_ok());
    assert!(
        check("false", Duration::from_secs(5)).is_err(),
        "a failing status"
    );
    let started = std::time::Instant::now();
    assert!(
        check("yes", Duration::from_secs(1)).is_err(),
        "a hang is stopped"
    );
    assert!(started.elapsed() < Duration::from_secs(6));
}

#[test]
fn an_update_waits_while_the_player_is_open_and_then_runs() {
    let image = good_image();
    let s = setup(
        "playing-waits",
        "v0.2.0",
        image.clone(),
        None,
        Some(sha(&image)),
        None,
    );
    let u = updater(&s, true);
    u.run_check.set(!binfmt_appimage());
    crate::test_support::warm_up();
    let ctx = glib::MainContext::new();
    ctx.with_thread_default(|| {
        let until = |ctx: &glib::MainContext, secs: u64, done: &dyn Fn() -> bool| {
            let end = std::time::Instant::now() + Duration::from_secs(secs);
            while !done() && std::time::Instant::now() < end {
                ctx.iteration(false);
            }
        };
        let u2 = u.clone();
        ctx.block_on(async move { u2.check(true).await });
        assert!(matches!(u.state(), State::Available(_)));
        u.set_playing(true);
        let u2 = u.clone();
        let handle = ctx.spawn_local(async move { u2.update().await });
        let end = std::time::Instant::now() + Duration::from_millis(900);
        while std::time::Instant::now() < end {
            ctx.iteration(false);
        }
        assert!(matches!(u.state(), State::Available(_)), "{:?}", u.state());
        assert_eq!(s.fake.requests("/download"), 0, "nothing was fetched");
        assert!(!with_suffix(&s.appimage, ".new").exists());
        u.set_playing(false);
        until(&ctx, 20, &|| matches!(u.state(), State::Ready(_)));
        assert_eq!(u.state(), State::Ready("0.2.0".into()));
        assert_eq!(std::fs::read(&s.appimage).unwrap(), image, "swapped after");
        drop(handle);
    })
    .unwrap();
}

#[test]
fn playback_that_starts_during_a_download_cancels_it_and_it_begins_again_after() {
    let img = {
        let mut b = good_image();
        b.resize(400_000, 7);
        b
    };
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", l.local_addr().unwrap());
    let json = release(&origin, "v0.2.0", &img, &sha(&img), None, None).to_string();
    let mut slow = ok(img.clone());
    slow.slow = true;
    let fake = serve_on(
        l,
        vec![
            ("/releases/latest".into(), ok(json)),
            (
                "/download/v0.2.0/SHA256SUMS".into(),
                ok(format!("{}  Jellybean-0.2.0-x86_64.AppImage\n", sha(&img))),
            ),
            (
                "/download/v0.2.0/Jellybean-0.2.0-x86_64.AppImage".into(),
                slow,
            ),
        ],
    );
    let dir = temp("playing-cancels");
    let appimage = dir.join("Jellybean.AppImage");
    std::fs::write(&appimage, fake_appimage(true, "true")).unwrap();
    let src = Source::local(format!("{}/releases/latest", fake.origin)).unwrap();
    let u = Updater::new(
        src,
        Some(appimage.clone()),
        dir.join("state/jellybean"),
        VERSION_NOW,
        true,
    );
    crate::test_support::warm_up();
    let ctx = glib::MainContext::new();
    ctx.with_thread_default(|| {
        let until = |secs: u64, done: &dyn Fn() -> bool| {
            let end = std::time::Instant::now() + Duration::from_secs(secs);
            while !done() && std::time::Instant::now() < end {
                ctx.iteration(false);
            }
        };
        let u2 = u.clone();
        ctx.block_on(async move { u2.check(true).await });
        let u2 = u.clone();
        let handle = ctx.spawn_local(async move { u2.update().await });
        let new = with_suffix(&appimage, ".new");
        until(
            5,
            &|| matches!(u.state(), State::Downloading(d, _) if d > 0),
        );
        assert!(new.exists(), "a partial download is on disk");
        u.set_playing(true);
        until(5, &|| !new.exists());
        assert!(!new.exists(), "playback deleted the partial download");
        until(2, &|| matches!(u.state(), State::Available(_)));
        assert!(matches!(u.state(), State::Available(_)), "{:?}", u.state());
        assert_eq!(
            std::fs::read(&appimage).unwrap(),
            fake_appimage(true, "true"),
            "the running file is untouched"
        );
        let asked = fake.requests("/download/v0.2.0/Jellybean");
        u.set_playing(false);
        until(5, &|| fake.requests("/download/v0.2.0/Jellybean") > asked);
        assert!(
            fake.requests("/download/v0.2.0/Jellybean") > asked,
            "it started again once the player closed"
        );
        handle.abort();
        drop(handle);
    })
    .unwrap();
}

/// Real network: the libsoup path against GitHub's CDN, cancelled after a few hundred KB.
/// Run with `cargo test real_download -- --ignored --nocapture`.
#[test]
#[ignore]
fn real_download_starts() {
    crate::test_support::warm_up();
    let ctx = glib::MainContext::new();
    ctx.with_thread_default(|| {
        let f = Rc::new(Fetcher::new(Source::real()));
        let rel = ctx
            .block_on(f.newer_release("0.0.1"))
            .expect("release check")
            .expect("a release");
        let dir = temp("real");
        let dest = dir.join("x.new");
        let seen = Rc::new(std::cell::Cell::new(0u64));
        let (s2, f2, img) = (seen.clone(), f.clone(), rel.image.clone());
        let d2 = dest.clone();
        let end = Rc::new(std::cell::RefCell::new(None));
        let e2 = end.clone();
        let h = ctx.spawn_local(async move {
            let r = f2.download(&img, &d2, |d, _| s2.set(d)).await;
            *e2.borrow_mut() = Some(r);
        });
        let until = std::time::Instant::now() + Duration::from_secs(60);
        while seen.get() < 300_000 && end.borrow().is_none() && std::time::Instant::now() < until {
            ctx.iteration(false);
        }
        let got = seen.get();
        if let Some(r) = end.borrow().as_ref() {
            panic!("download ended early: {r:?}");
        }
        h.abort();
        assert!(got >= 300_000, "got {got}");
        eprintln!("real download delivered {got} bytes");
    })
    .unwrap();
}

#[test]
fn a_redirect_reaches_the_next_host_byte_for_byte_and_an_error_names_only_the_host() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", l.local_addr().unwrap());
    // A signed blob URL: encoded `:` `;` `=` and a `+` in the signature that must stay `%2B`.
    let q = "se=2026-12-22T22%3A43%3A45Z&rscd=attachment%3B+filename%3Dj&sig=3sJc%2BTq%3D";
    let redirect = |to: String| Route {
        status: 302,
        headers: vec![("Location".into(), to)],
        body: vec![],
        slow: false,
    };
    let refuse = Route {
        status: 403,
        headers: vec![],
        body: vec![],
        slow: false,
    };
    let fake = serve_on(
        l,
        vec![
            ("/a".into(), redirect(format!("{origin}/blob/x?{q}"))),
            ("/blob".into(), ok("hi")),
            ("/b".into(), redirect(format!("{origin}/denied/x?{q}"))),
            ("/denied".into(), refuse),
        ],
    );
    let o = fake.origin.clone();
    let (good, bad) = run(async {
        let f = Fetcher::new(Source::local(format!("{o}/a")).unwrap());
        let good = f.open(&format!("{o}/a")).await.map(|_| ());
        let bad = f.open(&format!("{o}/b")).await.map(|_| ());
        (good, bad)
    });
    assert!(good.is_ok());
    let log = fake.log.lock().unwrap().clone();
    assert!(
        log.contains(&format!("/blob/x?{q}")),
        "the query arrived changed: {log:?}"
    );
    let e = bad.unwrap_err();
    assert!(e.contains("403") && e.contains("127.0.0.1"), "{e}");
    assert!(!e.contains("sig=") && !e.contains("se="), "{e}");
}

#[test]
fn the_gl_preview_cannot_be_taken_for_an_update() {
    // `GL-20`: the preview is a prerelease tagged vX.Y.Z-gl.N with a Jellybean-GL asset.
    let src = Source::local("http://127.0.0.1:5000/releases/latest".into()).unwrap();
    let mut v = release(
        "http://127.0.0.1:5000",
        "v0.7.2-gl.1",
        b"img",
        &sha(b"img"),
        None,
        None,
    );
    assert!(parse_release(&v, &src).is_err(), "the tag is not vX.Y.Z");
    v["prerelease"] = json!(true);
    assert_eq!(
        parse_release(&v, &src),
        Ok(None),
        "a prerelease is never an update"
    );
    let mut w = release(
        "http://127.0.0.1:5000",
        "v0.7.3",
        b"img",
        &sha(b"img"),
        None,
        None,
    );
    w["assets"][0]["name"] = json!("Jellybean-GL-0.7.3-x86_64.AppImage");
    assert!(
        parse_release(&w, &src).is_err(),
        "the asset is not Jellybean-<version>-x86_64.AppImage"
    );
}
