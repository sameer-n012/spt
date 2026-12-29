use crate::server::db::db_manager::DBManager;
use crate::server::db::playlist_ops::{self, Entry, MAX_ITEMS_PER_REQUEST};
use crate::server::db::transaction_manager::{Change, LocalState, TransactionManager};
use crate::server::web::spt_api_proxy::ApiProxy;
use crate::server::web::sync;
use crate::util::errors::{ApiError, DBError};
use crate::util::uri_helper::{get_id_from_uri, is_local_playlist, playlist_uri};
use futures::{StreamExt, TryStreamExt};
use log::{error, warn};
use reqwest::StatusCode;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

// spotify only returns 50 items per page
const PAGE_SIZE: usize = 50;
const PAGE_FETCHES: usize = 4;

// what the DB needs to cache a playlist
const PLAYLIST_FIELDS: &str =
    "uri,name,description,public,collaborative,snapshot_id,owner(id,display_name)";

// every entry of a paged collection route (e.g. playlists/{id}/items), in order
pub async fn all_pages(proxy: &ApiProxy, route: &str) -> Result<Vec<Value>, ApiError> {
    let page_at = |offset: usize| {
        let params = HashMap::from([
            ("limit".to_string(), PAGE_SIZE.to_string()),
            ("offset".to_string(), offset.to_string()),
            ("additional_types".to_string(), "track,episode".to_string()),
        ]);
        async move { proxy.get(route, Some(params)).await.map(|(_, page)| page) }
    };

    // first page gives total
    let first = page_at(0).await?;
    let total = first["total"].as_u64().unwrap_or(0) as usize;
    let rest: Vec<Value> = futures::stream::iter((PAGE_SIZE..total).step_by(PAGE_SIZE))
        .map(page_at)
        .buffered(PAGE_FETCHES)
        .try_collect()
        .await?;

    return Ok(std::iter::once(&first)
        .chain(&rest)
        .flat_map(|page| page["items"].as_array().cloned().unwrap_or_default())
        .collect());
}

// a playlist (cache fields only), all its entries, and its snapshot id
pub async fn fetch_playlist(
    proxy: &ApiProxy,
    id: &str,
) -> Result<(Value, Vec<Value>, String), ApiError> {
    let meta_params = HashMap::from([("fields".to_string(), PLAYLIST_FIELDS.to_string())]);
    let meta_route = format!("playlists/{}", id);
    let route = format!("playlists/{}/items", id);
    let (meta, entries) = futures::join!(
        proxy.get(&meta_route, Some(meta_params)),
        all_pages(proxy, &route)
    );
    let (_, meta) = meta?;
    let entries = entries?;
    let snapshot = meta["snapshot_id"]
        .as_str()
        .ok_or(ApiError::ResponseDataError)?
        .to_string();
    return Ok((meta, entries, snapshot));
}

// all entries of a playlist, and its snapshot id
// the playlist is cached and its item copy replaced
pub async fn playlist_entries(
    proxy: &ApiProxy,
    db: &DBManager,
    id: &str,
) -> Result<(Vec<Value>, String), ApiError> {
    let (meta, entries, snapshot) = fetch_playlist(proxy, id).await?;
    let uri = playlist_uri(id);
    match db.cache_item_from_api(&uri, &meta).await {
        Ok(()) => save_copy(db, &uri, &copy_entries(&entries), &snapshot).await,
        Err(e) => warn!("Failed to cache playlist {}: {}.", uri, e),
    }
    return Ok((entries, snapshot));
}

// the playable items of playlist entries (local files and removed items left out)
pub fn copy_entries(entries: &[Value]) -> Vec<Entry> {
    return entries
        .iter()
        .filter(|e| e["is_local"].as_bool() != Some(true))
        .filter_map(|e| {
            Some(Entry {
                uri: e["item"]["uri"].as_str()?.to_string(),
                added_at: e["added_at"].as_str().map(String::from),
            })
        })
        .collect();
}

