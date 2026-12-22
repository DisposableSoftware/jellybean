//! Jellybean updates its own AppImage (`UPD-1` to `UPD-9`): check GitHub for a newer
//! release, download and verify it, swap it in with one rename, keep the old copy for a
//! few seconds, update the installer's record and restart. See `spec/update.md`.

use gtk::{gio, glib, prelude::*};
use serde_json::Value;
use soup::prelude::*;
use std::cell::RefCell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

pub const REPO: &str = "DisposableSoftware/jellybean";
const MAX_IMAGE: u64 = 1 << 30;
const MAX_SUMS: u64 = 1 << 20;
const SLACK: u64 = 16 << 20;
const HOUR: u64 = 3600;

// ---- versions (UPD-2) --------------------------------------------------------------

/// `1.2.3` or `v1.2.3` as numbers; anything else (a prerelease suffix, two parts) is `None`.
pub fn parse_version(s: &str) -> Option<Vec<u64>> {
    let parts: Vec<_> = s.strip_prefix('v').unwrap_or(s).split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    parts
        .iter()
        .map(|p| {
            if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) {
                p.parse().ok()
            } else {
                None
            }
        })
        .collect()
}

/// `0.10.0` is newer than `0.9.0`; never a downgrade, never an unparsable version.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

// ---- where releases come from ------------------------------------------------------

/// The `releases/latest` URL and the one origin the test hook allows (`UPD-4`).
#[derive(Clone, Debug)]
pub struct Source {
    api: String,
    local: Option<String>,
}

impl Source {
    /// GitHub, unless `JELLYBEAN_RELEASES_URL` is a plain `http://127.0.0.1:<port>/` URL.
    pub fn real() -> Self {
        match std::env::var("JELLYBEAN_RELEASES_URL")
            .ok()
            .and_then(Self::local)
        {
            Some(s) => s,
            None => Self {
                api: format!("https://api.github.com/repos/{REPO}/releases/latest"),
                local: None,
            },
        }
    }

    pub fn local(url: String) -> Option<Self> {
        let rest = url.strip_prefix("http://127.0.0.1:")?;
        let (port, _) = rest.split_once('/')?;
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let origin = format!("http://127.0.0.1:{port}");
        Some(Self {
            api: url,
            local: Some(origin),
        })
    }

    fn asset_url_ok(&self, tag: &str, name: &str, url: &str) -> bool {
        match &self.local {
            Some(origin) => url
                .strip_prefix(origin.as_str())
                .is_some_and(|r| r.starts_with('/')),
            None => url == format!("https://github.com/{REPO}/releases/download/{tag}/{name}"),
        }
    }

    /// A redirect may go to GitHub's own hosts over https (or the test origin).
    fn hop_ok(&self, uri: &glib::Uri) -> bool {
        if let Some(origin) = &self.local {
            return uri.to_str().starts_with(&format!("{origin}/"));
        }
        let host = uri.host().map(|h| h.to_string()).unwrap_or_default();
        uri.scheme() == "https"
            && uri.userinfo().is_none()
            && (host == "github.com"
                || host == "api.github.com"
                || host.ends_with(".githubusercontent.com"))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub digest: Option<String>,
}

/// What a release gives the app: no name and no notes (`UPD-9`).
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub tag: String,
    pub version: String,
    pub image: Asset,
    pub sums: Asset,
}

