// what the window can call. the matching TypeScript is in gui/src/lib/api.ts
use crate::changes::{self, Pending, Pushed};
use crate::info::{self, Info};
use crate::library::{Playlist, Row};
use crate::player::{self, Device, Player, PlayerAction};
use crate::settings::{clean_server_url, Settings, SettingsError};
use crate::steps::{self, PipelineResult, StepView};
use crate::themes::{self, StoredTheme, Theme, ThemeError, ThemeList};
use serde::Serialize;
use spt::client::cli::eval::PlayerApi;
use spt::client::cli::preview::Preview;
use spt::client::core::playback_manager::PlaybackManager;
use spt::client::core::playlist_manager::{PlaylistChange, PlaylistManager};
use spt::client::local_api_proxy::ApiProxy;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Manager, State};
use thiserror::Error;
use tokio::sync::{watch, Mutex, RwLock};

#[derive(Default)]
pub struct AppState {
    // None until the first connect
    proxy: RwLock<Option<Arc<ApiProxy>>>,
    // held while settings.json is read and written, so two changes can't undo each other
    settings: Mutex<()>,
    pipeline: Pipeline,
}

// the last pipeline. a new request cancels the one that still runs, and starts from the steps
// that it finished
struct Pipeline {
    preview: Mutex<Preview>,
    newest: watch::Sender<u64>,
}

impl Default for Pipeline {
    fn default() -> Self {
        return Pipeline {
            preview: Mutex::default(),
            newest: watch::Sender::new(0),
        };
    }
}

impl Pipeline {
    // None if a newer request came in
    async fn run<A: PlayerApi>(
        &self,
        api: &A,
        command: &str,
    ) -> Result<Option<PipelineResult>, String> {
        let expr = steps::parse_pipeline(command)?;
        let number = self.next_number();
        let mut newest = self.newest.subscribe();
        let superseded = async {
            let _ = newest.wait_for(|n| *n != number).await.is_ok();
        };
        let work = async {
            let mut preview = self.preview.lock().await;
            let error = preview.update(api, &expr).await.err();
            return PipelineResult::new(preview.steps(), error);
        };
        return tokio::select! {
            biased;
            _ = superseded => Ok(None),
            result = work => Ok(Some(result)),
        };
    }

    fn next_number(&self) -> u64 {
        let mut number = 0;
        self.newest.send_modify(|n| {
            *n += 1;
            number = *n;
        });
        return number;
    }

    // the next run asks for everything again. does not cancel the one that runs now
    async fn forget(&self) {
        self.preview.lock().await.clear();
    }

    async fn clear(&self) {
        self.next_number();
        self.preview.lock().await.clear();
    }
}

