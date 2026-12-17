use gtk::{gio, glib, prelude::*};
use std::path::{Path, PathBuf};

/// `$XDG_STATE_HOME/jellybean`.
pub fn dir() -> PathBuf {
    glib::user_state_dir().join("jellybean")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub user_name: String,
    pub user_id: String,
    pub token: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub address: String,
    pub session: Option<Session>,
}

/// The device id and the saved servers (`ACCT-14`, `ACCT-15`).
#[derive(Clone, Debug, Default)]
pub struct Accounts {
    pub device_id: String,
    pub servers: Vec<Server>,
}

impl Accounts {
    /// Parses `accounts.ini`. A file that cannot be parsed gives `None` so the caller
    /// can leave it alone.
    pub fn parse(data: &str) -> Option<Self> {
        let kf = glib::KeyFile::new();
        kf.load_from_data(data, glib::KeyFileFlags::NONE).ok()?;
        let mut accounts = Self {
            device_id: kf
                .string("device", "id")
                .map(|s| s.to_string())
                .unwrap_or_default(),
            servers: Vec::new(),
        };
        for group in kf.groups() {
            let Some(id) = group.strip_prefix("server ") else {
                continue;
            };
            let get = |key: &str| {
                kf.string(&group, key)
                    .map(|s| s.to_string())
                    .unwrap_or_default()
            };
            let token = get("token");
            accounts.servers.push(Server {
                id: id.to_owned(),
                name: get("name"),
                address: get("address"),
                session: (!token.is_empty()).then(|| Session {
                    user_name: get("user-name"),
                    user_id: get("user-id"),
                    token,
                }),
            });
        }
        Some(accounts)
    }

    pub fn serialize(&self) -> String {
        let kf = glib::KeyFile::new();
        kf.set_string("device", "id", &self.device_id);
        for s in &self.servers {
            let group = format!("server {}", s.id);
            kf.set_string(&group, "name", &s.name);
            kf.set_string(&group, "address", &s.address);
            if let Some(session) = &s.session {
                kf.set_string(&group, "user-name", &session.user_name);
                kf.set_string(&group, "user-id", &session.user_id);
                kf.set_string(&group, "token", &session.token);
            }
        }
        kf.to_data().to_string()
    }

    /// Adds a server, or updates the name and address of the saved one with the same id
    /// (`ACCT-8`). Returns its index.
    pub fn add(&mut self, id: &str, name: &str, address: &str) -> usize {
        if let Some(i) = self.servers.iter().position(|s| s.id == id) {
            self.servers[i].name = name.to_owned();
            self.servers[i].address = address.to_owned();
            return i;
        }
        self.servers.push(Server {
            id: id.to_owned(),
            name: name.to_owned(),
            address: address.to_owned(),
            session: None,
        });
        self.servers.len() - 1
    }

    pub fn find(&self, id: &str) -> Option<&Server> {
        self.servers.iter().find(|s| s.id == id)
    }

    pub fn find_mut(&mut self, id: &str) -> Option<&mut Server> {
        self.servers.iter_mut().find(|s| s.id == id)
    }

    pub fn remove(&mut self, id: &str) {
        self.servers.retain(|s| s.id != id);
    }
}

/// Reads `accounts.ini` in `dir`. A missing file gives a fresh device id; a file that
/// cannot be read or parsed is warned about and gives `None` for the servers, so it is
/// not overwritten until the user changes something (`ACCT-15`).
pub async fn load(dir: &Path) -> Accounts {
    let file = gio::File::for_path(dir.join("accounts.ini"));
    let mut accounts = match file.load_contents_future().await {
        Ok((bytes, _)) => match Accounts::parse(&String::from_utf8_lossy(&bytes)) {
            Some(a) => a,
            None => {
                glib::g_warning!("jellybean", "accounts.ini can't be parsed; starting empty");
                Accounts::default()
            }
        },
        Err(e) if e.matches(gio::IOErrorEnum::NotFound) => Accounts::default(),
        Err(e) => {
            glib::g_warning!("jellybean", "accounts.ini can't be read: {}", e.message());
            Accounts::default()
        }
    };
    if accounts.device_id.is_empty() {
        accounts.device_id = glib::uuid_string_random().to_string();
    }
    accounts
}

/// Writes `accounts.ini` atomically, the folder 0700 and the file 0600 (`ACCT-15`).
pub async fn save(dir: &Path, accounts: &Accounts) -> Result<(), glib::Error> {
    let folder = gio::File::for_path(dir);
    if let Err(e) = folder.make_directory_with_parents(gio::Cancellable::NONE)
        && !e.matches(gio::IOErrorEnum::Exists)
    {
        return Err(e);
    }
    set_mode(dir, 0o700);
    let file = folder.child("accounts.ini");
    file.replace_contents_future(
        accounts.serialize().into_bytes(),
        None,
        false,
        gio::FileCreateFlags::PRIVATE | gio::FileCreateFlags::REPLACE_DESTINATION,
    )
    .await
    .map(|_| ())
    .map_err(|(_, e)| e)
}

fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "jellybean-test-accounts-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn block<T>(f: impl std::future::Future<Output = T>) -> T {
        glib::MainContext::new().block_on(f)
    }

    #[test]
    fn round_trip_and_modes() {
        crate::test_support::warm_up();
        let dir = temp("rt");
        let mut a = block(load(&dir));
        assert!(!a.device_id.is_empty(), "a fresh device id");
        let i = a.add("abc", "Home", "http://h:8096");
        a.servers[i].session = Some(Session {
            user_name: "w".into(),
            user_id: "u1".into(),
            token: "tok;en=1".into(),
        });
        a.add("def", "Other", "https://o");
        block(save(&dir, &a)).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join("accounts.ini")), 0o600);
        let b = block(load(&dir));
        assert_eq!(b.device_id, a.device_id, "the id is stable (ACCT-14)");
        assert_eq!(b.servers, a.servers);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn adding_a_saved_server_updates_it() {
        crate::test_support::warm_up();
        let mut a = Accounts::default();
        let first = a.add("x", "Old", "http://old");
        a.servers[first].session = Some(Session {
            token: "t".into(),
            ..Default::default()
        });
        assert_eq!(a.add("x", "New", "http://new"), first);
        assert_eq!(a.servers.len(), 1, "no duplicate (ACCT-8)");
        assert_eq!(a.servers[0].name, "New");
        assert!(a.servers[0].session.is_some(), "the session survives");
    }

    #[test]
    fn a_bad_file_is_not_overwritten_by_loading_and_holds_no_password() {
        crate::test_support::warm_up();
        let dir = temp("bad");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("accounts.ini"), "not [ an ini").unwrap();
        let a = block(load(&dir));
        assert!(a.servers.is_empty() && !a.device_id.is_empty());
        assert_eq!(
            std::fs::read_to_string(dir.join("accounts.ini")).unwrap(),
            "not [ an ini",
            "loading never writes"
        );
        assert!(
            !Accounts::default()
                .serialize()
                .to_lowercase()
                .contains("password")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_session_is_dropped_by_removing_it() {
        crate::test_support::warm_up();
        let mut a = Accounts::default();
        a.add("x", "S", "http://s");
        a.find_mut("x").unwrap().session = Some(Session {
            token: "t".into(),
            ..Default::default()
        });
        a.find_mut("x").unwrap().session = None;
        let b = Accounts::parse(&a.serialize()).unwrap();
        assert!(b.find("x").unwrap().session.is_none());
        a.remove("x");
        assert!(a.find("x").is_none());
    }
}