/// Reads a `releases/latest` answer strictly (`UPD-4`). `Ok(None)` is a draft or a
/// prerelease; `Err` is a release that is malformed or points somewhere it must not.
pub fn parse_release(v: &Value, src: &Source) -> Result<Option<Release>, String> {
    if v["draft"].as_bool().unwrap_or(false) || v["prerelease"].as_bool().unwrap_or(false) {
        return Ok(None);
    }
    let tag = v["tag_name"].as_str().ok_or("no tag")?;
    parse_version(tag)
        .filter(|_| tag.starts_with('v'))
        .ok_or("the tag is not vX.Y.Z")?;
    let version = &tag[1..];
    let image_name = format!("Jellybean-{version}-x86_64.AppImage");
    let assets = v["assets"].as_array().ok_or("no assets")?;
    let find = |name: &str, max: u64| -> Result<Asset, String> {
        let mut hits = assets.iter().filter(|a| a["name"].as_str() == Some(name));
        let a = hits.next().ok_or(format!("the release has no {name}"))?;
        if hits.next().is_some() {
            return Err(format!("the release lists {name} twice"));
        }
        let url = a["browser_download_url"]
            .as_str()
            .ok_or("an asset has no URL")?;
        if !src.asset_url_ok(tag, name, url) {
            return Err(format!("{name} is not at the release's own address"));
        }
        let size = a["size"]
            .as_u64()
            .filter(|s| *s > 0 && *s <= max)
            .ok_or(format!("{name} has a bad size"))?;
        let digest = match a["digest"].as_str() {
            None => None,
            Some(d) => Some(
                d.strip_prefix("sha256:")
                    .filter(|h| is_sha256(h))
                    .ok_or("a digest is not sha256:<64 hex>")?
                    .to_owned(),
            ),
        };
        Ok(Asset {
            name: name.to_owned(),
            url: url.to_owned(),
            size,
            digest,
        })
    };
    Ok(Some(Release {
        tag: tag.to_owned(),
        version: version.to_owned(),
        image: find(&image_name, MAX_IMAGE)?,
        sums: find("SHA256SUMS", MAX_SUMS)?,
    }))
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The hash on the line of `SHA256SUMS` that names `name`.
pub fn sums_line(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (hash, file) = l.split_once(' ')?;
        let file = file.strip_prefix(' ').or_else(|| file.strip_prefix('*'))?;
        (file == name && is_sha256(hash)).then(|| hash.to_owned())
    })
}

// ---- support (UPD-1) ---------------------------------------------------------------

/// The AppImage this process runs from, as the environment names it: `APPIMAGE` (a FUSE
/// mount), or under extract-and-run, where the runtime sets only `APPDIR` and `ARGV0`, an
/// absolute `ARGV0`.
pub fn running_appimage() -> Option<PathBuf> {
    let env = |k: &str| std::env::var_os(k);
    let named = env("APPIMAGE").or_else(|| env("APPDIR").and_then(|_| env("ARGV0")))?;
    supported(Some(named.as_os_str()))
}

/// The AppImage this process runs from, when it can be replaced: an absolute path to a
/// regular file the user can write, in a folder the user can write.
pub fn supported(appimage: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let p = PathBuf::from(appimage?);
    if !p.is_absolute() || !p.is_file() || !writable(&p) {
        return None;
    }
    let dir = p.parent()?;
    let probe = dir.join(format!(".jellybean-write-test-{}", std::process::id()));
    std::fs::File::create(&probe).ok()?;
    let _ = std::fs::remove_file(&probe);
    Some(p)
}

