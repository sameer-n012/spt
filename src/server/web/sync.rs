use crate::server::db::db_manager::DBManager;
use crate::server::db::playlist_ops::MAX_ITEMS_PER_REQUEST;
use crate::server::db::transaction_manager::{Change, Transaction};
use crate::server::web::playlists::{
    add_items, db_error, dedupe_on_spotify, entry_uris, fetch_playlist, playlist_entries,
    remove_items, unfollow,
};
use crate::server::web::spt_api_proxy::ApiProxy;
use crate::util::errors::ApiError;
use crate::util::uri_helper::{get_id_from_uri, get_uri_type, is_local_playlist, UriType};
use log::{error, warn};
use reqwest::StatusCode;
use serde_json::{json, Value};

// body {uris?}
// {playlists: [{uri, name, changes: [{op, items, created_at}]}]}
pub async fn pending(db: &DBManager, body: &Value) -> Result<(StatusCode, Value), ApiError> {
    let mut playlists = Vec::new();
    for uri in targets(db, body).await? {
        let changes = pending_of(db, &uri).await?;
        if changes.is_empty() {
            continue;
        }
        let name = db
            .get_playlist(&uri)
            .await
            .map_err(|e| db_error("read a playlist", e))?
            .map(|p| p["name"].clone());
        let changes: Vec<Value> = changes
            .iter()
            .map(|t| {
                json!({
                    "op": t.op,
                    "items": t.payload["uris"].as_array().map(|u| u.len()),
                    "created_at": t.created_at,
                })
            })
            .collect();
        playlists.push(json!({ "uri": uri, "name": name, "changes": changes }));
    }
    return Ok((StatusCode::OK, json!({ "playlists": playlists })));
}

// body {uris?}
// {discarded: [{uri, changes}]}
// drops pending changes
pub async fn discard(db: &DBManager, body: &Value) -> Result<(StatusCode, Value), ApiError> {
    let mut discarded = Vec::new();
    for uri in targets(db, body).await? {
        let n = pending_of(db, &uri).await?.len();
        if n == 0 {
            continue;
        }
        let res = if is_local_playlist(&uri) {
            db.delete_playlist(&uri).await
        } else {
            db.discard_pending(&uri).await
        };
        res.map_err(|e| db_error("discard pending changes", e))?;
        discarded.push(json!({ "uri": uri, "changes": n }));
    }
    return Ok((StatusCode::OK, json!({ "discarded": discarded })));
}

// body {uris?, ours?}
// ours if replace the spotify list with the local copy instead of replaying
// {results: [{uri, new_uri, pushed, total, merged, replaced, deleted, conflict}]}
pub async fn push(
    proxy: &ApiProxy,
    db: &DBManager,
    body: &Value,
) -> Result<(StatusCode, Value), ApiError> {
    let ours = body["ours"].as_bool().unwrap_or(false);
    let mut results = Vec::new();
    for uri in targets(db, body).await? {
        let mut outcome = Outcome::new(&uri);
        if let Err(conflict) = push_playlist(proxy, db, &uri, ours, &mut outcome).await {
            warn!("Push of {} stopped: {}.", uri, conflict);
            outcome.conflict = Some(conflict);
        }
        results.push(outcome.to_json());
    }
    return Ok((StatusCode::OK, json!({ "results": results })));
}

#[derive(Debug, Default)]
struct Outcome {
    uri: String,
    new_uri: Option<String>, // spotify uri of a pushed local playlist
    pushed: usize,
    total: usize,
    merged: bool, // spotify changed since the copy was made
    replaced: bool,
    deleted: bool,
    conflict: Option<String>,
}

impl Outcome {
    fn new(uri: &str) -> Self {
        return Outcome {
            uri: uri.to_string(),
            ..Default::default()
        };
    }

    fn to_json(&self) -> Value {
        return json!({
            "uri": self.uri, "new_uri": self.new_uri, "pushed": self.pushed,
            "total": self.total, "merged": self.merged, "replaced": self.replaced,
            "deleted": self.deleted, "conflict": self.conflict,
        });
    }
}

