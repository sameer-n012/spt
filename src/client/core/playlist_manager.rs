use crate::client::core::items::Item;
use crate::client::local_api_proxy::ApiProxy;
use crate::util::errors::ApiError;
use crate::util::uri_helper::{get_id_from_uri, get_uri_type, is_local_playlist, UriType};
use serde_json::{json, Value};
use std::collections::HashMap;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncOp {
    Push { ours: bool },
    Pending,
    Discard,
}

#[derive(Debug)]
pub struct PlaylistManager<'a> {
    api_manager: &'a ApiProxy,
}

impl<'a> PlaylistManager<'a> {
    pub fn new(api_manager: &'a ApiProxy) -> Self {
        return PlaylistManager { api_manager };
    }

    // the user's spotify playlists, then the local ones that are not pushed yet
    // with ours, only the playlists that the user owns
    pub async fn playlists(&self, ours: bool) -> Result<Vec<Item>, String> {
        let params = HashMap::from([("ours".to_string(), ours.to_string())]);
        let (_, json) = self
            .api_manager
            .get("api/spt-fwd/me/playlists", Some(params))
            .await
            .map_err(|e| format!("Error: couldn't get your playlists: {}", e))?;
        return Ok(Item::from_array(&json["items"]));
    }

    pub async fn items(&self, uri: &str) -> Result<Vec<Item>, String> {
        let id = get_id_from_uri(uri).ok_or(format!("Error: bad uri {}", uri))?;
        let endpoint = match get_uri_type(uri) {
            UriType::Playlist => format!("api/spt-fwd/playlists/{}/items", id),
            UriType::Album => format!("api/spt-fwd/albums/{}/tracks", id),
            UriType::Show => format!("api/spt-fwd/shows/{}/episodes", id),
            _ => return Err(format!("Error: {} is not a playlist, album or show", uri)),
        };
        let (_, json) = self
            .api_manager
            .get(&endpoint, None)
            .await
            .map_err(|e| format!("Error: couldn't get {}: {}", uri, e))?;
        return Ok(Item::from_array(&json["items"]));
    }

    // playlists none means every playlist with pending changes
    pub async fn sync(&self, op: &SyncOp, playlists: Option<&[String]>) -> Result<String, String> {
        let json = self.sync_json(op, playlists).await?;
        return match op {
            SyncOp::Push { .. } => push_message(&json),
            SyncOp::Pending => Ok(pending_message(&json)),
            SyncOp::Discard => Ok(discard_message(&json)),
        };
    }