/// Whether the user may write the file, by its permissions: opening a running executable for
/// writing fails with "text file busy", and the AppImage is running.
fn writable(p: &Path) -> bool {
    gio::File::for_path(p)
        .query_info(
            "access::can-write",
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .is_ok_and(|i| i.boolean("access::can-write"))
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s: OsString = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

// ---- fetching (UPD-4) --------------------------------------------------------------

/// The host a message went to, for errors: never the path or the signed query.
fn host_of(msg: &soup::Message) -> String {
    msg.uri()
        .and_then(|u| u.host())
        .map_or_else(|| "an unknown host".into(), |h| h.to_string())
}

pub struct Fetcher {
    session: soup::Session,
    src: Source,
}

impl Fetcher {
    pub fn new(src: Source) -> Self {
        let session = soup::Session::new();
        session.set_timeout(30);
        session.set_idle_timeout(30);
        session.set_user_agent(&format!("Jellybean/{}", env!("CARGO_PKG_VERSION")));
        Self { session, src }
    }

    /// GET with redirects followed by hand, each hop checked before it is requested.
    async fn open(&self, url: &str) -> Result<(soup::Message, gio::InputStream), String> {
        let mut url = url.to_owned();
        for _ in 0..6 {
            let msg = soup::Message::new("GET", &url).map_err(|_| "a bad URL")?;
            msg.set_flags(soup::MessageFlags::NO_REDIRECT);
            if let Some(h) = msg.request_headers() {
                h.append(
                    "Accept",
                    "application/vnd.github+json, application/octet-stream",
                );
            }
            let stream = self
                .session
                .send_future(&msg, glib::Priority::DEFAULT)
                .await
                .map_err(|e| format!("{} (from {})", e.message(), host_of(&msg)))?;
            match msg.status_code() {
                200 => return Ok((msg, stream)),
                301 | 302 | 303 | 307 | 308 => {
                    let location = msg
                        .response_headers()
                        .and_then(|h| h.one("Location"))
                        .ok_or("a redirect without a location")?;
                    let base = msg.uri().ok_or("no URI")?;
                    // ENCODED keeps the signed query as GitHub sent it: decoding and re-encoding turns `%2B` into `+`.
                    let next = glib::Uri::parse_relative(&base, &location, glib::UriFlags::ENCODED)
                        .map_err(|e| e.message().to_string())?;
                    if !self.src.hop_ok(&next) {
                        return Err("refused a redirect away from GitHub".into());
                    }
                    url = next.to_str().to_string();
                }
                code => {
                    return Err(format!(
                        "the server answered {code} (from {})",
                        host_of(&msg)
                    ));
                }
            }
        }
        Err("too many redirects".into())
    }

    async fn text(&self, url: &str, limit: u64) -> Result<String, String> {
        let (_, stream) = self.open(url).await?;
        let mut out = Vec::new();
        loop {
            let b = stream
                .read_bytes_future(16384, glib::Priority::DEFAULT)
                .await
                .map_err(|e| e.message().to_string())?;
            if b.is_empty() {
                break;
            }
            out.extend_from_slice(&b);
            if out.len() as u64 > limit {
                return Err("an answer that is too large".into());
            }
        }
        String::from_utf8(out).map_err(|_| "an answer that is not text".into())
    }

    /// The newest stable release, if it is newer than `current` (`UPD-2`).
    pub async fn newer_release(&self, current: &str) -> Result<Option<Release>, String> {
        let text = self.text(&self.src.api, 1 << 20).await?;
        let v: Value = serde_json::from_str(&text).map_err(|_| "an answer that is not JSON")?;
        Ok(parse_release(&v, &self.src)?.filter(|r| is_newer(&r.version, current)))
    }

    pub async fn sums(&self, release: &Release) -> Result<String, String> {
        self.text(&release.sums.url, MAX_SUMS).await
    }

    /// Streams the AppImage to `dest`, hashing as it goes; returns its SHA-256.
    /// Dropping the future cancels it and deletes the partial file.
    pub async fn download(
        &self,
        asset: &Asset,
        dest: &Path,
        progress: impl Fn(u64, u64),
    ) -> Result<String, String> {
        let (msg, stream) = self.open(&asset.url).await?;
        let announced = msg.response_headers().map_or(0, |h| h.content_length());
        if announced > 0 && announced as u64 != asset.size {
            return Err("the download's size is not the release's".into());
        }
        let mut guard = Partial(Some(dest.to_owned()));
        let file = gio::File::for_path(dest);
        let out = file
            .create_future(gio::FileCreateFlags::PRIVATE, glib::Priority::DEFAULT)
            .await
            .map_err(|e| e.message().to_string())?;
        let mut sum = glib::Checksum::new(glib::ChecksumType::Sha256).ok_or("no SHA-256")?;
        let mut done = 0u64;
        loop {
            let bytes = stream
                .read_bytes_future(65536, glib::Priority::DEFAULT)
                .await
                .map_err(|e| e.message().to_string())?;
            if bytes.is_empty() {
                break;
            }
            done += bytes.len() as u64;
            if done > asset.size {
                return Err("the download is larger than the release says".into());
            }
            sum.update(&bytes);
            match out.write_all_future(bytes, glib::Priority::DEFAULT).await {
                Ok((_, _, None)) => {}
                Ok((_, _, Some(e))) | Err((_, e)) => return Err(e.message().to_string()),
            }
            progress(done, asset.size);
        }
        out.close_future(glib::Priority::DEFAULT)
            .await
            .map_err(|e| e.message().to_string())?;
        if done != asset.size {
            return Err("the download is smaller than the release says".into());
        }
        guard.0 = None;
        Ok(sum.string().ok_or("no hash")?.to_string())
    }
}

/// Deletes a partial download unless it finished.
struct Partial(Option<PathBuf>);

impl Drop for Partial {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// The hash must match the line of `SHA256SUMS` and the API digest when there is one.
pub fn hashes_agree(got: &str, sums: &str, name: &str, digest: Option<&str>) -> Result<(), String> {
    let want = sums_line(sums, name).ok_or("SHA256SUMS has no line for the AppImage")?;
    if got != want {
        return Err("the download does not match SHA256SUMS".into());
    }
    if let Some(d) = digest
        && got != d
    {
        return Err("the download does not match the release's digest".into());
    }
    Ok(())
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut sum = glib::Checksum::new(glib::ChecksumType::Sha256).expect("SHA-256");
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sum.update(&buf[..n]);
    }
    Ok(sum.string().expect("hash").to_string())
}

/// Free space in the folder of `path`, or `None` when it cannot be read.
pub async fn free_space(dir: &Path) -> Option<u64> {
    let info = gio::File::for_path(dir)
        .query_filesystem_info_future("filesystem::free", glib::Priority::DEFAULT)
        .await
        .ok()?;
    Some(info.attribute_uint64("filesystem::free"))
}

// ---- checking the download (UPD-5) -------------------------------------------------

/// What was checked, so the swap can tell it is still the same file (`UPD-6`).
#[derive(Clone, Debug, PartialEq)]
pub struct Checked {
    pub hash: String,
    len: u64,
    mtime: SystemTime,
}

/// An AppImage that starts: ELF, type 2 magic, executable, and `--appimage-version` ends
/// with status 0 within `limit`.
pub async fn verify_appimage(
    path: &Path,
    hash: &str,
    limit: Duration,
    run: bool,
) -> Result<Checked, String> {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    let bad = |why: &str| format!("the download is not a working AppImage ({why})");
    let mut head = [0u8; 16];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .map_err(|_| bad("it is too short"))?;
    if &head[..4] != b"\x7fELF" {
        return Err(bad("not an ELF file"));
    }
    if &head[8..11] != b"AI\x02" {
        return Err(bad("no AppImage type 2 marker"));
    }
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.permissions().mode() & 0o100 == 0 {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    if run {
        version_check(path, limit).await?;
    }
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    Ok(Checked {
        hash: hash.to_owned(),
        len: meta.len(),
        mtime: meta.modified().map_err(|e| e.to_string())?,
    })
}

/// `path --appimage-version` ends with status 0 within `limit`. The AppImage runtime answers
/// it alone, before it mounts anything.
pub async fn version_check(path: &Path, limit: Duration) -> Result<(), String> {
    let bad = |why: &str| format!("the download is not a working AppImage ({why})");
    let proc = gio::Subprocess::newv(
        &[path.as_os_str(), std::ffi::OsStr::new("--appimage-version")],
        gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE,
    )
    .map_err(|e| bad(e.message()))?;
    match glib::future_with_timeout(limit, proc.wait_future()).await {
        Err(_) => {
            proc.force_exit();
            Err(bad("it did not answer --appimage-version in time"))
        }
        Ok(Err(e)) => Err(bad(e.message())),
        Ok(Ok(_)) if !proc.is_successful() => Err(bad("--appimage-version failed")),
        Ok(Ok(_)) => Ok(()),
    }
}

// ---- the swap (UPD-6, UPD-7) -------------------------------------------------------

fn sync_path(p: &Path) {
    if let Ok(f) = std::fs::File::open(p) {
        let _ = f.sync_all();
    }
}

/// `new` replaces `appimage` with one rename, after the old file is copied to
/// `.previous` and the record is told. Refuses a `.new` that is not the checked file.
pub async fn swap(
    appimage: &Path,
    new: &Path,
    checked: &Checked,
    record: Option<&Path>,
) -> Result<(), String> {
    let meta = std::fs::metadata(new).map_err(|e| e.to_string())?;
    if meta.len() != checked.len || meta.modified().ok() != Some(checked.mtime) {
        return Err("the downloaded file changed after it was checked".into());
    }
    let previous = with_suffix(appimage, ".previous");
    let old_hash = {
        let p = appimage.to_owned();
        gio::spawn_blocking(move || sha256_file(&p))
            .await
            .map_err(|_| "hashing failed")?
            .map_err(|e| e.to_string())?
    };
    let (copy, _progress) = gio::File::for_path(appimage).copy_future(
        &gio::File::for_path(&previous),
        gio::FileCopyFlags::OVERWRITE | gio::FileCopyFlags::ALL_METADATA,
        glib::Priority::DEFAULT,
    );
    if let Err(e) = copy.await {
        let _ = std::fs::remove_file(&previous);
        return Err(format!("could not keep the old version: {}", e.message()));
    }
    sync_path(&previous);
    sync_path(new);
    std::fs::rename(new, appimage).map_err(|e| e.to_string())?;
    if let Some(dir) = appimage.parent() {
        sync_path(dir);
    }
    if let Some(rec) = record
        && let Err(e) = update_record(rec, appimage, &old_hash, &checked.hash)
    {
        glib::g_warning!("jellybean", "the installer's record was not updated: {e}");
    }
    Ok(())
}

/// Puts `new` on the record's line for `appimage` while it holds `old` (`UPD-7`); a line
/// with another hash is the user's replacement and stays.
pub fn update_record(record: &Path, appimage: &Path, old: &str, new: &str) -> Result<bool, String> {
    let text = match std::fs::read_to_string(record) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.to_string()),
    };
    let target = appimage.to_string_lossy();
    let mut changed = false;
    let out: String = text
        .lines()
        .map(|l| match l.split_once("  ") {
            Some((hash, path)) if path == target && hash == old => {
                changed = true;
                format!("{new}  {path}\n")
            }
            _ => format!("{l}\n"),
        })
        .collect();
    if changed {
        let tmp = with_suffix(record, ".jellybean-self-update");
        std::fs::write(&tmp, out).map_err(|e| e.to_string())?;
        sync_path(&tmp);
        std::fs::rename(&tmp, record).map_err(|e| e.to_string())?;
    }
    Ok(changed)
}

/// A swap cut off before the record was told: the record still names the old hash, which
/// is `.previous`'s. Put the current file's hash there.
pub fn recover_record(record: &Path, appimage: &Path) {
    let previous = with_suffix(appimage, ".previous");
    if !previous.exists() || !record.exists() {
        return;
    }
    if let (Ok(old), Ok(now)) = (sha256_file(&previous), sha256_file(appimage)) {
        let _ = update_record(record, appimage, &old, &now);
    }
}

/// At start: delete a stale download (`.new` older than ten minutes), finish a cut-off
/// record update, and delete `.previous` once the new version has run `settle`.
pub async fn tidy(appimage: PathBuf, record: PathBuf, settle: Duration) {
    let new = with_suffix(&appimage, ".new");
    if let Ok(m) = std::fs::metadata(&new)
        && m.modified()
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(600))
    {
        let _ = std::fs::remove_file(&new);
    }
    let previous = with_suffix(&appimage, ".previous");
    if previous.exists() {
        let (a, r) = (appimage.clone(), record.clone());
        let _ = gio::spawn_blocking(move || recover_record(&r, &a)).await;
        glib::timeout_future(settle).await;
        let _ = std::fs::remove_file(&previous);
    }
}