// the user's playlists: spotify's (all pages of me/playlists, each one cached) without
// those deleted with --local, then the local playlists that are not pushed yet
// with ours, only the playlists that the signed-in user owns
pub async fn my_playlists(
    proxy: &ApiProxy,
    db: &DBManager,
    ours: bool,
) -> Result<(StatusCode, Value), ApiError> {
    let remote = all_pages(proxy, "me/playlists").await?;
    for playlist in &remote {
        if let Some(uri) = playlist["uri"].as_str() {
            if let Err(e) = db.cache_item_from_api(uri, playlist).await {
                warn!("Failed to cache playlist {}: {}.", uri, e);
            }
        }
    }

    let manager = TransactionManager::new(db);
    let (mut local, mut deleted) = (Vec::new(), HashSet::new());
    let pending = db
        .pending_playlists()
        .await
        .map_err(|e| db_error("read pending playlists", e))?;
    for uri in pending {
        let state = manager
            .state(&uri)
            .await
            .map_err(|e| db_error("read pending changes", e))?;
        match state {
            LocalState::Deleted => {
                deleted.insert(uri);
            }
            LocalState::Items if is_local_playlist(&uri) => {
                let playlist = db
                    .get_playlist(&uri)
                    .await
                    .map_err(|e| db_error("read a local playlist", e))?;
                local.extend(playlist);
            }
            _ => {}
        }
    }

    let user = match own_spotify_id(proxy, db).await {
        Ok(id) => Some(id),
        Err(e) if ours => return Err(e),
        Err(e) => {
            warn!("Can't determine which playlists are the user's own: {}.", e);
            None
        }
    };
    let items = merge_playlists(remote, local, &deleted, user.as_deref(), ours);
    return Ok((StatusCode::OK, json!({ "items": items })));
}

async fn own_spotify_id(proxy: &ApiProxy, db: &DBManager) -> Result<String, ApiError> {
    let account_id = proxy
        .account_id()
        .await
        .ok_or(ApiError::ResponseDataError)?;
    return db
        .spotify_id(&account_id)
        .await
        .map_err(|e| db_error("read the spotify id", e))?
        .ok_or(ApiError::ResponseDataError);
}

// remote playlists that are not in deleted, then the local ones
// with user (a spotify id), marks each playlist as ours or not
pub fn merge_playlists(
    remote: Vec<Value>,
    local: Vec<Value>,
    deleted: &HashSet<String>,
    user: Option<&str>,
    only_ours: bool,
) -> Vec<Value> {
    return remote
        .into_iter()
        .filter(|p| p["uri"].as_str().is_some_and(|uri| !deleted.contains(uri)))
        .chain(local)
        .map(|mut p| {
            if let Some(user) = user {
                p["ours"] = json!(p["owner"]["id"] == user);
            }
            return p;
        })
        .filter(|p| !only_ours || p["ours"] == true)
        .collect();
}

// handles requests to api/spt/playlists/<path>
pub async fn handle(
    proxy: &ApiProxy,
    db: &DBManager,
    method: &str,
    path: &str,
    body: &Value,
) -> Result<(StatusCode, Value), ApiError> {
    let mut parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    match (method, parts.as_slice()) {
        ("POST", ["push"]) => return sync::push(proxy, db, body).await,
        ("POST", ["pending"]) => return sync::pending(db, body).await,
        ("POST", ["discard"]) => return sync::discard(db, body).await,
        _ => {}
    }
    let resolved = match parts.first() {
        Some(id) => Some(resolve_id(db, id).await?),
        None => None,
    };
    if let Some(id) = &resolved {
        parts[0] = id;
    }
    if body["local"].as_bool() == Some(true) {
        let change = match (method, parts.as_slice()) {
            ("POST", []) => return create_local(proxy, db, body).await,
            ("POST", [_, "items"]) => Change::Add(non_empty_uris(body)?),
            ("DELETE", [_, "items"]) => Change::Remove(unique_uris(body)?),
            ("POST", [_, "dedupe"]) => Change::Dedupe,
            ("DELETE", [_]) => Change::Delete,
            _ => return Err(ApiError::ResponseError404),
        };
        return change_local(proxy, db, parts[0], &change).await;
    }
    // a local playlist is not on spotify
    // either 409 (push it first), or 404 (doesn't exist)
    if let Some(id) = parts
        .first()
        .filter(|id| is_local_playlist(&playlist_uri(id)))
    {
        check_no_pending(db, &playlist_uri(id)).await?;
        return Err(ApiError::ResponseError404);
    }
    return match (method, parts.as_slice()) {
        ("POST", []) => create(proxy, db, body).await,
        ("POST", [id, "items"]) => add(proxy, db, id, body).await,
        ("DELETE", [id, "items"]) => remove(proxy, db, id, body).await,
        ("POST", [id, "dedupe"]) => dedupe(proxy, db, id).await,
        ("DELETE", [id]) => delete(proxy, db, id).await,
        _ => Err(ApiError::ResponseError404),
    };
}

