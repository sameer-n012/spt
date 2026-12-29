// the built-in themes, and the user's themes: one JSON file each in themes/ in the config
// directory. the window computes all other colors from the eight in a theme (gui/src/lib/colors.ts)
use crate::files;
use serde::{Deserialize, Serialize};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::{fs, iter};
use thiserror::Error;

const DIR: &str = "themes";
const BUILTIN: &str = include_str!("builtin_themes.json");
pub const DEFAULT_THEME: &str = "Fjord";
const MAX_NAME: usize = 40;

// #rrggbb, in lower case
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Color(String);

impl TryFrom<String> for Color {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let digits = text.strip_prefix('#').unwrap_or("");
        if digits.len() != 6 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("`{}` is not a color like #0e3a5c", text));
        }
        return Ok(Color(text.to_ascii_lowercase()));
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    pub name: String,
    pub library: Color,
    pub background: Color,
    pub player: Color,
    pub text: Color,
    // energy of a track, from low to high
    pub calmest: Color,
    pub calm: Color,
    pub lively: Color,
    pub energetic: Color,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoredTheme {
    pub file: Option<String>, // None for a built-in theme
    pub theme: Theme,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct BadFile {
    pub file: String,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct ThemeList {
    pub themes: Vec<StoredTheme>,
    pub errors: Vec<BadFile>,
}

#[derive(Debug, Error)]
pub enum ThemeError {
    #[error("can't read the themes: {0}")]
    Read(io::Error),
    #[error("can't save the theme: {0}")]
    Write(io::Error),
    #[error("can't delete the theme: {0}")]
    Delete(io::Error),
    #[error("the theme is not valid: {0}")]
    Format(#[from] serde_json::Error),
    #[error("a theme needs a name of 1 to {MAX_NAME} characters")]
    Name,
    #[error("there is already a theme called {0}")]
    NameTaken(String),
    #[error("`{0}` is not a theme file")]
    File(String),
}

// files that can't be used are in errors, the other themes still work
pub fn list(config_dir: &Path) -> Result<ThemeList, ThemeError> {
    let mut themes: Vec<StoredTheme> = serde_json::from_str::<Vec<Theme>>(BUILTIN)?
        .into_iter()
        .map(|theme| StoredTheme { file: None, theme })
        .collect();
    let mut errors = Vec::new();
    for file in theme_files(&config_dir.join(DIR)).map_err(ThemeError::Read)? {
        match read(&config_dir.join(DIR).join(&file), &themes) {
            Ok(theme) => themes.push(StoredTheme {
                file: Some(file),
                theme,
            }),
            Err(message) => errors.push(BadFile { file, message }),
        }
    }
    return Ok(ThemeList { themes, errors });
}

// file: the user theme to replace, None makes a new one
pub fn save(
    config_dir: &Path,
    file: Option<String>,
    mut theme: Theme,
) -> Result<StoredTheme, ThemeError> {
    theme.name = theme.name.trim().to_string();
    check_name(&theme.name)?;
    let taken = list(config_dir)?
        .themes
        .into_iter()
        .any(|t| (t.file.is_none() || t.file != file) && same_name(&t.theme.name, &theme.name));
    if taken {
        return Err(ThemeError::NameTaken(theme.name));
    }
    let path = match &file {
        Some(file) => theme_path(config_dir, file)?,
        None => new_path(config_dir, &theme.name),
    };
    let text = serde_json::to_string_pretty(&theme)?;
    files::write(&path, &text).map_err(ThemeError::Write)?;
    return Ok(StoredTheme {
        file: file_name(&path),
        theme,
    });
}

pub fn delete(config_dir: &Path, file: &str) -> Result<(), ThemeError> {
    return fs::remove_file(theme_path(config_dir, file)?).map_err(ThemeError::Delete);
}

fn theme_files(dir: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut names = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "json") {
            names.extend(file_name(&path));
        }
    }
    names.sort();
    return Ok(names);
}

fn read(path: &Path, others: &[StoredTheme]) -> Result<Theme, String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let theme: Theme = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    check_name(&theme.name).map_err(|e| e.to_string())?;
    if others.iter().any(|t| same_name(&t.theme.name, &theme.name)) {
        return Err(ThemeError::NameTaken(theme.name).to_string());
    }
    return Ok(theme);
}

fn check_name(name: &str) -> Result<(), ThemeError> {
    if name.trim().is_empty() || name.chars().count() > MAX_NAME {
        return Err(ThemeError::Name);
    }
    return Ok(());
}

fn same_name(a: &str, b: &str) -> bool {
    return a.to_lowercase() == b.to_lowercase();
}