// ---- restarting (UPD-8) ------------------------------------------------------------

/// Starts `appimage` again once this process has ended: a detached `/bin/sh` waits for it,
/// with the old process's AppImage variables removed and the rest of the environment kept.
pub fn restart(appimage: &Path, args: &[OsString]) -> Result<(), String> {
    restart_after(std::process::id(), appimage, args)
}

fn restart_after(pid: u32, appimage: &Path, args: &[OsString]) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let mut cmd = std::process::Command::new("/bin/sh");
    cmd.arg("-c")
        .arg("while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; shift; exec \"$@\"")
        .arg("sh")
        .arg(pid.to_string())
        .arg(appimage)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0);
    scrub_env(
        &mut cmd,
        std::env::var("APPDIR").ok().as_deref(),
        std::env::var("PATH").ok().as_deref(),
    );
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Removes the old process's AppImage variables and its mount from `PATH`; the rest of the
/// environment (Game Mode's variables among it) stays.
fn scrub_env(cmd: &mut std::process::Command, appdir: Option<&str>, path: Option<&str>) {
    for var in ["APPIMAGE", "APPDIR", "ARGV0", "OWD"] {
        cmd.env_remove(var);
    }
    if let (Some(mount), Some(path)) = (appdir, path) {
        let kept: Vec<_> = path.split(':').filter(|p| !p.starts_with(mount)).collect();
        cmd.env("PATH", kept.join(":"));
    }
}