// body {name, public, uris, local}
// new playlist in the DB only
async fn create_local(
    proxy: &ApiProxy,
    db: &DBManager,
    body: &Value,
) -> Result<(StatusCode, Value), ApiError> {
    let name = body_name(body)?;
    let public = body["public"].as_bool().unwrap_or(false);
    let uris = body_uris(body)?;
    let owner = proxy
        .account_id()
        .await
        .ok_or(ApiError::ResponseDataError)?;
    let uri = TransactionManager::new(db)
        .create(&owner, name, public, &uris, &now())
        .await
        .map_err(|e| db_error("create a local playlist", e))?;
    return Ok((
        StatusCode::OK,
        json!({ "uri": uri, "name": name, "public": public, "added": uris.len() }),
    ));
}

// applies a change to the DB copy and logs it for push
// the first local change to a spotify playlist copies its current items first
// so the copy's items_snapshot_id is the spotify base of the local changes
async fn change_local(
    proxy: &ApiProxy,
    db: &DBManager,
    id: &str,
    change: &Change,
) -> Result<(StatusCode, Value), ApiError> {
    let uri = playlist_uri(id);
    let manager = TransactionManager::new(db);
    let state = manager
        .state(&uri)
        .await
        .map_err(|e| db_error("read pending changes", e))?;
    let items = match state {
        LocalState::Deleted | LocalState::UnknownLocal => return Err(ApiError::ResponseError404),
        LocalState::None if *change == Change::Delete => Vec::new(),
        LocalState::None => copy_entries(&playlist_entries(proxy, db, id).await?.0),
        LocalState::Items => pending_copy(db, &uri).await?,
    };
    let n = manager
        .change(&uri, items, change, &now())
        .await
        .map_err(|e| db_error("save a local change", e))?;
    let count = match change {
        Change::Add(_) => json!({ "added": n }),
        Change::Remove(uris) => json!({ "removed": uris.len() }),
        Change::Dedupe => json!({ "removed": n }),
        Change::Delete => json!({}),
    };
    return Ok((StatusCode::OK, count));
}

// the DB copy to read instead of spotify, see LocalState
pub async fn local_items(db: &DBManager, uri: &str) -> Result<Option<Vec<Entry>>, ApiError> {
    let state = TransactionManager::new(db)
        .state(uri)
        .await
        .map_err(|e| db_error("read pending changes", e))?;
    return match state {
        LocalState::None => Ok(None), // no pending changes, read spotify
        LocalState::Deleted | LocalState::UnknownLocal => Err(ApiError::ResponseError404),
        LocalState::Items => pending_copy(db, uri).await.map(Some),
    };
}

// the item copy of a playlist with pending changes
async fn pending_copy(db: &DBManager, uri: &str) -> Result<Vec<Entry>, ApiError> {
    return db
        .get_playlist_items(uri)
        .await
        .map_err(|e| db_error("read the item copy", e))?
        .ok_or_else(|| {
            error!("{} has pending changes but no item copy.", uri);
            ApiError::InternalServerError
        });
}

pub async fn resolve_id(db: &DBManager, id: &str) -> Result<String, ApiError> {
    let uri = playlist_uri(id);
    if !is_local_playlist(&uri) {
        return Ok(id.to_string());
    }
    let target = db
        .alias_target(&uri)
        .await
        .map_err(|e| db_error("read playlist aliases", e))?;
    return Ok(target
        .and_then(|t| get_id_from_uri(&t))
        .unwrap_or(id.to_string()));
}

pub fn db_error(what: &str, e: DBError) -> ApiError {
    error!("Failed to {}: {}.", what, e);
    return ApiError::InternalServerError;
}

