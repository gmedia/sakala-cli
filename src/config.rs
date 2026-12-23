//! The per-user config file: saved profiles, each with one token.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CliError, Exit, Result, code};
use crate::token::Token;

const FILE_NAME: &str = "config.json";
const APP_DIR: &str = "sakala";
const VERSION: u32 = 1;
pub const DEFAULT_PROFILE: &str = "default";

#[cfg(unix)]
const DIR_MODE: u32 = 0o700;
#[cfg(unix)]
const GROUP_AND_OTHERS: u32 = 0o077;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Workspace {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Profile {
    pub api_url: String,
    pub token: Token,
    pub workspace: Workspace,
    /// Tells how long the token was made for; missing in older files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    pub expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Config {
    version: u32,
    pub default_profile: String,
    pub profiles: BTreeMap<String, Profile>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: VERSION,
            default_profile: DEFAULT_PROFILE.to_owned(),
            profiles: BTreeMap::new(),
        }
    }
}

/// `$XDG_CONFIG_HOME/sakala` or `~/.config/sakala` on Linux,
/// `~/Library/Application Support/sakala` on macOS, `%AppData%\sakala` on
/// Windows.
pub fn default_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join(APP_DIR))
}

pub struct ConfigStore {
    dir: PathBuf,
}

impl ConfigStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join(FILE_NAME)
    }

    fn error(&self, action: &str, error: &std::io::Error) -> CliError {
        let path = self.path();
        CliError::failure(
            code::CONFIG,
            format!("Gagal {action} {}: {error}", path.display()),
        )
    }

    pub fn load(&self) -> Result<Config> {
        let raw = match fs::read_to_string(self.path()) {
            Ok(raw) => raw,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Config::default());
            }
            Err(error) => return Err(self.error("membaca", &error)),
        };
        // Position only: serde's message can quote the value it stumbled on.
        let config: Config = serde_json::from_str(&raw).map_err(|error| {
            CliError::failure(
                code::CONFIG,
                format!(
                    "Isi {} tidak bisa dibaca (baris {}, kolom {}).",
                    self.path().display(),
                    error.line(),
                    error.column()
                ),
            )
            .hint("Perbaiki file itu, atau hapus lalu jalankan `sakala login`.")
        })?;
        if config.version > VERSION {
            return Err(CliError::failure(
                code::CONFIG,
                format!(
                    "{} ditulis oleh versi CLI yang lebih baru.",
                    self.path().display()
                ),
            )
            .hint("Perbarui CLI Sakala."));
        }
        Ok(config)
    }

    /// Writes a new file next to the old one and renames it over it, so a crash
    /// leaves either the old or the new config, never half of one.
    pub fn save(&self, config: &Config) -> Result<()> {
        self.write(config)
            .map_err(|error| self.error("menulis", &error))
    }

    fn write(&self, config: &Config) -> std::io::Result<()> {
        create_private_dir(&self.dir)?;
        // `tempfile` creates the file with mode 0600 on Unix. On Windows the
        // file inherits the ACL of the user's AppData folder.
        let mut file = tempfile::NamedTempFile::new_in(&self.dir)?;
        serde_json::to_writer_pretty(&mut file, config)?;
        file.write_all(b"\n")?;
        file.as_file().sync_all()?;
        file.persist(self.path()).map_err(|error| error.error)?;
        Ok(())
    }

    /// The paths that other accounts on this machine can reach.
    #[cfg(unix)]
    pub fn exposed_paths(&self) -> Vec<PathBuf> {
        use std::os::unix::fs::PermissionsExt;

        let exposed = |path: &Path| {
            fs::metadata(path)
                .is_ok_and(|metadata| metadata.permissions().mode() & GROUP_AND_OTHERS != 0)
        };
        let file = self.path();
        if !file.exists() {
            return Vec::new();
        }
        [self.dir.clone(), file]
            .into_iter()
            .filter(|path| exposed(path))
            .collect()
    }

    #[cfg(not(unix))]
    pub fn exposed_paths(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;

    if dir.is_dir() {
        return Ok(());
    }
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent)?;
    }
    match fs::DirBuilder::new().mode(DIR_MODE).create(dir) {
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && dir.is_dir() => Ok(()),
        result => result,
    }
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)
}

/// A profile name ends up in messages and in the config's keys.
pub fn validate_profile_name(name: &str) -> Result<&str> {
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if valid {
        Ok(name)
    } else {
        Err(CliError::new(
            Exit::Usage,
            code::USAGE,
            "Nama profil hanya boleh berisi huruf, angka, titik, `-`, dan `_`.",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token() -> Token {
        Token::parse(&format!("skl_pat_{}00000000", "x".repeat(40))).unwrap()
    }

    fn config() -> Config {
        let mut config = Config::default();
        config.profiles.insert(
            "default".to_owned(),
            Profile {
                api_url: "https://api.sakala.example/".to_owned(),
                token: token(),
                workspace: Workspace {
                    id: "w".to_owned(),
                    name: "Toko Kopi".to_owned(),
                },
                created_at: None,
                expires_at: "2027-01-21T03:00:00+00:00".to_owned(),
            },
        );
        config
    }

    #[test]
    fn a_missing_file_is_an_empty_config() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path().join("belum-ada"));
        assert_eq!(store.load().unwrap(), Config::default());
        assert!(store.exposed_paths().is_empty());
    }

    #[test]
    fn saves_and_loads_and_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path().join("a").join("sakala"));
        store.save(&Config::default()).unwrap();
        store.save(&config()).unwrap();
        assert_eq!(store.load().unwrap(), config());
        let entries = fs::read_dir(store.path().parent().unwrap()).unwrap();
        assert_eq!(entries.count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_can_read_the_file_and_folder() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path().join("sakala"));
        store.save(&config()).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&store.path()), 0o600);
        assert_eq!(mode(store.path().parent().unwrap()), 0o700);
        assert!(store.exposed_paths().is_empty());

        fs::set_permissions(store.path(), fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(store.exposed_paths(), [store.path()]);
        // Saving again closes the file.
        store.save(&config()).unwrap();
        assert!(store.exposed_paths().is_empty());
    }

    #[test]
    fn errors_never_quote_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path().to_owned());
        let secret = token().expose().to_owned();
        for raw in [
            format!("{{\"version\": \"{secret}\"}}"),
            format!("{{\"version\": 1, \"default_profile\": \"d\", \"profiles\": \"{secret}\"}}"),
            secret.clone(),
        ] {
            fs::write(store.path(), raw).unwrap();
            let error = store.load().unwrap_err();
            assert!(!format!("{error:?}").contains(&secret));
        }
        fs::write(
            store.path(),
            r#"{"version":99,"default_profile":"d","profiles":{}}"#,
        )
        .unwrap();
        assert!(store.load().unwrap_err().message.contains("lebih baru"));
    }
}