/// How often a waiting update looks at whether the player is still open.
const PLAYING_POLL: Duration = Duration::from_millis(200);

// ---- the state the screens show (UPD-3) --------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Unsupported,
    UpToDate,
    Checking,
    Available(String),
    Downloading(u64, u64),
    Verifying,
    Ready(String),
    Failed(String),
}

type Listener = Box<dyn Fn(&State) -> bool>;

/// The update logic with its state and listeners; the screens subscribe.
pub struct Updater {
    state: RefCell<State>,
    listeners: RefCell<Vec<Listener>>,
    fetcher: Fetcher,
    appimage: Option<PathBuf>,
    state_dir: PathBuf,
    current: String,
    check_at_start: bool,
    verify_limit: std::cell::Cell<Duration>,
    run_check: std::cell::Cell<bool>,
    playing: std::cell::Cell<bool>,
}

impl Updater {
    pub fn new(
        src: Source,
        appimage: Option<PathBuf>,
        state_dir: PathBuf,
        current: &str,
        check_at_start: bool,
    ) -> Rc<Self> {
        let state = if appimage.is_some() {
            State::UpToDate
        } else {
            State::Unsupported
        };
        Rc::new(Self {
            state: RefCell::new(state),
            listeners: RefCell::default(),
            fetcher: Fetcher::new(src),
            appimage,
            state_dir,
            current: current.to_owned(),
            check_at_start,
            verify_limit: std::cell::Cell::new(Duration::from_secs(10)),
            run_check: std::cell::Cell::new(true),
            playing: std::cell::Cell::new(false),
        })
    }

