use crate::client::cli::eval::PlayerApi;
use crate::client::core::items::Item;
use crate::client::core::playlist_manager::{PlaylistChange, PlaylistManager, SyncOp};
use crate::client::core::search_manager::SearchManager;
use crate::client::local_api_proxy::ApiProxy;
use crate::util::errors::ApiError;
use serde_json::{json, Value};
use std::collections::HashMap;

// player commands
// spotify's 404/403 usually mean no active device / command not allowed now
fn player_error(err: &ApiError) -> String {
    match err {
        ApiError::ResponseError404 => {
            "No active device. Pick one with `devices` and `device <name>` \
            (right after `device`, wait a moment and retry)."
                .to_string()
        }
        ApiError::ResponseError403 => {
            "Spotify refused the command (e.g. already playing/paused).".to_string()
        }
        _ => format!("Error: {}", err),
    }
}

#[derive(Debug)]
pub struct PlaybackManager<'a> {
    api_manager: &'a mut ApiProxy,
}

impl<'a> PlaybackManager<'a> {
    pub fn new(api_manager: &'a mut ApiProxy) -> Self {
        return PlaybackManager { api_manager };
    }

    pub async fn play(&self) -> Result<String, String> {
        let res = self
            .api_manager
            .put("api/spt-fwd/me/player/play", None, None)
            .await;

        if res.is_ok() {
            let (status, _) = res.unwrap();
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

        if res.is_ok() {
            let (status, _) = res.unwrap();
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

        if res.is_ok() {
            let (status, _) = res.unwrap();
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

        if res.is_ok() {
            let (status, json) = res.unwrap();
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
        } else if res.is_err() {
            return Err(format!("Error: {}", res.unwrap_err()));
        }

        return Err("Unknown error.".to_string());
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
    async fn now(&mut self) -> Result<Vec<Item>, String> {
        let params = HashMap::from([("additional_types".to_string(), "track,episode".to_string())]);
        let json = self
            .get_json("api/spt-fwd/me/player/currently-playing", Some(params))
            .await?;
        return Ok(Item::from_json(&json["item"]).into_iter().collect());
    }

    async fn recent(&mut self, n: u8) -> Result<Vec<Item>, String> {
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

    async fn queue(&mut self) -> Result<Vec<Item>, String> {
        let json = self.get_json("api/spt-fwd/me/player/queue", None).await?;
        return Ok(Item::from_array(&json["queue"]));
    }

    async fn devices(&mut self) -> Result<Vec<Item>, String> {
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

    async fn queue_add(&mut self, uris: &[String]) -> Result<String, String> {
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

    async fn transfer(&mut self, device_id: &str, name: &str) -> Result<String, String> {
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

    async fn action(&mut self, name: &str, args: &[String]) -> Result<String, String> {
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
            _ => Err(format!("Error: unknown command `{}`", name)),
        }
    }

    async fn lookup(&mut self, uri: &str) -> Result<Item, String> {
        return SearchManager::new(self.api_manager).lookup(uri).await;
    }

    async fn search(&mut self, query: &str, types: &[String], n: u8) -> Result<Vec<Item>, String> {
        return SearchManager::new(self.api_manager)
            .search(query, types, n)
            .await;
    }

    async fn expand(&mut self, uri: &str) -> Result<Vec<Item>, String> {
        return PlaylistManager::new(self.api_manager).items(uri).await;
    }

    async fn playlists(&mut self, ours: bool) -> Result<Vec<Item>, String> {
        return PlaylistManager::new(self.api_manager).playlists(ours).await;
    }

    async fn sync(&mut self, op: &SyncOp, playlists: Option<&[String]>) -> Result<String, String> {
        return PlaylistManager::new(self.api_manager)
            .sync(op, playlists)
            .await;
    }

    async fn playlist(&mut self, change: &PlaylistChange, local: bool) -> Result<String, String> {
        return PlaylistManager::new(self.api_manager)
            .change(change, local)
            .await;
    }

    async fn play_stats(&mut self, uris: &[String]) -> Result<HashMap<String, Value>, String> {
        return SearchManager::new(self.api_manager).play_stats(uris).await;
    }

    async fn audio_features(&mut self, uris: &[String]) -> Result<HashMap<String, Value>, String> {
        return SearchManager::new(self.api_manager)
            .audio_features(uris)
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
