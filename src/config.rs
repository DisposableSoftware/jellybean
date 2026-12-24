use gtk::glib;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const CONFIG_EXAMPLE: &str = include_str!("../data/config.example.ini");
const KEYBINDINGS_EXAMPLE: &str = include_str!("../data/keybindings.example.ini");

/// `$XDG_CONFIG_HOME/jellybean`.
pub fn dir() -> PathBuf {
    glib::user_config_dir().join("jellybean")
}

/// `[window] fullscreen`: `auto` follows Game Mode (`WIN-7`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fullscreen {
    Auto,
    Always,
    Never,
}

/// `[playback] subtitles` (`CONF-13`, `PLAY-12`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SubtitleMode {
    Off,
    Auto,
    Always,
}

impl SubtitleMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Auto => "auto",
            Self::Always => "always",
        }
    }
}

pub struct Config {
    /// Default window size in logical px.
    pub width: i32,
    pub height: i32,
    /// `[updates] check`: look for a newer release at start (`CONF-8`).
    pub check_updates: bool,
    /// `[window] fullscreen` (`CONF-9`, `WIN-7`).
    pub fullscreen: Fullscreen,
    /// `[playback] max_bitrate` in Mbps, 0 for no limit (`CONF-10`, `STRM-6`).
    pub max_bitrate_mbps: u32,
    /// `[playback] audio_language`, empty for the server's choice (`CONF-11`).
    pub audio_language: String,
    /// `[playback] subtitle_language`, empty for none preferred (`CONF-12`).
    pub subtitle_language: String,
    /// `[playback] subtitles` (`CONF-13`).
    pub subtitles: SubtitleMode,
    /// `[appearance] animations` (`CONF-14`, `GL-90`).
    pub animations: bool,
    /// Overrides from `keybindings.ini`; see `keys::BINDINGS` for names and defaults.
    pub keybindings: HashMap<String, Vec<String>>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            fullscreen: Fullscreen::Auto,
            check_updates: true,
            max_bitrate_mbps: 0,
            audio_language: String::new(),
            subtitle_language: String::new(),
            subtitles: SubtitleMode::Auto,
            animations: true,
            keybindings: HashMap::new(),
        }
    }
}

pub fn get() -> &'static Config {
    static CONFIG: OnceLock<Config> = OnceLock::new();
    CONFIG.get_or_init(|| Config::load_from(&dir()))
}

impl Config {
    /// Reads `config.ini` and `keybindings.ini`, first creating whichever is missing
    /// (`CONF-3`); missing keys fall back to defaults.
    fn load_from(dir: &Path) -> Self {
        create_missing(dir);
        let mut cfg = read(&dir.join("config.ini"))
            .map(|kf| Self::from_keyfile(&kf))
            .unwrap_or_default();
        if let Some(kf) = read(&dir.join("keybindings.ini")) {
            cfg.keybindings = bindings(&kf);
        }
        cfg
    }

    fn from_keyfile(kf: &glib::KeyFile) -> Self {
        let mut cfg = Self::default();
        if let Ok(v) = kf.integer("window", "width") {
            cfg.width = v.clamp(300, 8192);
        }
        if let Ok(v) = kf.integer("window", "height") {
            cfg.height = v.clamp(200, 8192);
        }
        if let Ok(v) = kf.string("window", "fullscreen") {
            cfg.fullscreen = match v.as_str() {
                "auto" => Fullscreen::Auto,
                "true" => Fullscreen::Always,
                "false" => Fullscreen::Never,
                other => {
                    glib::g_warning!(
                        "jellybean",
                        "config.ini: unknown fullscreen '{other}', using auto"
                    );
                    Fullscreen::Auto
                }
            };
        }
        if let Ok(v) = kf.boolean("updates", "check") {
            cfg.check_updates = v;
        }
        if let Ok(v) = kf.string("playback", "max_bitrate") {
            cfg.max_bitrate_mbps = parse_max_bitrate(&v);
        }
        if let Ok(v) = kf.string("playback", "audio_language") {
            cfg.audio_language = parse_language(&v);
        }
        if let Ok(v) = kf.string("playback", "subtitle_language") {
            cfg.subtitle_language = parse_language(&v);
        }
        if let Ok(v) = kf.string("playback", "subtitles") {
            cfg.subtitles = match v.trim() {
                "off" => SubtitleMode::Off,
                "auto" => SubtitleMode::Auto,
                "always" => SubtitleMode::Always,
                other => {
                    glib::g_warning!(
                        "jellybean",
                        "config.ini: unknown subtitles '{other}', using auto"
                    );
                    SubtitleMode::Auto
                }
            };
        }
        if let Ok(v) = kf.string("appearance", "animations") {
            cfg.animations = match v.trim() {
                "on" => true,
                "off" => false,
                other => {
                    glib::g_warning!(
                        "jellybean",
                        "config.ini: unknown animations '{other}', using on"
                    );
                    true
                }
            };
        }
        cfg
    }
}