async fn push_playlist(
    proxy: &ApiProxy,
    db: &DBManager,
    uri: &str,
    ours: bool,
    out: &mut Outcome,
) -> Result<(), String> {
    let mut uri = uri.to_string();
    let mut pending = pending_of(db, &uri).await.map_err(|e| e.to_string())?;
    out.total = pending.len();
    if pending.is_empty() {
        return Ok(());
    }

    if is_local_playlist(&uri) {
        uri = create_on_spotify(proxy, db, &uri).await?;
        out.new_uri = Some(uri.clone());
        pending = pending_of(db, &uri).await.map_err(|e| e.to_string())?;
    }
    let id = get_id_from_uri(&uri).ok_or("bad playlist uri")?;
    let base = db.items_base(&uri).await.map_err(|e| e.to_string())?;
    let deleted = pending.iter().any(|t| t.op == "delete");

    let (_, entries, snapshot) = match fetch_playlist(proxy, &id).await {
        Ok(fetched) => fetched,
        Err(ApiError::ResponseError404) if deleted => {
            drop_playlist(db, &uri).await;
            out.deleted = true;
            out.pushed = out.total;
            return Ok(());
        }
        Err(e) => return Err(conflict_message(&e)),
    };

    if deleted {
        // the changes before the delete don't matter
        unfollow(proxy, &uri)
            .await
            .map_err(|e| conflict_message(&e))?;
        drop_playlist(db, &uri).await;
        out.deleted = true;
        out.pushed = out.total;
        return Ok(());
    }

    if ours {
        let copy = db
            .get_playlist_items(&uri)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("no local copy to push")?;
        let uris: Vec<String> = copy.into_iter().map(|e| e.uri).collect();
        replace_on_spotify(proxy, &id, &uris)
            .await
            .map_err(|e| conflict_message(&e))?;
        for t in &pending {
            mark_pushed(db, t, out).await?;
        }
        out.replaced = true;
    } else {
        // spotify changes the snapshot id of a new playlist right after create
        // and nobody else can have changed it yet
        out.merged = out.new_uri.is_none() && base.is_some_and(|b| b != snapshot);
        let mut remote = entry_uris(&entries);
        for t in &pending {
            let change = Change::from_transaction(t)
                .ok_or(format!("change {} ({}) can't be replayed", t.id, t.op))?;
            replay(proxy, &id, &mut remote, &change)
                .await
                .map_err(|e| conflict_message(&e))?;
            mark_pushed(db, t, out).await?;
        }
    }

    // nothing pending
    if let Err(e) = playlist_entries(proxy, db, &id).await {
        warn!("Pushed {} but refreshing its copy failed: {}.", uri, e);
    }
    return Ok(());
}

// creates a local empty playlist on spotify (empty),
// DB treats it as having pending changes starting with an add of the items
// returns the new spotify uri
async fn create_on_spotify(
    proxy: &ApiProxy,
    db: &DBManager,
    local_uri: &str,
) -> Result<String, String> {
    let local = db
        .get_playlist(local_uri)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("the local playlist is missing")?;
    let request = json!({ "name": local["name"], "public": local["public"] });
    let (_, created) = proxy
        .post("me/playlists", Some(request), None)
        .await
        .map_err(|e| conflict_message(&e))?;
    let (Some(uri), Some(snapshot)) = (created["uri"].as_str(), created["snapshot_id"].as_str())
    else {
        return Err("Spotify's new playlist has no uri or snapshot".to_string());
    };
    let adopted = match db.cache_item_from_api(uri, &created).await {
        Ok(()) => db.adopt_local_playlist(local_uri, uri, snapshot).await,
        Err(e) => Err(e),
    };
    if let Err(e) = adopted {
        error!(
            "Created {} on Spotify for {} but could not save it: {}. Delete one of them before \
                the next push.",
            uri, local_uri, e
        );
        return Err(format!(
            "created {} on Spotify but could not save it locally; delete it before pushing again",
            uri
        ));
    }
    return Ok(uri.to_string());
}

