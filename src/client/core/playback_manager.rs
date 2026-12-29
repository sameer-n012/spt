use crate::client::cli::eval::PlayerApi;
use crate::client::core::items::Item;
use crate::client::core::playlist_manager::{PlaylistChange, PlaylistManager, SyncOp};
use crate::client::core::search_manager::SearchManager;
use crate::client::local_api_proxy::ApiProxy;
use crate::util::errors::ApiError;
use crate::util::uri_helper::is_local_playlist;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

pub const NO_DEVICE: &str = "No active device. Pick one with `devices` and `device <name>` \
    (right after `device`, wait a moment and retry).";
pub const REFUSED: &str = "Spotify refused the command (e.g. already playing/paused).";

fn player_error(err: &ApiError) -> String {
    match err {
        ApiError::ResponseError404 => NO_DEVICE.to_string(),
        ApiError::ResponseError403 => REFUSED.to_string(),
        _ => format!("Error: {}", err),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayRequest {
    // these tracks/episodes in this order, starting at uris[first]
    Items { uris: Vec<String>, first: usize },
    // a playlist, album, artist or show, starting at one of its items (None = the start).
    // local playlists are not known to spotify - play their items
    Context { uri: String, item: Option<String> },
}

impl PlayRequest {
    fn body(&self) -> Result<Value, String> {
        return match self {
            PlayRequest::Items { uris, first } if *first < uris.len() => {
                Ok(json!({"uris": uris, "offset": {"position": first}}))
            }
            PlayRequest::Items { .. } => Err("Error: nothing to play".to_string()),
            PlayRequest::Context { uri, .. } if is_local_playlist(uri) => Err(format!(
                "Error: Spotify can't play {}, it is not pushed yet",
                uri
            )),
            PlayRequest::Context { uri, item: None } => Ok(json!({"context_uri": uri})),
            PlayRequest::Context {
                uri,
                item: Some(item),
            } => Ok(json!({"context_uri": uri, "offset": {"uri": item}})),
        };
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveDevice {
    pub id: Option<String>, // restricted devices have none
    pub name: String,
    pub volume: Option<u8>, // None = can't be set from here
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Repeat {
    Off,
    One, // the current track
    All, // the playlist, etc
}

impl Repeat {
    pub fn find(name: &str) -> Result<Repeat, String> {
        return match name.to_lowercase().as_str() {
            "off" => Ok(Repeat::Off),
            "one" => Ok(Repeat::One),
            "all" => Ok(Repeat::All),
            _ => Err(format!(
                "Error: can't repeat `{}`, use off, one or all",
                name
            )),
        };
    }

    pub fn toggled(self) -> Repeat {
        return match self {
            Repeat::Off => Repeat::All,
            _ => Repeat::Off,
        };
    }

    fn state(self) -> &'static str {
        return match self {
            Repeat::Off => "off",
            Repeat::One => "track",
            Repeat::All => "context",
        };
    }

    fn from_state(state: Option<&str>) -> Repeat {
        return match state {
            Some("track") => Repeat::One,
            Some("context") => Repeat::All,
            _ => Repeat::Off,
        };
    }

    fn message(self) -> String {
        return match self {
            Repeat::Off => "Repeat is off.",
            Repeat::One => "Repeating the current track.",
            Repeat::All => "Repeating all.",
        }
        .to_string();
    }
}

#[derive(Debug, Clone)]
pub struct PlayerStatus {
    pub item: Option<Item>, // None for ads
    pub is_playing: bool,
    pub shuffle: bool, // spotify's own, it changes the order of what plays
    pub repeat: Repeat,
    pub progress_ms: u64,
    pub device: Option<ActiveDevice>,
}

impl PlayerStatus {
    fn from_json(json: &Value) -> Self {
        let device = &json["device"];
        return PlayerStatus {
            item: Item::from_json(&json["item"]),
            is_playing: json["is_playing"].as_bool().unwrap_or(false),
            shuffle: json["shuffle_state"].as_bool().unwrap_or(false),
            repeat: Repeat::from_state(json["repeat_state"].as_str()),
            progress_ms: json["progress_ms"].as_u64().unwrap_or(0),
            device: device["name"].as_str().map(|name| ActiveDevice {
                id: device["id"].as_str().map(String::from),
                name: name.to_string(),
                volume: device["volume_percent"]
                    .as_u64()
                    .and_then(|v| u8::try_from(v).ok()),
            }),
        };
    }
}

#[derive(Debug)]
pub struct PlaybackManager<'a> {
    api_manager: &'a ApiProxy,
}

impl<'a> PlaybackManager<'a> {
    pub fn new(api_manager: &'a ApiProxy) -> Self {
        return PlaybackManager { api_manager };
    }

    pub async fn play(&self) -> Result<String, String> {
        let res = self
            .api_manager
            .put("api/spt-fwd/me/player/play", None, None)
            .await;

        if let Ok((status, _)) = &res {
            if status.as_u16() == 200 || status.as_u16() == 204 {
                return Ok("Now Playing.".to_string());
            } else if status.as_u16() == 401 || status.as_u16() == 403 {
                return Err("User not authorized".to_string());
            } else if status.as_u16() == 429 {
                return Err("Rate limit exceeded".to_string());
            } else {
                return Err(format!("Error: {}", status));
            }
        } else if let Err(err) = &res {
            return Err(player_error(err));
        }

        return Err("Unknown error.".to_string());
    }

    pub async fn pause(&self) -> Result<String, String> {
        let res = self
            .api_manager
            .put("api/spt-fwd/me/player/pause", None, None)
            .await;

        if let Ok((status, _)) = &res {
            if status.as_u16() == 200 || status.as_u16() == 204 {
                return Ok("Now Paused.".to_string());
            } else if status.as_u16() == 401 || status.as_u16() == 403 {
                return Err("User not authorized".to_string());
            } else if status.as_u16() == 429 {
                return Err("Rate limit exceeded".to_string());
            } else {
                return Err(format!("Error: {}", status));
            }
        } else if let Err(err) = &res {
            return Err(player_error(err));
        }

        return Err("Unknown error.".to_string());
    }

    pub async fn next(&self, n: u8) -> Result<String, String> {
        let mut results = Vec::with_capacity(n as usize);

        for _ in 0..n {
            let res = self
                .api_manager
                .post("api/spt-fwd/me/player/next", None, None)
                .await;
            results.push(res);
        }

        let mut output = Vec::new();

        let all_failed = results
            .iter()
            .filter(|res| match res {
                Ok((status, _)) => match status.as_u16() {
                    200 => false,
                    204 => false,
                    401 | 403 => {
                        output.push("User not authorized".to_string());
                        true
                    }
                    429 => {
                        output.push("Rate limit exceeded".to_string());
                        true
                    }
                    _ => {
                        output.push(format!("Error: {}", status));
                        true
                    }
                },
                Err(err) => {
                    output.push(player_error(err));
                    true
                }
            })
            .count() as u8;

        output.insert(
            0,
            format!(
                "Skipped {} track{}.",
                n - all_failed,
                if n - all_failed != 1 { "s" } else { "" }
            ),
        );

        if all_failed > 0 {
            return Err(output.join("\n"));
        }
        return Ok(output.join("\n"));
    }

    pub async fn previous(&self, n: u8) -> Result<String, String> {
        let mut results = Vec::with_capacity(n as usize);

        for _ in 0..n {
            let res = self
                .api_manager
                .post("api/spt-fwd/me/player/previous", None, None)
                .await;
            results.push(res);
        }

        let mut output = Vec::new();

        let all_failed = results
            .iter()
            .filter(|res| match res {
                Ok((status, _)) => match status.as_u16() {
                    200 => false,
                    204 => false,
                    401 | 403 => {
                        output.push("User not authorized".to_string());
                        true
                    }
                    429 => {
                        output.push("Rate limit exceeded".to_string());
                        true
                    }
                    _ => {
                        output.push(format!("Error: {}", status));
                        true
                    }
                },
                Err(err) => {
                    output.push(player_error(err));
                    true
                }
            })
            .count() as u8;

        output.insert(
            0,
            format!(
                "Rewinded {} track{}.",
                n - all_failed,
                if n - all_failed != 1 { "s" } else { "" }
            ),
        );

        if all_failed > 0 {
            return Err(output.join("\n"));
        }
        return Ok(output.join("\n"));
    }

    pub async fn set_volume(&self, level: u8) -> Result<String, String> {
        let mut params = HashMap::new();
        params.insert("volume_percent".to_string(), level.to_string());

        let res = self
            .api_manager
            .put("api/spt-fwd/me/player/volume", None, Some(params))
            .await;

        if let Ok((status, _)) = &res {
            if status.as_u16() == 200 || status.as_u16() == 204 {
                return Ok(format!("Volume set to {}%.", level));
            } else if status.as_u16() == 401 || status.as_u16() == 403 {
                return Err("User not authorized".to_string());
            } else if status.as_u16() == 429 {
                return Err("Rate limit exceeded".to_string());
            } else {
                return Err(format!("Error: {}", status));
            }
        } else if let Err(err) = &res {
            return Err(player_error(err));
        }

        return Err("Unknown error.".to_string());
    }

    pub async fn get_volume(&self) -> Result<String, String> {
        let res = self.api_manager.get("api/spt-fwd/me/player", None).await;

        if let Ok((status, json)) = &res {
            if status.as_u16() == 200 {
                return Ok(format!(
                    "Volume: {}% ({})",
                    json["device"]["volume_percent"],
                    json["device"]["name"].as_str().unwrap_or("null"),
                ));
            } else if status.as_u16() == 204 {
                return Err("No active device.".to_string());
            } else if status.as_u16() == 401 || status.as_u16() == 403 {
                return Err("User not authorized".to_string());
            } else if status.as_u16() == 429 {
                return Err("Rate limit exceeded".to_string());
            }
        } else if let Err(err) = &res {
            return Err(format!("Error: {}", err));
        }

        return Err("Unknown error.".to_string());
    }

    pub async fn start(&self, request: &PlayRequest) -> Result<(), String> {
        let body = request.body()?;
        self.api_manager
            .put("api/spt-fwd/me/player/play", Some(body), None)
            .await
            .map_err(|e| player_error(&e))?;
        return Ok(());
    }

    pub async fn seek(&self, position_ms: u64) -> Result<(), String> {
        let params = HashMap::from([("position_ms".to_string(), position_ms.to_string())]);
        self.api_manager
            .put("api/spt-fwd/me/player/seek", None, Some(params))
            .await
            .map_err(|e| player_error(&e))?;
        return Ok(());
    }

    pub async fn set_shuffle(&self, on: bool) -> Result<(), String> {
        let params = HashMap::from([("state".to_string(), on.to_string())]);
        self.api_manager
            .put("api/spt-fwd/me/player/shuffle", None, Some(params))
            .await
            .map_err(|e| player_error(&e))?;
        return Ok(());
    }

    pub async fn set_repeat(&self, repeat: Repeat) -> Result<(), String> {
        let params = HashMap::from([("state".to_string(), repeat.state().to_string())]);
        self.api_manager
            .put("api/spt-fwd/me/player/repeat", None, Some(params))
            .await
            .map_err(|e| player_error(&e))?;
        return Ok(());
    }

    // None turns it on or off
    pub async fn repeat(&self, repeat: Option<Repeat>) -> Result<String, String> {
        let repeat = match repeat {
            Some(repeat) => repeat,
            None => {
                let status = self.status().await?.ok_or(NO_DEVICE.to_string())?;
                status.repeat.toggled()
            }
        };
        self.set_repeat(repeat).await?;
        return Ok(repeat.message());
    }

    // None = no active device
    pub async fn status(&self) -> Result<Option<PlayerStatus>, String> {
        let params = HashMap::from([("additional_types".to_string(), "track,episode".to_string())]);
        let (status, json) = self
            .api_manager
            .get("api/spt-fwd/me/player", Some(params))
            .await
            .map_err(|e| player_error(&e))?;
        if status.as_u16() == 204 {
            return Ok(None);
        }
        return Ok(Some(PlayerStatus::from_json(&json)));
    }

    async fn get_json(
        &self,
        endpoint: &str,
        params: Option<HashMap<String, String>>,
    ) -> Result<Value, String> {
        return self
            .api_manager
            .get(endpoint, params)
            .await
            .map(|(_, json)| json)
            .map_err(|e| player_error(&e));
    }
}

impl PlayerApi for PlaybackManager<'_> {
    async fn now(&self) -> Result<Vec<Item>, String> {
        let params = HashMap::from([("additional_types".to_string(), "track,episode".to_string())]);
        let json = self
            .get_json("api/spt-fwd/me/player/currently-playing", Some(params))
            .await?;
        return Ok(Item::from_json(&json["item"]).into_iter().collect());
    }

    async fn recent(&self, n: u8) -> Result<Vec<Item>, String> {
        let params = HashMap::from([("limit".to_string(), n.to_string())]);
        let json = self
            .get_json("api/spt-fwd/me/player/recently-played", Some(params))
            .await?;
        return Ok(json["items"]
            .as_array()
            .unwrap_or(&vec![])
            .iter()
            .filter_map(|item| Item::from_json(&item["track"]))
            .collect());
    }

    async fn queue(&self) -> Result<Vec<Item>, String> {
        let json = self.get_json("api/spt-fwd/me/player/queue", None).await?;
        return Ok(Item::from_array(&json["queue"]));
    }

    async fn devices(&self) -> Result<Vec<Item>, String> {
        let json = self.get_json("api/spt-fwd/me/player/devices", None).await?;
        return Ok(json["devices"]
            .as_array()
            .unwrap_or(&vec![])
            .iter()
            .filter_map(|d| {
                d["id"]
                    .as_str()
                    .map(|id| Item::new(&format!("device:{}", id), Some(d.clone())))
            })
            .collect());
    }

    async fn queue_add(&self, uris: &[String]) -> Result<String, String> {
        for (i, uri) in uris.iter().enumerate() {
            let params = HashMap::from([("uri".to_string(), uri.clone())]);
            if let Err(e) = self
                .api_manager
                .post("api/spt-fwd/me/player/queue", None, Some(params))
                .await
            {
                return Err(format!(
                    "{} (queued {} of {})",
                    player_error(&e),
                    i,
                    uris.len()
                ));
            }
        }
        return Ok(format!(
            "Added {} item{} to queue.",
            uris.len(),
            if uris.len() != 1 { "s" } else { "" }
        ));
    }

    async fn transfer(&self, device_id: &str, name: &str) -> Result<String, String> {
        self.api_manager
            .put(
                "api/spt-fwd/me/player",
                Some(json!({"device_ids": [device_id]})),
                None,
            )
            .await
            .map_err(|e| player_error(&e))?;
        return Ok(format!("Changing playback device to {}", name));
    }

    async fn action(&self, name: &str, args: &[String]) -> Result<String, String> {
        let count = |default: u8| {
            args.first()
                .and_then(|s| s.parse::<u8>().ok())
                .unwrap_or(default)
        };
        match name {
            "play" => self.play().await,
            "pause" => self.pause().await,
            "next" => self.next(count(1)).await,
            "previous" => self.previous(count(1)).await,
            "volume" => {
                if args.is_empty() {
                    self.get_volume().await
                } else {
                    let level = args.first().and_then(|s| s.parse::<u8>().ok());
                    match level {
                        Some(level) if level <= 100 => self.set_volume(level).await,
                        _ => Err("Volume level must be between 0 and 100".to_string()),
                    }
                }
            }
            "repeat" => match args {
                [] => self.repeat(None).await,
                [mode] => self.repeat(Some(Repeat::find(mode)?)).await,
                _ => Err("Error: repeat takes one of off, one or all".to_string()),
            },
            _ => Err(format!("Error: unknown command `{}`", name)),
        }
    }

    async fn lookup(&self, uri: &str) -> Result<Item, String> {
        return SearchManager::new(self.api_manager).lookup(uri).await;
    }

    async fn search(&self, query: &str, types: &[String], n: u8) -> Result<Vec<Item>, String> {
        return SearchManager::new(self.api_manager)
            .search(query, types, n)
            .await;
    }

    async fn expand(&self, uri: &str) -> Result<Vec<Item>, String> {
        return PlaylistManager::new(self.api_manager).items(uri).await;
    }

    async fn playlists(&self, ours: bool) -> Result<Vec<Item>, String> {
        return PlaylistManager::new(self.api_manager).playlists(ours).await;
    }

    async fn sync(&self, op: &SyncOp, playlists: Option<&[String]>) -> Result<String, String> {
        return PlaylistManager::new(self.api_manager)
            .sync(op, playlists)
            .await;
    }

    async fn playlist(&self, change: &PlaylistChange, local: bool) -> Result<String, String> {
        return PlaylistManager::new(self.api_manager)
            .change(change, local)
            .await;
    }

    async fn play_stats(&self, uris: &[String]) -> Result<HashMap<String, Value>, String> {
        return SearchManager::new(self.api_manager).play_stats(uris).await;
    }

    async fn audio_features(&self, uris: &[String]) -> Result<HashMap<String, Value>, String> {
        return SearchManager::new(self.api_manager)
            .audio_features(uris)
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_request_bodies() {
        let a = "spotify:track:a".to_string();
        let items = |first| PlayRequest::Items {
            uris: vec![a.clone(), a.clone()],
            first,
        };
        assert_eq!(
            items(1).body().unwrap(),
            json!({"uris": [a, a], "offset": {"position": 1}})
        );
        assert!(items(2).body().is_err());

        let context = |uri: &str, item: Option<&String>| PlayRequest::Context {
            uri: uri.to_string(),
            item: item.cloned(),
        };
        assert_eq!(
            context("spotify:album:x", None).body().unwrap(),
            json!({"context_uri": "spotify:album:x"})
        );
        assert_eq!(
            context("spotify:playlist:p", Some(&a)).body().unwrap(),
            json!({"context_uri": "spotify:playlist:p", "offset": {"uri": a}})
        );
        assert!(context("spt:playlist:1", None).body().is_err());
    }

    #[test]
    fn player_status_from_json() {
        let status = PlayerStatus::from_json(&json!({
            "is_playing": true, "progress_ms": 1500, "shuffle_state": true,
            "item": {"uri": "spotify:track:a", "name": "A"},
            "device": {"id": "d", "name": "Phone", "volume_percent": 40}
        }));
        assert_eq!(status.item.unwrap().id, "spotify:track:a");
        assert!(status.is_playing && status.shuffle);
        assert_eq!(status.repeat, Repeat::Off);
        assert_eq!(status.progress_ms, 1500);
        let device = status.device.unwrap();
        assert_eq!((device.id.as_deref(), device.volume), (Some("d"), Some(40)));

        let status = PlayerStatus::from_json(&json!({
            "is_playing": true, "progress_ms": null, "item": null,
            "device": {"id": null, "name": "TV", "volume_percent": null}
        }));
        assert!(status.item.is_none());
        assert_eq!(status.progress_ms, 0);
        let device = status.device.unwrap();
        assert_eq!((device.id, device.volume), (None, None));
    }

    #[test]
    fn repeat_modes() {
        for name in ["off", "one", "all"] {
            let repeat = Repeat::find(name).unwrap();
            assert_eq!(Repeat::from_state(Some(repeat.state())), repeat);
            assert_eq!(serde_json::to_value(repeat).unwrap(), name);
        }
        assert_eq!(Repeat::find("ONE").unwrap(), Repeat::One);
        assert!(Repeat::find("track").is_err());
        let toggled = [Repeat::Off, Repeat::One, Repeat::All].map(Repeat::toggled);
        assert_eq!(toggled, [Repeat::All, Repeat::Off, Repeat::Off]);
    }

    #[test]
    fn player_error_messages() {
        assert!(player_error(&ApiError::ResponseError404).starts_with("No active device"));
        assert!(player_error(&ApiError::ResponseError403).starts_with("Spotify refused"));
        assert_eq!(
            player_error(&ApiError::ResponseError429),
            format!("Error: {}", ApiError::ResponseError429)
        );
    }
}