// body {name, public, uris}
// new playlist (private unless public is true) with the uris
async fn create(
    proxy: &ApiProxy,
    db: &DBManager,
    body: &Value,
) -> Result<(StatusCode, Value), ApiError> {
    let name = body_name(body)?;
    let public = body["public"].as_bool().unwrap_or(false);
    let uris = body_uris(body)?;

    let request = json!({ "name": name, "public": public });
    let (_, mut playlist) = proxy.post("me/playlists", Some(request), None).await?;
    let id = playlist["id"]
        .as_str()
        .ok_or(ApiError::ResponseDataError)?
        .to_string();
    let uri = playlist_uri(&id);

    let snapshot = add_items(proxy, &id, &uris, None).await.inspect_err(|e| {
        error!("Created {} but adding its items failed: {}.", uri, e);
    })?;
    if let Some(snapshot) = snapshot {
        playlist["snapshot_id"] = json!(snapshot);
    }

    match db.cache_item_from_api(&uri, &playlist).await {
        Ok(()) => {
            let mut items = Vec::new();
            playlist_ops::append(&mut items, &uris, &now());
            let snapshot = playlist["snapshot_id"].as_str().unwrap_or_default();
            save_copy(db, &uri, &items, snapshot).await;
        }
        Err(e) => warn!("Failed to cache new playlist {}: {}.", uri, e),
    }

    playlist["added"] = json!(uris.len());
    return Ok((StatusCode::OK, playlist));
}

// body {uris}
// appends the uris to the playlist
async fn add(
    proxy: &ApiProxy,
    db: &DBManager,
    id: &str,
    body: &Value,
) -> Result<(StatusCode, Value), ApiError> {
    let uris = non_empty_uris(body)?;
    let uri = playlist_uri(id);
    check_no_pending(db, &uri).await?;

    let snapshot = add_items(proxy, id, &uris, None).await?;
    let added_at = now();
    update_copy(db, &uri, snapshot.as_deref(), |items| {
        playlist_ops::append(items, &uris, &added_at)
    })
    .await;
    return Ok((
        StatusCode::OK,
        json!({ "snapshot_id": snapshot, "added": uris.len() }),
    ));
}

// body {uris}
// removes every copy of each uri
async fn remove(
    proxy: &ApiProxy,
    db: &DBManager,
    id: &str,
    body: &Value,
) -> Result<(StatusCode, Value), ApiError> {
    let uris = unique_uris(body)?;
    let uri = playlist_uri(id);
    check_no_pending(db, &uri).await?;

    let snapshot = remove_items(proxy, id, &uris).await?;
    update_copy(db, &uri, snapshot.as_deref(), |items| {
        playlist_ops::remove(items, &uris);
    })
    .await;
    return Ok((
        StatusCode::OK,
        json!({ "snapshot_id": snapshot, "removed": uris.len() }),
    ));
}

// keeps the first copy of each item
// spotify can only remove every copy of a uri, so repeated uris are removed,
// then one copy of each goes back at its first position
async fn dedupe(
    proxy: &ApiProxy,
    db: &DBManager,
    id: &str,
) -> Result<(StatusCode, Value), ApiError> {
    let uri = playlist_uri(id);
    check_no_pending(db, &uri).await?;

    let (entries, _) = playlist_entries(proxy, db, id).await?;
    let mut uris = entry_uris(&entries);
    let before = uris.len();
    let snapshot = dedupe_on_spotify(proxy, id, &mut uris).await?;
    let removed = before - uris.len();
    if snapshot.is_none() {
        return Ok((StatusCode::OK, json!({ "removed": 0 })));
    }

    update_copy(db, &uri, snapshot.as_deref(), |items| {
        playlist_ops::dedupe(items);
    })
    .await;
    return Ok((
        StatusCode::OK,
        json!({ "snapshot_id": snapshot, "removed": removed }),
    ));
}

pub fn entry_uris(entries: &[Value]) -> Vec<Option<String>> {
    return entries
        .iter()
        .map(|e| e["item"]["uri"].as_str().map(String::from))
        .collect();
}