#[derive(Debug, Error)]
pub enum CommandError {
    #[error("no answer from {0}")]
    ServerDown(String),
    #[error("{0}")]
    Settings(#[from] SettingsError),
    #[error("no config directory: {0}")]
    ConfigDir(#[from] tauri::Error),
    #[error("{0}")]
    Theme(#[from] ThemeError),
    #[error("{0}")]
    Request(String),
}

impl CommandError {
    // the client's messages are made for the terminal and start with "Error: "
    fn request(message: String) -> Self {
        let text = message.strip_prefix("Error: ").unwrap_or(&message);
        return CommandError::Request(text.to_string());
    }
}

// {"kind": "serverDown", "message": "..."}: the window picks the screen by kind
impl Serialize for CommandError {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Reply {
            kind: &'static str,
            message: String,
        }
        let kind = match self {
            CommandError::ServerDown(_) => "serverDown",
            CommandError::Settings(_) | CommandError::ConfigDir(_) => "settings",
            CommandError::Theme(_) => "theme",
            CommandError::Request(_) => "request",
        };
        return Reply {
            kind,
            message: self.to_string(),
        }
        .serialize(serializer);
    }
}

fn config_dir(app: &AppHandle) -> Result<PathBuf, CommandError> {
    return Ok(app.path().app_config_dir()?);
}

#[tauri::command]
pub fn get_settings(app: AppHandle) -> Result<Settings, CommandError> {
    return Ok(Settings::load(&config_dir(&app)?)?);
}

// connects to the server at this address and, if it answers, saves the address
#[tauri::command]
pub async fn connect(
    app: AppHandle,
    state: State<'_, AppState>,
    server_url: String,
) -> Result<Settings, CommandError> {
    let server_url = clean_server_url(&server_url)?;
    let proxy = connect_to(&server_url).await?;
    *state.proxy.write().await = Some(Arc::new(proxy));
    state.pipeline.clear().await;
    return change_settings(&state, &config_dir(&app)?, |s| s.server_url = server_url).await;
}

async fn connect_to(server_url: &str) -> Result<ApiProxy, CommandError> {
    let proxy = ApiProxy::new(server_url.to_string(), 0);
    proxy
        .setup()
        .await
        .map_err(|_| CommandError::ServerDown(server_url.to_string()))?;
    return Ok(proxy);
}

async fn change_settings(
    state: &AppState,
    dir: &Path,
    change: impl FnOnce(&mut Settings),
) -> Result<Settings, CommandError> {
    let _lock = state.settings.lock().await;
    let old = Settings::load(dir)?;
    let mut settings = old.clone();
    change(&mut settings);
    if settings != old {
        settings.save(dir)?;
    }
    return Ok(settings);
}

#[tauri::command]
pub fn list_themes(app: AppHandle) -> Result<ThemeList, CommandError> {
    return Ok(themes::list(&config_dir(&app)?)?);
}

#[tauri::command]
pub async fn choose_theme(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<(), CommandError> {
    change_settings(&state, &config_dir(&app)?, |s| s.theme = name).await?;
    return Ok(());
}

#[tauri::command]
pub async fn show_threads(
    app: AppHandle,
    state: State<'_, AppState>,
    shown: bool,
) -> Result<(), CommandError> {
    change_settings(&state, &config_dir(&app)?, |s| s.threads = shown).await?;
    return Ok(());
}

// file: the user theme to replace, null makes a new one
#[tauri::command]
pub fn save_theme(
    app: AppHandle,
    file: Option<String>,
    theme: Theme,
) -> Result<StoredTheme, CommandError> {
    return Ok(themes::save(&config_dir(&app)?, file, theme)?);
}

#[tauri::command]
pub fn delete_theme(app: AppHandle, file: String) -> Result<(), CommandError> {
    return Ok(themes::delete(&config_dir(&app)?, &file)?);
}

async fn current_proxy(state: &AppState) -> Result<Arc<ApiProxy>, CommandError> {
    return state
        .proxy
        .read()
        .await
        .clone()
        .ok_or(CommandError::Request("not connected yet".to_string()));
}

#[tauri::command]
pub async fn playlists(state: State<'_, AppState>) -> Result<Vec<Playlist>, CommandError> {
    let proxy = current_proxy(&state).await?;
    let items = PlaybackManager::new(&proxy)
        .playlists(false)
        .await
        .map_err(CommandError::request)?;
    return Ok(items.iter().map(Playlist::from_item).collect());
}

// the steps of a command, for the step controls. runs nothing
#[tauri::command]
pub fn parse_command(command: String) -> Result<Vec<StepView>, CommandError> {
    return steps::parse(&command).map_err(CommandError::request);
}

// the tracks after each step of a command. never changes anything on spotify.
// null if a newer request came in
#[tauri::command]
pub async fn preview(
    state: State<'_, AppState>,
    command: String,
) -> Result<Option<PipelineResult>, CommandError> {
    let proxy = current_proxy(&state).await?;
    return state
        .pipeline
        .run(&PlaybackManager::new(&proxy), &command)
        .await
        .map_err(CommandError::request);
}

#[derive(Debug, Serialize)]
pub struct Features {
    tempo: Option<f64>,
    energy: Option<f64>,
}

// by uri. tracks without audio features are left out
#[tauri::command]
pub async fn audio_features(
    state: State<'_, AppState>,
    uris: Vec<String>,
) -> Result<HashMap<String, Features>, CommandError> {
    let proxy = current_proxy(&state).await?;
    let found = PlaybackManager::new(&proxy)
        .audio_features(&uris)
        .await
        .map_err(CommandError::request)?;
    return Ok(found
        .into_iter()
        .map(|(uri, f)| {
            let features = Features {
                tempo: f["tempo"].as_f64(),
                energy: f["energy"].as_f64(),
            };
            return (uri, features);
        })
        .collect());
}

#[tauri::command]
pub async fn item_info(state: State<'_, AppState>, uri: String) -> Result<Info, CommandError> {
    let proxy = current_proxy(&state).await?;
    return info::item(&PlaybackManager::new(&proxy), &uri)
        .await
        .map_err(CommandError::request);
}

// null = no active device
#[tauri::command]
pub async fn player(state: State<'_, AppState>) -> Result<Option<Player>, CommandError> {
    let proxy = current_proxy(&state).await?;
    return player::status(&PlaybackManager::new(&proxy))
        .await
        .map_err(CommandError::request);
}

#[tauri::command]
pub async fn player_devices(state: State<'_, AppState>) -> Result<Vec<Device>, CommandError> {
    let proxy = current_proxy(&state).await?;
    return player::devices(&PlaybackManager::new(&proxy))
        .await
        .map_err(CommandError::request);
}

#[tauri::command]
pub async fn up_next(state: State<'_, AppState>) -> Result<Vec<Row>, CommandError> {
    let proxy = current_proxy(&state).await?;
    return player::up_next(&PlaybackManager::new(&proxy))
        .await
        .map_err(CommandError::request);
}

#[tauri::command]
pub async fn recently_played(state: State<'_, AppState>) -> Result<Vec<Row>, CommandError> {
    let proxy = current_proxy(&state).await?;
    return player::recent(&PlaybackManager::new(&proxy))
        .await
        .map_err(CommandError::request);
}

#[tauri::command]
pub async fn player_action(
    state: State<'_, AppState>,
    action: PlayerAction,
) -> Result<(), CommandError> {
    let proxy = current_proxy(&state).await?;
    return player::act(&PlaybackManager::new(&proxy), &action)
        .await
        .map_err(CommandError::request);
}

#[tauri::command]
pub async fn play_tracks(
    state: State<'_, AppState>,
    uris: Vec<String>,
    first: usize,
) -> Result<(), CommandError> {
    let proxy = current_proxy(&state).await?;
    return player::play(&PlaybackManager::new(&proxy), uris, first)
        .await
        .map_err(CommandError::request);
}

#[tauri::command]
pub async fn queue_tracks(
    state: State<'_, AppState>,
    uris: Vec<String>,
) -> Result<(), CommandError> {
    let proxy = current_proxy(&state).await?;
    return player::queue(&PlaybackManager::new(&proxy), &uris)
        .await
        .map_err(CommandError::request);
}

// with local, the playlist is only in spt until its changes are pushed
#[tauri::command]
pub async fn save_playlist(
    state: State<'_, AppState>,
    name: String,
    uris: Vec<String>,
    public: bool,
    local: bool,
) -> Result<(), CommandError> {
    let proxy = current_proxy(&state).await?;
    let create = PlaylistChange::Create { name, public, uris };
    PlaylistManager::new(&proxy)
        .change(&create, local)
        .await
        .map_err(CommandError::request)?;
    return Ok(());
}

// with local, the change is only in spt until it is pushed
#[tauri::command]
pub async fn add_to_playlist(
    state: State<'_, AppState>,
    playlist: String,
    uris: Vec<String>,
    local: bool,
) -> Result<(), CommandError> {
    let proxy = current_proxy(&state).await?;
    let add = PlaylistChange::Add {
        playlist: playlist.clone(),
        uris,
    };
    let result = PlaylistManager::new(&proxy).change(&add, local).await;
    state.pipeline.forget().await; // it can have the playlist's old tracks
    return match result {
        Ok(_) => Ok(()),
        Err(e) => Err(CommandError::request(e.replace(&playlist, "the playlist"))),
    };
}

// the next preview asks for everything again
#[tauri::command]
pub async fn forget_tracks(state: State<'_, AppState>) -> Result<(), CommandError> {
    state.pipeline.forget().await;
    return Ok(());
}

#[tauri::command]
pub async fn pending_changes(state: State<'_, AppState>) -> Result<Vec<Pending>, CommandError> {
    let proxy = current_proxy(&state).await?;
    return changes::pending(&PlaylistManager::new(&proxy))
        .await
        .map_err(CommandError::request);
}

#[tauri::command]
pub async fn push_changes(state: State<'_, AppState>, uri: String) -> Result<Pushed, CommandError> {
    let proxy = current_proxy(&state).await?;
    let result = changes::push(&PlaylistManager::new(&proxy), &uri).await;
    state.pipeline.forget().await; // it can have the playlist's old tracks
    return result.map_err(CommandError::request);
}

#[tauri::command]
pub async fn discard_changes(state: State<'_, AppState>, uri: String) -> Result<(), CommandError> {
    let proxy = current_proxy(&state).await?;
    let result = changes::discard(&PlaylistManager::new(&proxy), &uri).await;
    state.pipeline.forget().await;
    return result.map_err(CommandError::request);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::TestDir;
    use tauri::async_runtime::block_on;

    #[test]
    fn errors_have_a_kind() {
        let down = CommandError::ServerDown("http://x".to_string());
        assert_eq!(
            serde_json::to_value(down).unwrap(),
            serde_json::json!({"kind": "serverDown", "message": "no answer from http://x"})
        );
        let settings = CommandError::from(SettingsError::ServerUrl("x".to_string()));
        assert_eq!(serde_json::to_value(settings).unwrap()["kind"], "settings");
        let request = CommandError::request("Error: can't".to_string());
        assert_eq!(request.to_string(), "can't");
    }

    // port 1 is reserved, nothing listens there
    #[test]
    fn server_down() {
        let result = block_on(connect_to("http://127.0.0.1:1"));
        assert!(matches!(result, Err(CommandError::ServerDown(_))));
    }

    #[test]
    fn settings_changes_keep_other_fields() {
        let dir = TestDir::new("change");
        let state = AppState::default();
        block_on(async {
            change_settings(&state, &dir.0, |s| s.theme = "Iris".to_string())
                .await
                .unwrap();
            change_settings(&state, &dir.0, |s| s.server_url = "http://x".to_string())
                .await
                .unwrap();
        });
        let settings = Settings::load(&dir.0).unwrap();
        assert_eq!(
            (settings.theme.as_str(), settings.server_url.as_str()),
            ("Iris", "http://x")
        );
    }
}