// sends one change to spotify
async fn replay(
    proxy: &ApiProxy,
    id: &str,
    remote: &mut Vec<Option<String>>,
    change: &Change,
) -> Result<(), ApiError> {
    match change {
        Change::Add(uris) => {
            add_items(proxy, id, uris, None).await?;
            remote.extend(uris.iter().cloned().map(Some));
        }
        Change::Remove(uris) => {
            // a uri that someone else removed already is skipped
            let present = still_present(remote, uris);
            if !present.is_empty() {
                remove_items(proxy, id, &present).await?;
                remote.retain(|u| u.as_ref().is_none_or(|u| !present.contains(u)));
            }
        }
        Change::Dedupe => {
            dedupe_on_spotify(proxy, id, remote).await?;
        }
        Change::Delete => {}
    }
    return Ok(());
}

fn still_present(remote: &[Option<String>], uris: &[String]) -> Vec<String> {
    let mut present: Vec<String> = Vec::new();
    for uri in uris {
        if remote.iter().flatten().any(|u| u == uri) && !present.contains(uri) {
            present.push(uri.clone());
        }
    }
    return present;
}

// replaces every item (PUT takes at most 100, rest are appended)
async fn replace_on_spotify(proxy: &ApiProxy, id: &str, uris: &[String]) -> Result<(), ApiError> {
    let split = uris.len().min(MAX_ITEMS_PER_REQUEST);
    let route = format!("playlists/{}/items", id);
    proxy
        .put(&route, Some(json!({ "uris": &uris[..split] })), None)
        .await?;
    add_items(proxy, id, &uris[split..], None).await?;
    return Ok(());
}

async fn mark_pushed(db: &DBManager, t: &Transaction, out: &mut Outcome) -> Result<(), String> {
    db.mark_pushed(t.id).await.map_err(|e| {
        error!(
            "Spotify has change {} but marking it pushed failed: {}.",
            t.id, e
        );
        format!("change {} is on Spotify but still marked pending", t.id)
    })?;
    out.pushed += 1;
    return Ok(());
}

async fn drop_playlist(db: &DBManager, uri: &str) {
    if let Err(e) = db.delete_playlist(uri).await {
        warn!(
            "Failed to remove deleted playlist {} from the DB: {}.",
            uri, e
        );
    }
}

fn conflict_message(e: &ApiError) -> String {
    return match e {
        ApiError::ResponseError404 => "the playlist was deleted on Spotify".to_string(),
        ApiError::ResponseError403 => "Spotify refused the change (not your playlist?)".to_string(),
        e => format!("Spotify error: {}", e),
    };
}

async fn pending_of(db: &DBManager, uri: &str) -> Result<Vec<Transaction>, ApiError> {
    return db
        .pending_transactions(uri)
        .await
        .map_err(|e| db_error("read pending changes", e));
}

// playlists of the body's uris
// or every playlist with pending changes
async fn targets(db: &DBManager, body: &Value) -> Result<Vec<String>, ApiError> {
    let Some(list) = body.get("uris") else {
        return db
            .pending_playlists()
            .await
            .map_err(|e| db_error("read pending playlists", e));
    };
    let mut uris = Vec::new();
    for uri in list.as_array().ok_or(ApiError::ResponseError400)? {
        let uri = uri.as_str().ok_or(ApiError::ResponseError400)?;
        if !matches!(get_uri_type(uri), UriType::Playlist) {
            return Err(ApiError::ResponseError400);
        }
        let target = if is_local_playlist(uri) {
            db.alias_target(uri)
                .await
                .map_err(|e| db_error("read playlist aliases", e))?
        } else {
            None
        };
        uris.push(target.unwrap_or(uri.to_string()));
    }
    return Ok(uris);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remove_only_what_is_left() {
        let remote = vec![Some("a".to_string()), None, Some("b".to_string())];
        let uris = ["b", "x", "b", "a"].map(String::from);
        assert_eq!(still_present(&remote, &uris), ["b", "a"]);
    }
}