// dedupes the spotify list `uris` and updates it
// returns the last snapshot id, none when there was nothing to do
pub async fn dedupe_on_spotify(
    proxy: &ApiProxy,
    id: &str,
    uris: &mut Vec<Option<String>>,
) -> Result<Option<String>, ApiError> {
    let plan = playlist_ops::dedupe_plan(uris);
    if plan.remove.is_empty() {
        return Ok(None);
    }
    let mut snapshot = remove_items(proxy, id, &plan.remove).await?;
    for (position, run) in &plan.insert {
        snapshot = add_items(proxy, id, run, Some(*position))
            .await
            .inspect_err(|e| {
                error!(
                    "Dedupe of {} removed {:?} but adding them back failed at position {}: {}.",
                    id, plan.remove, position, e
                )
            })?;
    }
    playlist_ops::dedupe_list(uris);
    return Ok(snapshot);
}

// deletes playlist, unfollows if not owned by user, drops local copy
async fn delete(
    proxy: &ApiProxy,
    db: &DBManager,
    id: &str,
) -> Result<(StatusCode, Value), ApiError> {
    let uri = playlist_uri(id);
    check_no_pending(db, &uri).await?;

    unfollow(proxy, &uri).await?;
    if let Err(e) = db.delete_playlist(&uri).await {
        warn!(
            "Failed to remove deleted playlist {} from the DB: {}.",
            uri, e
        );
    }
    return Ok((StatusCode::OK, json!({})));
}

pub async fn unfollow(proxy: &ApiProxy, uri: &str) -> Result<(), ApiError> {
    let params = HashMap::from([("uris".to_string(), uri.to_string())]);
    proxy.delete("me/library", None, Some(params)).await?;
    return Ok(());
}

// spotify timestamp format, 2026-11-22T08:00:00Z
pub fn now() -> String {
    return chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
}

fn body_name(body: &Value) -> Result<&str, ApiError> {
    return body["name"]
        .as_str()
        .filter(|n| !n.trim().is_empty())
        .ok_or(ApiError::ResponseError400);
}

fn non_empty_uris(body: &Value) -> Result<Vec<String>, ApiError> {
    let uris = body_uris(body)?;
    if uris.is_empty() {
        return Err(ApiError::ResponseError400);
    }
    return Ok(uris);
}

fn unique_uris(body: &Value) -> Result<Vec<String>, ApiError> {
    let mut uris = non_empty_uris(body)?;
    let mut seen = HashSet::new();
    uris.retain(|u| seen.insert(u.clone()));
    return Ok(uris);
}

// URIs of a request body
fn body_uris(body: &Value) -> Result<Vec<String>, ApiError> {
    let Some(list) = body.get("uris") else {
        return Ok(Vec::new());
    };
    return list
        .as_array()
        .ok_or(ApiError::ResponseError400)?
        .iter()
        .map(|u| match u.as_str() {
            Some(u) if u.starts_with("spotify:track:") || u.starts_with("spotify:episode:") => {
                Ok(u.to_string())
            }
            _ => Err(ApiError::ResponseError400),
        })
        .collect();
}

// a remote change is refused while --local changes wait for push
async fn check_no_pending(db: &DBManager, uri: &str) -> Result<(), ApiError> {
    return match db.has_pending_changes(uri).await {
        Ok(false) => Ok(()),
        Ok(true) => Err(ApiError::ResponseError409),
        Err(e) => {
            error!("Failed to check pending changes of {}: {}.", uri, e);
            Err(ApiError::InternalServerError)
        }
    };
}

// adds items in requests of 100 (at `position` or appended),
// returns the last snapshot id
pub async fn add_items(
    proxy: &ApiProxy,
    id: &str,
    uris: &[String],
    position: Option<usize>,
) -> Result<Option<String>, ApiError> {
    let route = format!("playlists/{}/items", id);
    let mut snapshot = None;
    for (i, chunk) in uris.chunks(MAX_ITEMS_PER_REQUEST).enumerate() {
        let mut body = json!({ "uris": chunk });
        if let Some(position) = position {
            body["position"] = json!(position + i * MAX_ITEMS_PER_REQUEST);
        }
        let (_, res) = proxy.post(&route, Some(body), None).await?;
        snapshot = res["snapshot_id"].as_str().map(String::from);
    }
    return Ok(snapshot);
}

