// settings.json in the app's config directory.
// an app started from the desktop has no useful working directory, so there is no .env here
use crate::files;
use crate::themes::DEFAULT_THEME;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use tauri::Url;
use thiserror::Error;

const FILE: &str = "settings.json";

// missing fields get their default, so files from older versions stay valid
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub server_url: String,
    pub theme: String, // name of a built-in or user theme
    pub threads: bool, // the thread view, or only a table
}

impl Default for Settings {
    fn default() -> Self {
        return Settings {
            server_url: "http://127.0.0.1:8080".to_string(),
            theme: DEFAULT_THEME.to_string(),
            threads: true,
        };
    }
}

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("can't read {FILE}: {0}")]
    Read(std::io::Error),
    #[error("can't save {FILE}: {0}")]
    Write(std::io::Error),
    #[error("{FILE} is not valid: {0}")]
    Format(#[from] serde_json::Error),
    #[error("`{0}` is not a server address, use one like http://127.0.0.1:8080")]
    ServerUrl(String),
}

impl Settings {
    // the defaults if there is no file yet. a broken file is an error, so that it is not
    // overwritten without the user knowing
    pub fn load(dir: &Path) -> Result<Settings, SettingsError> {
        return match fs::read_to_string(dir.join(FILE)) {
            Ok(text) => Ok(serde_json::from_str(&text)?),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Settings::default()),
            Err(e) => Err(SettingsError::Read(e)),
        };
    }

    pub fn save(&self, dir: &Path) -> Result<(), SettingsError> {
        let text = serde_json::to_string_pretty(self)?;
        return files::write(&dir.join(FILE), &text).map_err(SettingsError::Write);
    }
}

// the address without a slash at the end, as the client expects it
pub fn clean_server_url(input: &str) -> Result<String, SettingsError> {
    let error = || SettingsError::ServerUrl(input.trim().to_string());
    let url = Url::parse(input.trim()).map_err(|_| error())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(error());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(error());
    }
    return Ok(url.as_str().trim_end_matches('/').to_string());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::TestDir;

    #[test]
    fn save_and_load() {
        let dir = TestDir::new("save");
        assert_eq!(Settings::load(&dir.0).unwrap(), Settings::default());
        let settings = Settings {
            server_url: "http://127.0.0.1:4000".to_string(),
            theme: "Iris".to_string(),
            threads: false,
        };
        settings.save(&dir.0).unwrap();
        assert_eq!(Settings::load(&dir.0).unwrap(), settings);
    }

    #[test]
    fn missing_fields_and_broken_files() {
        let dir = TestDir::new("broken");
        fs::create_dir_all(&dir.0).unwrap();
        fs::write(dir.0.join(FILE), "{}").unwrap();
        assert_eq!(Settings::load(&dir.0).unwrap(), Settings::default());
        fs::write(dir.0.join(FILE), "{oops").unwrap();
        assert!(matches!(
            Settings::load(&dir.0),
            Err(SettingsError::Format(_))
        ));
    }

    #[test]
    fn server_urls() {
        for (input, cleaned) in [
            (" http://127.0.0.1:8080/ ", "http://127.0.0.1:8080"),
            ("https://box.local/spt/", "https://box.local/spt"),
        ] {
            assert_eq!(clean_server_url(input).unwrap(), cleaned);
        }
        for bad in ["", "127.0.0.1:8080", "ftp://x", "http://x?y=1", "localhost"] {
            assert!(clean_server_url(bad).is_err(), "{}", bad);
        }
    }
}