    pub fn state(&self) -> State {
        self.state.borrow().clone()
    }

    pub fn current(&self) -> &str {
        &self.current
    }

    /// Calls `f` now and on every change, until it returns `false`.
    pub fn subscribe(&self, f: impl Fn(&State) -> bool + 'static) {
        if f(&self.state()) {
            self.listeners.borrow_mut().push(Box::new(f));
        }
    }

    pub(crate) fn set(&self, s: State) {
        *self.state.borrow_mut() = s.clone();
        self.listeners.borrow_mut().retain(|f| f(&s));
    }

    fn stamp_path(&self) -> PathBuf {
        self.state_dir.join("self-update.ini")
    }

    fn read_stamp(&self) -> (u64, Option<String>) {
        let kf = glib::KeyFile::new();
        if kf
            .load_from_file(self.stamp_path(), glib::KeyFileFlags::NONE)
            .is_err()
        {
            return (0, None);
        }
        let at = kf.uint64("jellybean", "last_check").unwrap_or(0);
        let latest = kf
            .string("jellybean", "latest")
            .ok()
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty());
        (at, latest)
    }

    fn write_stamp(&self, latest: Option<&str>) {
        let kf = glib::KeyFile::new();
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        kf.set_uint64("jellybean", "last_check", now);
        kf.set_string("jellybean", "latest", latest.unwrap_or(""));
        let _ = std::fs::create_dir_all(&self.state_dir);
        let _ = kf.save_to_file(self.stamp_path());
    }

    /// The check at start (`manual` false: at most once an hour, and not when switched
    /// off) or from `Check again` (`manual` true: always).
    pub async fn check(&self, manual: bool) {
        if self.appimage.is_none()
            || !matches!(
                self.state(),
                State::UpToDate | State::Failed(_) | State::Available(_)
            )
        {
            return;
        }
        if !manual {
            if !self.check_at_start {
                return;
            }
            let (at, latest) = self.read_stamp();
            let now = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            if now.saturating_sub(at) < HOUR {
                if let Some(v) = latest.filter(|v| is_newer(v, &self.current)) {
                    self.set(State::Available(v));
                }
                return;
            }
        }
        self.set(State::Checking);
        match self.fetcher.newer_release(&self.current).await {
            Ok(Some(r)) => {
                self.write_stamp(Some(&r.version));
                self.set(State::Available(r.version));
            }
            Ok(None) => {
                self.write_stamp(None);
                self.set(State::UpToDate);
            }
            Err(_) => self.set(State::UpToDate),
        }
    }

    fn fail(&self, why: String) {
        if let Some(p) = &self.appimage {
            let _ = std::fs::remove_file(with_suffix(p, ".new"));
        }
        self.set(State::Failed(format!("Could not update Jellybean: {why}")));
    }

    /// The player is open or closed (`UPD-10`): while it is, nothing downloads and nothing is
    /// swapped in.
    pub fn set_playing(&self, playing: bool) {
        self.playing.set(playing);
    }

    async fn while_playing(&self) {
        while self.playing.get() {
            glib::timeout_future(PLAYING_POLL).await;
        }
    }

    async fn until_playing(&self) {
        while !self.playing.get() {
            glib::timeout_future(PLAYING_POLL).await;
        }
    }

    /// Download, check and swap in the newest release. Drop or abort to cancel. While
    /// the player is open it waits, and a download under way when playback starts is
    /// deleted and begun again after (`UPD-10`).
    pub async fn update(self: &Rc<Self>) {
        let Some(appimage) = self.appimage.clone() else {
            return;
        };
        let before = self.state();
        loop {
            self.while_playing().await;
            self.set(State::Downloading(0, 0));
            let got = {
                let mut work = Box::pin(self.fetch_and_check(&appimage));
                let mut stop = Box::pin(self.until_playing());
                std::future::poll_fn(|cx| {
                    if let std::task::Poll::Ready(r) = work.as_mut().poll(cx) {
                        return std::task::Poll::Ready(Some(r));
                    }
                    if stop.as_mut().poll(cx).is_ready() {
                        return std::task::Poll::Ready(None);
                    }
                    std::task::Poll::Pending
                })
                .await
            };
            match got {
                None => {
                    let _ = std::fs::remove_file(with_suffix(&appimage, ".new"));
                    self.set(before.clone());
                }
                Some(Err(why)) => return self.fail(why),
                Some(Ok((version, checked))) => {
                    self.while_playing().await;
                    let record = self.record_path();
                    let new = with_suffix(&appimage, ".new");
                    match swap(&appimage, &new, &checked, Some(&record)).await {
                        Ok(()) => self.set(State::Ready(version)),
                        Err(why) => self.fail(why),
                    }
                    return;
                }
            }
        }
    }

    async fn fetch_and_check(
        self: &Rc<Self>,
        appimage: &Path,
    ) -> Result<(String, Checked), String> {
        let release = self
            .fetcher
            .newer_release(&self.current)
            .await?
            .ok_or("there is no newer release")?;
        let dir = appimage.parent().ok_or("no folder")?;
        let need = release.image.size * 2 + SLACK;
        if let Some(free) = free_space(dir).await
            && free < need
        {
            return Err(format!(
                "the folder has {} MB free and the update needs {} MB",
                free >> 20,
                need >> 20
            ));
        }
        let new = with_suffix(appimage, ".new");
        let _ = std::fs::remove_file(&new);
        let sums = self.fetcher.sums(&release).await?;
        let me = self.clone();
        let hash = self
            .fetcher
            .download(&release.image, &new, move |done, total| {
                me.set(State::Downloading(done, total))
            })
            .await?;
        hashes_agree(
            &hash,
            &sums,
            &release.image.name,
            release.image.digest.as_deref(),
        )?;
        self.set(State::Verifying);
        let checked =
            verify_appimage(&new, &hash, self.verify_limit.get(), self.run_check.get()).await?;
        Ok((release.version, checked))
    }

    fn record_path(&self) -> PathBuf {
        self.state_dir
            .parent()
            .map(|p| p.join("jellybean-installer").join("files.sha256"))
            .unwrap_or_default()
    }

    /// `Restart now` (`UPD-8`): the caller quits the app when this returns `Ok`.
    pub fn restart(&self) -> Result<(), String> {
        let appimage = self.appimage.as_ref().ok_or("not an AppImage")?;
        let args: Vec<OsString> = std::env::args_os().skip(1).collect();
        restart(appimage, &args)
    }

    /// Housekeeping at start (`UPD-6`): stale files, a cut-off record, `.previous`.
    pub async fn tidy(&self) {
        if let Some(a) = self.appimage.clone() {
            tidy(a, self.record_path(), Duration::from_secs(10)).await;
        }
    }
}

#[cfg(test)]
mod tests;