// removes every copy of each uri in requests of 100,
// returns the last snapshot id
pub async fn remove_items(
    proxy: &ApiProxy,
    id: &str,
    uris: &[String],
) -> Result<Option<String>, ApiError> {
    let route = format!("playlists/{}/items", id);
    let mut snapshot = None;
    for chunk in uris.chunks(MAX_ITEMS_PER_REQUEST) {
        let items: Vec<Value> = chunk.iter().map(|u| json!({ "uri": u })).collect();
        let (_, res) = proxy
            .delete(&route, Some(json!({ "items": items })), None)
            .await?;
        snapshot = res["snapshot_id"].as_str().map(String::from);
    }
    return Ok(snapshot);
}

pub async fn save_copy(db: &DBManager, uri: &str, items: &[Entry], snapshot: &str) {
    if let Err(e) = db.save_playlist_items(uri, items, snapshot).await {
        warn!("Failed to save the item copy of {}: {}.", uri, e);
    }
}

// applies a change spotify accepted to the DB copy
async fn update_copy(
    db: &DBManager,
    uri: &str,
    snapshot: Option<&str>,
    change: impl FnOnce(&mut Vec<Entry>),
) {
    match (db.get_playlist_items(uri).await, snapshot) {
        (Ok(Some(mut items)), Some(snapshot)) => {
            change(&mut items);
            save_copy(db, uri, &items, snapshot).await;
        }
        (Ok(_), _) => {}
        (Err(e), _) => warn!("Failed to read the item copy of {}: {}.", uri, e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_uris_accepts_tracks_and_episodes_only() {
        let ok = json!({ "uris": ["spotify:track:a", "spotify:episode:b"] });
        assert_eq!(body_uris(&ok).unwrap().len(), 2);
        assert!(body_uris(&json!({})).unwrap().is_empty());
        for bad in [
            json!({ "uris": ["spotify:album:a"] }),
            json!({ "uris": [1] }),
            json!({ "uris": "spotify:track:a" }),
        ] {
            assert_eq!(body_uris(&bad), Err(ApiError::ResponseError400));
        }
    }

    #[test]
    fn merge_playlists_hides_deleted_and_adds_local() {
        let playlist = |uri: &str, owner: &str| json!({ "uri": uri, "owner": { "id": owner } });
        let remote = vec![
            playlist("spotify:playlist:a", "me"),
            playlist("spotify:playlist:b", "other"),
            playlist("spotify:playlist:c", "me"),
            json!(null), // spotify can return null entries
        ];
        let local = vec![playlist("spt:playlist:1", "me")];
        let deleted = HashSet::from(["spotify:playlist:c".to_string()]);
        let uris = |items: Vec<Value>| -> Vec<String> {
            return items
                .iter()
                .map(|p| p["uri"].as_str().unwrap_or_default().to_string())
                .collect();
        };
        let merge = |user: Option<&str>, only_ours: bool| {
            merge_playlists(remote.clone(), local.clone(), &deleted, user, only_ours)
        };
        let all = ["spotify:playlist:a", "spotify:playlist:b", "spt:playlist:1"];
        assert_eq!(uris(merge(None, false)), all);
        assert!(merge(None, false)[0].get("ours").is_none());
        assert_eq!(uris(merge(Some("me"), false)), all);
        let ours: Vec<Value> = merge(Some("me"), false)
            .iter()
            .map(|p| p["ours"].clone())
            .collect();
        assert_eq!(ours, [true, false, true]);
        assert_eq!(
            uris(merge(Some("me"), true)),
            ["spotify:playlist:a", "spt:playlist:1"]
        );
    }

    #[test]
    fn copy_entries_skips_local_and_removed() {
        let entries = vec![
            json!({ "added_at": "t1", "item": { "uri": "spotify:track:a" } }),
            json!({ "added_at": "t2", "is_local": true, "item": { "uri": "spotify:local:x" } }),
            json!({ "added_at": "t3", "item": null }),
            json!({ "item": { "uri": "spotify:episode:b" } }),
        ];
        assert_eq!(
            copy_entries(&entries),
            [
                Entry {
                    uri: "spotify:track:a".to_string(),
                    added_at: Some("t1".to_string())
                },
                Entry {
                    uri: "spotify:episode:b".to_string(),
                    added_at: None
                },
            ]
        );
    }
}