fn file_name(path: &Path) -> Option<String> {
    return Some(path.file_name()?.to_string_lossy().into_owned());
}

// only a plain *.json name, so that nothing outside themes/ can be changed
fn theme_path(config_dir: &Path, file: &str) -> Result<PathBuf, ThemeError> {
    let plain = !file.contains(['/', '\\', ':']) && file.ends_with(".json");
    if !plain {
        return Err(ThemeError::File(file.to_string()));
    }
    return Ok(config_dir.join(DIR).join(file));
}

// "My theme" -> my-theme.json, or my-theme-2.json if that file exists
fn new_path(config_dir: &Path, name: &str) -> PathBuf {
    let words: Vec<String> = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let base = match words.is_empty() {
        true => "theme".to_string(), // no latin letters in the name
        false => words.join("-"),
    };
    let dir = config_dir.join(DIR);
    let names = iter::once(base.clone()).chain((2..).map(|n| format!("{}-{}", base, n)));
    return names
        .map(|name| dir.join(format!("{}.json", name)))
        .find(|path| !path.exists())
        .unwrap_or_else(|| dir.join("theme.json")); // not reached, the names never end
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::TestDir;

    fn theme(name: &str) -> Theme {
        let mut theme = serde_json::from_str::<Vec<Theme>>(BUILTIN)
            .unwrap()
            .remove(0);
        theme.name = name.to_string();
        return theme;
    }

    fn user_themes(dir: &TestDir) -> Vec<(String, String)> {
        return list(&dir.0)
            .unwrap()
            .themes
            .into_iter()
            .filter_map(|t| Some((t.file?, t.theme.name)))
            .collect();
    }

    #[test]
    fn builtin_themes() {
        let dir = TestDir::new("builtin");
        let themes = list(&dir.0).unwrap().themes;
        assert_eq!(themes.len(), 6);
        assert_eq!(themes[0].theme.name, DEFAULT_THEME);
    }

    #[test]
    fn create_edit_delete() {
        let dir = TestDir::new("edit");
        let first = save(&dir.0, None, theme(" My theme ")).unwrap();
        assert_eq!(first.file.as_deref(), Some("my-theme.json"));
        assert_eq!(first.theme.name, "My theme");
        assert_eq!(
            save(&dir.0, None, theme("my-theme")).unwrap().file.unwrap(),
            "my-theme-2.json"
        );
        // a new name keeps the file, and a theme may keep its own name
        save(&dir.0, first.file.clone(), theme("Dusk")).unwrap();
        save(&dir.0, first.file.clone(), theme("dusk")).unwrap();
        assert_eq!(user_themes(&dir).len(), 2);
        delete(&dir.0, "my-theme.json").unwrap();
        assert_eq!(
            user_themes(&dir),
            [("my-theme-2.json".to_string(), "my-theme".to_string())]
        );
    }

    #[test]
    fn bad_names_and_files() {
        let dir = TestDir::new("names");
        for taken in ["Fjord", "FJORD NIGHT"] {
            let result = save(&dir.0, None, theme(taken));
            assert!(matches!(result, Err(ThemeError::NameTaken(_))));
        }
        for name in [" ".to_string(), "x".repeat(MAX_NAME + 1)] {
            assert!(matches!(
                save(&dir.0, None, theme(&name)),
                Err(ThemeError::Name)
            ));
        }
        for file in ["../settings.json", "/x.json", "a\\b.json", "notes.txt"] {
            assert!(matches!(delete(&dir.0, file), Err(ThemeError::File(_))));
        }
    }

    #[test]
    fn hand_written_files() {
        let dir = TestDir::new("hand");
        let themes = dir.0.join(DIR);
        fs::create_dir_all(&themes).unwrap();
        let good = serde_json::to_string(&theme("Good")).unwrap();
        fs::write(themes.join("good.json"), good.replace("#0e3a5c", "#0E3A5C")).unwrap();
        fs::write(themes.join("color.json"), good.replace("#0e3a5c", "navy")).unwrap();
        fs::write(themes.join("twice.json"), &good).unwrap();
        fs::write(themes.join("broken.json"), "{").unwrap();
        fs::write(themes.join("notes.txt"), "not a theme").unwrap();

        let result = list(&dir.0).unwrap();
        assert_eq!(result.themes.len(), 7);
        assert_eq!(result.themes[6].theme, theme("Good"));
        let errors: Vec<&str> = result.errors.iter().map(|e| e.file.as_str()).collect();
        assert_eq!(errors, ["broken.json", "color.json", "twice.json"]);
        assert!(result.errors[1].message.contains("`navy`"));
    }
}