/// `[playback] max_bitrate`: whole Mbps from 0 to 1000; anything else is warned about and
/// means no limit (`STRM-6`).
pub fn parse_max_bitrate(v: &str) -> u32 {
    match v.trim().parse::<f64>() {
        Ok(n) if n >= 0.0 => n.min(1000.0) as u32,
        _ => {
            glib::g_warning!(
                "jellybean",
                "config.ini: max_bitrate '{v}' is not a number of Mbps, using 0"
            );
            0
        }
    }
}

/// `[playback] audio_language` and `subtitle_language`: a language code, or `server` (or
/// nothing) for the server's choice, which is the empty string here.
pub fn parse_language(v: &str) -> String {
    let v = v.trim();
    if v.eq_ignore_ascii_case("server") {
        String::new()
    } else {
        v.to_owned()
    }
}

/// Why `config.ini` can't be written (`SET-6`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Blocked {
    Symlink,
    ReadOnly,
}

impl Blocked {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Symlink => {
                "config.ini is managed elsewhere (a link), so settings here are read-only"
            }
            Self::ReadOnly => "config.ini is read-only, so settings here are read-only",
        }
    }
}

/// Whether `config.ini` in `dir` may be written. A symlink, dangling or not, never may be
/// (`CONF-3`).
pub fn writable(dir: &Path) -> Result<(), Blocked> {
    let path = dir.join("config.ini");
    match path.symlink_metadata() {
        Ok(m) if m.file_type().is_symlink() => Err(Blocked::Symlink),
        Ok(m) if m.permissions().readonly() => Err(Blocked::ReadOnly),
        _ => Ok(()),
    }
}