    // the server's answer
    pub async fn sync_json(
        &self,
        op: &SyncOp,
        playlists: Option<&[String]>,
    ) -> Result<Value, String> {
        let (path, ours) = match op {
            SyncOp::Push { ours } => ("push", *ours),
            SyncOp::Pending => ("pending", false),
            SyncOp::Discard => ("discard", false),
        };
        let mut body = json!({ "ours": ours });
        if let Some(uris) = playlists {
            body["uris"] = json!(uris);
        }
        let endpoint = format!("api/spt/playlists/{}", path);
        let (_, json) = self
            .api_manager
            .post(&endpoint, Some(body), None)
            .await
            .map_err(|e| format!("Error: {} failed: {}", path, e))?;
        return Ok(json);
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

fn changes(n: u64) -> String {
    return format!("{} change{}", n, if n != 1 { "s" } else { "" });
}

fn push_message(json: &Value) -> Result<String, String> {
    let results = json["results"].as_array().cloned().unwrap_or_default();
    if results.is_empty() {
        return Ok("Nothing to push.".to_string());
    }
    let mut conflict = false;
    let lines: Vec<String> = results
        .iter()
        .map(|r| {
            let uri = r["uri"].as_str().unwrap_or("?");
            let (pushed, total) = (
                r["pushed"].as_u64().unwrap_or(0),
                r["total"].as_u64().unwrap_or(0),
            );
            if let Some(reason) = r["conflict"].as_str() {
                conflict = true;
                return format!(
                    "Error: {}: {}. {} of {} pushed, the rest stay pending.",
                    uri,
                    reason,
                    pushed,
                    changes(total)
                );
            }
            if total == 0 {
                return format!("{} has no pending changes.", uri);
            }
            if r["deleted"].as_bool() == Some(true) {
                return format!("Deleted {} on Spotify.", uri);
            }
            let target = r["new_uri"].as_str().unwrap_or(uri);
            let how = if r["replaced"].as_bool() == Some(true) {
                " (replaced the Spotify list with the local one)"
            } else if r["merged"].as_bool() == Some(true) {
                " (merged with remote changes)"
            } else {
                ""
            };
            let created = match r["new_uri"].as_str() {
                Some(_) => format!(" (created from {})", uri),
                None => String::new(),
            };
            return format!(
                "Pushed {} to {}{}{}.",
                changes(pushed),
                target,
                created,
                how
            );
        })
        .collect();
    let message = lines.join("\n");
    return if conflict { Err(message) } else { Ok(message) };
}

fn pending_message(json: &Value) -> String {
    let playlists = json["playlists"].as_array().cloned().unwrap_or_default();
    if playlists.is_empty() {
        return "No pending changes.".to_string();
    }
    return playlists
        .iter()
        .map(|p| {
            let list: Vec<String> = p["changes"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|c| {
                    let op = c["op"].as_str().unwrap_or("?");
                    match c["items"].as_u64() {
                        Some(n) => format!("{} {}", op, count(n as usize)),
                        None => op.to_string(),
                    }
                })
                .collect();
            let uri = p["uri"].as_str().unwrap_or("?");
            let name = match p["name"].as_str() {
                Some(name) => format!("\"{}\" ({})", name, uri),
                None => uri.to_string(),
            };
            format!("{}: {}", name, list.join(", "))
        })
        .collect::<Vec<_>>()
        .join("\n");
}

fn discard_message(json: &Value) -> String {
    let discarded = json["discarded"].as_array().cloned().unwrap_or_default();
    if discarded.is_empty() {
        return "Nothing to discard.".to_string();
    }
    return discarded
        .iter()
        .map(|d| {
            format!(
                "Discarded {} of {}.",
                changes(d["changes"].as_u64().unwrap_or(0)),
                d["uri"].as_str().unwrap_or("?")
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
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

    #[test]
    fn sync_messages() {
        let push = json!({ "results": [
            { "uri": "spt:playlist:2", "new_uri": "spotify:playlist:x", "pushed": 2, "total": 2 },
            { "uri": "spotify:playlist:y", "pushed": 1, "total": 1, "merged": true },
            { "uri": "spotify:playlist:z", "pushed": 1, "total": 1, "deleted": true },
        ]});
        assert_eq!(
            push_message(&push).unwrap(),
            "Pushed 2 changes to spotify:playlist:x (created from spt:playlist:2).\n\
             Pushed 1 change to spotify:playlist:y (merged with remote changes).\n\
             Deleted spotify:playlist:z on Spotify."
        );
        let conflict = json!({ "results": [
            { "uri": "spotify:playlist:y", "pushed": 1, "total": 3, "conflict": "nope" },
        ]});
        assert_eq!(
            push_message(&conflict).unwrap_err(),
            "Error: spotify:playlist:y: nope. 1 of 3 changes pushed, the rest stay pending."
        );
        assert_eq!(push_message(&json!({})).unwrap(), "Nothing to push.");

        let pending = json!({ "playlists": [{ "uri": "spt:playlist:2", "name": "Mix",
            "changes": [{ "op": "create", "items": 3 }, { "op": "dedupe", "items": null }] }]});
        assert_eq!(
            pending_message(&pending),
            "\"Mix\" (spt:playlist:2): create 3 items, dedupe"
        );
        let discard = json!({ "discarded": [{ "uri": "spt:playlist:2", "changes": 1 }] });
        assert_eq!(
            discard_message(&discard),
            "Discarded 1 change of spt:playlist:2."
        );
    }
}
