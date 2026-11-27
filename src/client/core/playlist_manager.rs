use crate::client::core::items::Item;
use crate::client::local_api_proxy::ApiProxy;
use crate::util::errors::ApiError;
use crate::util::uri_helper::{get_id_from_uri, get_uri_type, is_local_playlist, UriType};
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaylistChange {
    Create {
        name: String,
        public: bool,
        uris: Vec<String>,
    },
    Add {
        playlist: String,
        uris: Vec<String>,
    },
    Remove {
        playlist: String,
        uris: Vec<String>,
    },
    Dedupe {
        playlist: String,
    },
    Delete {
        playlist: String,
    },
}

#[derive(Debug)]
pub struct PlaylistManager<'a> {
    api_manager: &'a mut ApiProxy,
}

impl<'a> PlaylistManager<'a> {
    pub fn new(api_manager: &'a mut ApiProxy) -> Self {
        return PlaylistManager { api_manager };
    }

    pub fn playlists(&self) {
        // self.api_manager.get("api/spt-fwd/me/playlists", None);
    }

    pub async fn items(&self, uri: &str) -> Result<Vec<Item>, String> {
        let id = get_id_from_uri(uri).ok_or(format!("Error: bad uri {}", uri))?;
        let endpoint = match get_uri_type(uri) {
            UriType::Playlist => format!("api/spt-fwd/playlists/{}/items", id),
            UriType::Album => format!("api/spt-fwd/albums/{}/tracks", id),
            _ => return Err(format!("Error: {} is not a playlist or album", uri)),
        };
        let (_, json) = self
            .api_manager
            .get(&endpoint, None)
            .await
            .map_err(|e| format!("Error: couldn't get {}: {}", uri, e))?;
        return Ok(Item::from_array(&json["items"]));
    }

    // with local true, server changes only its DB copy and logs the change for push
    pub async fn change(&self, change: &PlaylistChange, local: bool) -> Result<String, String> {
        let message = self.send_change(change, local).await?;
        if local {
            return Ok(format!("{} (local, not pushed)", message));
        }
        return Ok(message);
    }

    async fn send_change(&self, change: &PlaylistChange, local: bool) -> Result<String, String> {
        match change {
            PlaylistChange::Create { name, public, uris } => {
                let body = json!({ "name": name, "public": public, "uris": uris, "local": local });
                let json = self.send(true, "", body, "new playlist").await?;
                return Ok(format!(
                    "Created {} playlist \"{}\" with {} ({}).",
                    if *public { "public" } else { "private" },
                    name,
                    count(uris.len()),
                    json["uri"].as_str().unwrap_or("unknown uri")
                ));
            }
            PlaylistChange::Add { playlist, uris } => {
                let path = format!("{}/items", playlist_id(playlist)?);
                let body = json!({ "uris": uris, "local": local });
                self.send(true, &path, body, playlist).await?;
                return Ok(format!("Added {} to {}.", count(uris.len()), playlist));
            }
            PlaylistChange::Remove { playlist, uris } => {
                let path = format!("{}/items", playlist_id(playlist)?);
                let body = json!({ "uris": uris, "local": local });
                let json = self.send(false, &path, body, playlist).await?;
                let n = json["removed"].as_u64().unwrap_or(0) as usize;
                return Ok(format!(
                    "Removed every copy of {} from {}.",
                    count(n),
                    playlist
                ));
            }
            PlaylistChange::Dedupe { playlist } => {
                let path = format!("{}/dedupe", playlist_id(playlist)?);
                let body = json!({ "local": local });
                let json = self.send(true, &path, body, playlist).await?;
                let n = json["removed"].as_u64().unwrap_or(0) as usize;
                return Ok(format!(
                    "Removed {} repeated {} from {}.",
                    n,
                    if n == 1 { "copy" } else { "copies" },
                    playlist
                ));
            }
            PlaylistChange::Delete { playlist } => {
                let path = playlist_id(playlist)?;
                let body = json!({ "local": local });
                self.send(false, &path, body, playlist).await?;
                return Ok(format!("Deleted {}.", playlist));
            }
        }
    }

    // POST/DELETE api/spt/playlists/<path>
    async fn send(&self, post: bool, path: &str, body: Value, what: &str) -> Result<Value, String> {
        let endpoint = format!("api/spt/playlists/{}", path);
        let res = if post {
            self.api_manager.post(&endpoint, Some(body), None).await
        } else {
            self.api_manager.delete(&endpoint, Some(body), None).await
        };
        return res
            .map(|(_, json)| json)
            .map_err(|e| change_error(&e, what));
    }
}

fn playlist_id(uri: &str) -> Result<String, String> {
    if !matches!(get_uri_type(uri), UriType::Playlist) {
        return Err(format!("Error: {} is not a playlist uri", uri));
    }
    return get_id_from_uri(uri).ok_or(format!("Error: bad uri {}", uri));
}

fn count(n: usize) -> String {
    return format!("{} item{}", n, if n != 1 { "s" } else { "" });
}

fn change_error(err: &ApiError, what: &str) -> String {
    match err {
        ApiError::ResponseError409 if is_local_playlist(what) => format!(
            "Error: {} is a local playlist. Push it first, or use --local.",
            what
        ),
        ApiError::ResponseError409 => format!(
            "Error: {} has local changes that are not pushed yet. Push or discard them first.",
            what
        ),
        ApiError::ResponseError403 => format!(
            "Error: Spotify refused to change {} (not your playlist?).",
            what
        ),
        ApiError::ResponseError404 => format!("Error: {} not found.", what),
        _ => format!("Error: couldn't change {}: {}", what, err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_and_ids() {
        assert!(change_error(&ApiError::ResponseError409, "p").contains("not pushed"));
        assert!(change_error(&ApiError::ResponseError409, "spt:playlist:1").contains("Push it"));
        assert_eq!(playlist_id("spt:playlist:1"), Ok("1".to_string()));
        assert!(change_error(&ApiError::ResponseError403, "p").contains("not your playlist"));
        assert_eq!(playlist_id("spotify:playlist:abc"), Ok("abc".to_string()));
        assert!(playlist_id("spotify:album:abc").is_err());
        assert_eq!(count(1), "1 item");
        assert_eq!(count(2), "2 items");
    }
}