/// `text` with `[section] key = value` set and every other byte kept (`SET-6`): an active
/// line of the key is replaced, else its commented-out default, else the key is added to
/// the end of its section, else the section to the end of the text.
pub fn set_value(text: &str, section: &str, key: &str, value: &str) -> String {
    let new_line = format!("{key} = {value}");
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let (mut in_section, mut header, mut last) = (false, None, None);
    let (mut active, mut commented) = (None, None);
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            in_section = &t[1..t.len() - 1] == section;
            if in_section && header.is_none() {
                header = Some(i);
                last = Some(i);
            }
            continue;
        }
        if !in_section {
            continue;
        }
        if !t.is_empty() {
            last = Some(i);
        }
        let assigns = |s: &str| {
            s.strip_prefix(key)
                .is_some_and(|rest| rest.trim_start().starts_with('='))
        };
        if assigns(t) {
            active.get_or_insert(i);
        } else if let Some(c) = t.strip_prefix('#')
            && assigns(c.trim_start())
        {
            commented.get_or_insert(i);
        }
    }
    if let Some(i) = active.or(commented) {
        lines[i] = new_line;
    } else if let Some(i) = last {
        lines.insert(i + 1, new_line);
    } else {
        if lines.last().is_some_and(|l| !l.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push(format!("[{section}]"));
        lines.push(new_line);
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Writes one setting into `config.ini` in `dir` (`SET-6`): refuses a symlink or a read-only
/// file, and replaces the file atomically. Blocking: run it off the main loop.
pub fn write_value(dir: &Path, section: &str, key: &str, value: &str) -> Result<(), String> {
    writable(dir).map_err(|b| b.reason().to_owned())?;
    let path = dir.join("config.ini");
    let old = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let new = set_value(&old, section, key, value);
    let tmp = dir.join(format!(".config.ini.{}.tmp", std::process::id()));
    let result = std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(&tmp, new))
        .and_then(|()| {
            if let Ok(m) = path.metadata() {
                std::fs::set_permissions(&tmp, m.permissions())?;
            }
            std::fs::rename(&tmp, &path)
        });
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map_err(|e| e.to_string())
}

/// The `[keybindings]` group of `keybindings.ini` (`KEY-2`).
fn bindings(kf: &glib::KeyFile) -> HashMap<String, Vec<String>> {
    let mut out = HashMap::new();
    for key in kf
        .keys("keybindings")
        .map(|k| k.to_vec())
        .unwrap_or_default()
    {
        if let Ok(list) = kf.string_list("keybindings", &key) {
            let accels = list
                .iter()
                .map(|a| a.trim().to_owned())
                .filter(|a| !a.is_empty())
                .collect();
            out.insert(key.to_string(), accels);
        }
    }
    out
}

/// The key file at `path`, or `None` when it is missing or broken; broken is warned about.
fn read(path: &Path) -> Option<glib::KeyFile> {
    let kf = glib::KeyFile::new();
    match kf.load_from_file(path, glib::KeyFileFlags::NONE) {
        Ok(_) => Some(kf),
        Err(e) => {
            if !e.matches(glib::FileError::Noent) {
                glib::g_warning!("jellybean", "{}: {}", path.display(), e.message());
            }
            None
        }
    }
}

/// `example` with every setting commented out, so the file documents the defaults
/// without pinning them.
fn commented(example: &str) -> String {
    let mut out = String::from(
        "# Created by Jellybean with every default commented out. To change one,\n\
         # remove the leading '# ' and edit the value.\n",
    );
    for line in example.lines() {
        if line.starts_with(|c: char| c.is_ascii_lowercase()) && line.contains(" =") {
            out.push_str("# ");
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Writes the commented examples for files missing from `dir` (`CONF-3`). Anything
/// already at the path, a dangling symlink included, is left alone.
fn create_missing(dir: &Path) {
    for (name, example) in [
        ("config.ini", CONFIG_EXAMPLE),
        ("keybindings.ini", KEYBINDINGS_EXAMPLE),
    ] {
        let path = dir.join(name);
        if path.symlink_metadata().is_ok() {
            continue;
        }
        let written = std::fs::create_dir_all(dir).and_then(|()| {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?
                .write_all(commented(example).as_bytes())
        });
        if let Err(e) = written {
            glib::g_warning!("jellybean", "could not create {}: {e}", path.display());
        }
    }
}

/// `WIN-7`: fullscreen when asked to, or, by default, when Steam Game Mode started the app.
pub fn should_fullscreen(setting: Fullscreen, env: &dyn Fn(&str) -> Option<String>) -> bool {
    match setting {
        Fullscreen::Always => true,
        Fullscreen::Never => false,
        Fullscreen::Auto => {
            ["GAMESCOPE_WAYLAND_DISPLAY", "SteamGameId", "SteamAppId"]
                .iter()
                .any(|k| env(k).is_some_and(|v| !v.is_empty()))
                || env("XDG_CURRENT_DESKTOP")
                    .is_some_and(|v| v.split(':').any(|d| d == "gamescope"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "jellybean-test-config-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn animations_are_on_unless_the_file_says_off() {
        let parse = |text: &str| {
            let kf = glib::KeyFile::new();
            kf.load_from_data(text, glib::KeyFileFlags::NONE).unwrap();
            Config::from_keyfile(&kf).animations
        };
        assert!(Config::default().animations);
        assert!(parse(""));
        assert!(!parse("[appearance]\nanimations = off\n"));
        assert!(parse("[appearance]\nanimations = on\n"));
        assert!(parse("[appearance]\nanimations = sometimes\n"));
    }

    #[test]
    fn reads_settings_and_keybindings_from_their_files() {
        let dir = temp("read");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("config.ini"),
            "[window]\nwidth=100\nheight=700\nfullscreen=true\n[updates]\ncheck=false\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("keybindings.ini"),
            "[keybindings]\nquit=<Ctrl>q;<Ctrl><Shift>q\nnew-window=\n",
        )
        .unwrap();
        let cfg = Config::load_from(&dir);
        assert_eq!(cfg.width, 300, "clamped");
        assert_eq!(cfg.height, 700);
        assert_eq!(cfg.fullscreen, Fullscreen::Always);
        assert_eq!(Config::default().fullscreen, Fullscreen::Auto);
        assert_eq!(
            (Config::default().width, Config::default().height),
            (1280, 720)
        );
        assert!(!cfg.check_updates, "[updates] check = false");
        assert!(Config::default().check_updates, "on by default");
        assert_eq!(Config::default().max_bitrate_mbps, 0);
        assert_eq!(cfg.keybindings["quit"], ["<Ctrl>q", "<Ctrl><Shift>q"]);
        assert!(cfg.keybindings["new-window"].is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn max_bitrate_is_whole_mbps_zero_for_none() {
        assert_eq!(parse_max_bitrate("8"), 8);
        assert_eq!(parse_max_bitrate(" 12.5 "), 12);
        assert_eq!(parse_max_bitrate("0"), 0);
        assert_eq!(parse_max_bitrate("5000"), 1000, "clamped");
        assert_eq!(parse_max_bitrate("-3"), 0);
        assert_eq!(parse_max_bitrate("fast"), 0);
        let kf = glib::KeyFile::new();
        kf.load_from_data("[playback]\nmax_bitrate=20\n", glib::KeyFileFlags::NONE)
            .unwrap();
        assert_eq!(Config::from_keyfile(&kf).max_bitrate_mbps, 20);
    }

    #[test]
    fn creates_missing_files_with_the_defaults_commented_out() {
        let dir = temp("create").join("jellybean");
        let cfg = Config::load_from(&dir);
        assert_eq!(cfg.width, Config::default().width);
        assert!(cfg.keybindings.is_empty());

        let config = std::fs::read_to_string(dir.join("config.ini")).unwrap();
        let keys = std::fs::read_to_string(dir.join("keybindings.ini")).unwrap();
        assert!(config.contains("\n# width = 1280\n"));
        assert!(keys.contains("\n# quit = <Ctrl>q\n"));
        for line in config.lines().chain(keys.lines()) {
            assert!(
                line.is_empty() || line.starts_with('#') || line.starts_with('['),
                "not commented out: {line}"
            );
        }

        // Uncommenting a line takes effect, and a second start leaves the files alone.
        std::fs::write(
            dir.join("config.ini"),
            config.replace("# width = 1280", "width = 1000"),
        )
        .unwrap();
        let cfg = Config::load_from(&dir);
        assert_eq!(cfg.width, 1000);
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn never_writes_to_existing_files_or_symlinks() {
        let dir = temp("keep");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.ini"), "[window]\nwidth=1200\n").unwrap();
        // Like a dotfiles link whose target isn't there yet.
        std::os::unix::fs::symlink(dir.join("elsewhere.ini"), dir.join("keybindings.ini")).unwrap();
        let cfg = Config::load_from(&dir);
        assert_eq!(cfg.width, 1200);
        assert_eq!(
            std::fs::read_to_string(dir.join("config.ini")).unwrap(),
            "[window]\nwidth=1200\n"
        );
        assert!(!dir.join("elsewhere.ini").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn starts_with_defaults_when_the_files_cant_be_created() {
        let blocker = temp("blocked");
        std::fs::write(&blocker, "a file, not a folder").unwrap();
        let cfg = Config::load_from(&blocker.join("jellybean"));
        assert_eq!(cfg.width, Config::default().width);
        std::fs::remove_file(&blocker).unwrap();
    }

    #[test]
    fn reads_the_language_and_subtitle_settings() {
        let d = Config::default();
        assert_eq!(
            (d.audio_language.as_str(), d.subtitles),
            ("", SubtitleMode::Auto)
        );
        let kf = glib::KeyFile::new();
        kf.load_from_data(
            "[playback]\naudio_language = jpn\nsubtitle_language = Server\nsubtitles = always\n",
            glib::KeyFileFlags::NONE,
        )
        .unwrap();
        let cfg = Config::from_keyfile(&kf);
        assert_eq!(cfg.audio_language, "jpn");
        assert_eq!(cfg.subtitle_language, "", "server means none preferred");
        assert_eq!(cfg.subtitles, SubtitleMode::Always);
        kf.load_from_data(
            "[playback]\nsubtitles = sometimes\n",
            glib::KeyFileFlags::NONE,
        )
        .unwrap();
        assert_eq!(Config::from_keyfile(&kf).subtitles, SubtitleMode::Auto);
    }

    #[test]
    fn a_change_keeps_comments_unknown_keys_and_other_sections() {
        let text = "# my notes\n[window]\nwidth = 1000 # wide\n\n[playback]\n# my comment\nmax_bitrate = 8\nfancy = yes\n\n[mine]\nx = 1\n";
        let out = set_value(text, "playback", "max_bitrate", "20");
        assert_eq!(
            out,
            "# my notes\n[window]\nwidth = 1000 # wide\n\n[playback]\n# my comment\nmax_bitrate = 20\nfancy = yes\n\n[mine]\nx = 1\n"
        );
        let out = set_value(text, "playback", "subtitles", "off");
        assert!(
            out.contains("fancy = yes\nsubtitles = off\n\n[mine]"),
            "{out}"
        );
        let out = set_value(text, "updates", "check", "false");
        assert!(
            out.ends_with("x = 1\n\n[updates]\ncheck = false\n"),
            "{out}"
        );
        assert!(out.contains("# my notes\n") && out.contains("width = 1000 # wide"));
    }

    #[test]
    fn a_commented_default_is_replaced_by_the_active_line() {
        let created = commented(CONFIG_EXAMPLE);
        let out = set_value(&created, "playback", "max_bitrate", "4");
        assert!(out.contains("\nmax_bitrate = 4\n"));
        assert!(!out.contains("# max_bitrate = 0"));
        assert!(
            out.contains("# width = 1280"),
            "other defaults stay commented"
        );
        let kf = glib::KeyFile::new();
        kf.load_from_data(&out, glib::KeyFileFlags::NONE).unwrap();
        assert_eq!(Config::from_keyfile(&kf).max_bitrate_mbps, 4);
    }

    #[test]
    fn writes_the_file_and_refuses_symlinks() {
        let dir = temp("write");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.ini");
        std::fs::write(&path, "# keep me\n[playback]\nmystery = 1\n").unwrap();
        write_value(&dir, "playback", "max_bitrate", "10").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# keep me\n[playback]\nmystery = 1\nmax_bitrate = 10\n"
        );
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            1,
            "no temp file left"
        );

        let target = dir.join("target.ini");
        std::fs::write(&target, "[window]\nwidth=1\n").unwrap();
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        assert_eq!(writable(&dir), Err(Blocked::Symlink));
        assert!(write_value(&dir, "window", "width", "5").is_err());
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "[window]\nwidth=1\n"
        );

        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(dir.join("missing.ini"), &path).unwrap();
        assert_eq!(writable(&dir), Err(Blocked::Symlink), "dangling too");
        assert!(write_value(&dir, "window", "width", "5").is_err());
        assert!(!dir.join("missing.ini").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
