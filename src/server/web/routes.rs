use futures::future::BoxFuture;
use log::{debug, error, info, warn};
use reqwest::StatusCode;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::{Mutex, RwLock};
use warp::{Filter, Rejection, Reply};

use crate::server::db::db_manager::DBManager;
use crate::server::db::playlist_ops::Entry;
use crate::server::web::playlists;
use crate::server::web::reccobeats_proxy::ReccoBeatsProxy;
use crate::server::web::spt_api_proxy::ApiProxy;
use crate::util::errors::return_response_code;
use crate::util::errors::ApiError;
use crate::util::uri_helper::{get_id_from_uri, get_uri_type, playlist_uri, UriType};
use futures::StreamExt;

#[derive(Debug, Clone, Eq, PartialEq)]
enum RouteType {
    Get,
    Post,
    Put,
    #[allow(dead_code)] // no DELETE routes yet (e.g. playlist items later)
    Delete,
}

type RouteFunc = for<'a> fn(
    &'a Arc<ApiProxy>,
    &'a Arc<DBManager>,
    Option<&'a HashMap<String, String>>, // query parameters
    Option<&'a Value>,                   // body
) -> BoxFuture<'a, Result<(StatusCode, Value), ApiError>>;

// Looks up a cacheable single-item endpoint ("albums/{id}", "tracks/{id}", etc.) in the local
// SQLite cache. Returns None on a cache miss (or for any endpoint that isn't cacheable), in
// which case the caller should fetch live and, on success, cache the response via
// DBManager::cache_item_from_api.
async fn try_db_cache(db_manager: &Arc<DBManager>, endpoint: &str) -> Option<Value> {
    let parts: Vec<&str> = endpoint.split('/').collect();
    if parts.len() != 2 {
        return None;
    }
    let (typ, id) = (parts[0], parts[1]);
    let uri = match typ {
        "albums" => format!("spotify:album:{}", id),
        "tracks" => format!("spotify:track:{}", id),
        "artists" => format!("spotify:artist:{}", id),
        "playlists" => playlist_uri(id),
        "episodes" => format!("spotify:episode:{}", id),
        "shows" => format!("spotify:show:{}", id),
        _ => return None,
    };
    let result = match typ {
        "albums" => db_manager.get_album(&uri).await,
        "tracks" => db_manager.get_track(&uri).await,
        "artists" => db_manager.get_artist(&uri).await,
        "playlists" => db_manager.get_playlist(&uri).await,
        "episodes" => db_manager.get_episode(&uri).await,
        "shows" => db_manager.get_show(&uri).await,
        _ => return None,
    };
    result.ok().flatten()
}

type JsonReply = warp::reply::WithStatus<warp::reply::Json>;

fn json_reply(res: Result<(StatusCode, Value), ApiError>) -> JsonReply {
    match res {
        Ok((status, json)) => warp::reply::with_status(warp::reply::json(&json), status),
        Err(err) => warp::reply::with_status(
            warp::reply::json(&serde_json::json!({ "error": format!("Error: {}", err) })),
            return_response_code(err),
        ),
    }
}

fn forbidden() -> JsonReply {
    return warp::reply::with_status(
        warp::reply::json(&serde_json::json!({})),
        warp::http::StatusCode::FORBIDDEN,
    );
}

// takes client_id out of the query, marks the client active and returns
// its proxy
async fn client_proxy(
    query: &mut HashMap<String, String>,
    route: &str,
    api_proxies: &RwLock<HashMap<u64, Arc<ApiProxy>>>,
    client_last_activity: &Mutex<HashMap<u64, Instant>>,
) -> Result<Arc<ApiProxy>, JsonReply> {
    let Some(client_id) = query
        .remove("client_id")
        .and_then(|s| s.parse::<u64>().ok())
    else {
        error!("Received call to route /{} without client_id.", route);
        return Err(forbidden());
    };
    client_last_activity
        .lock()
        .await
        .insert(client_id, Instant::now());
    info!(
        "Received call to route /{} from client_id {}.",
        route, client_id
    );

    let proxy = api_proxies.read().await.get(&client_id).map(Arc::clone);
    return proxy.ok_or_else(|| {
        error!("No proxy found for client_id {}.", client_id);
        forbidden()
    });
}

// one item (tracks/{id}) from the cache, or from spotify then cached
async fn cached_or_live(
    proxy: &ApiProxy,
    db_manager: &Arc<DBManager>,
    reccobeats: &ReccoBeatsProxy,
    prefix: &str,
    spotify_uri_type: &str,
    item_id: &str,
    params: HashMap<String, String>,
) -> Result<(StatusCode, Value), ApiError> {
    let route = format!("{}/{}", prefix, item_id);
    if let Some(cached_json) = try_db_cache(db_manager, &route).await {
        return Ok((StatusCode::OK, cached_json));
    }

    let (status, json) = proxy.get(&route, Some(params)).await?;
    if status == StatusCode::OK {
        let spotify_uri = format!("spotify:{}:{}", spotify_uri_type, item_id);
        if let Err(e) = db_manager.cache_item_from_api(&spotify_uri, &json).await {
            warn!("Failed to cache {} after live fetch: {}.", spotify_uri, e);
        } else if prefix == "tracks" {
            reccobeats
                .cache_audio_features(db_manager, &spotify_uri)
                .await;
        }
    }
    return Ok((status, json));
}

// get all pages of items
async fn all_items(
    proxy: &ApiProxy,
    db_manager: &Arc<DBManager>,
    reccobeats: &ReccoBeatsProxy,
    prefix: &str,
    item_id: &str,
) -> Result<(StatusCode, Value), ApiError> {
    // album tracks and show episodes are simplified so the parent is added to each one
    let parent = match prefix {
        "albums" => Some(("album", "tracks")),
        "shows" => Some(("show", "episodes")),
        _ => None,
    };
    let (route, entries, parent) = if let Some((typ, sub)) = parent {
        let (_, mut parent) = cached_or_live(
            proxy,
            db_manager,
            reccobeats,
            prefix,
            typ,
            item_id,
            HashMap::new(),
        )
        .await?;
        if let Some(fields) = parent.as_object_mut() {
            fields.remove(sub);
        }
        let route = format!("{}/{}/{}", prefix, item_id, sub);
        (
            route.clone(),
            playlists::all_pages(proxy, &route).await?,
            Some((typ, parent)),
        )
    } else {
        // a playlist with pending local changes is read from DB
        let item_id = &playlists::resolve_id(db_manager, item_id).await?;
        let uri = playlist_uri(item_id);
        if let Some(copy) = playlists::local_items(db_manager, &uri).await? {
            return local_playlist_items(proxy, db_manager, reccobeats, &uri, &copy).await;
        }
        // also refreshes the playlist's item copy in the DB
        let (entries, _) = playlists::playlist_entries(proxy, db_manager, item_id).await?;
        (format!("playlists/{}/items", item_id), entries, None)
    };

    let mut items = Vec::new();
    for entry in &entries {
        // playlist entries wrap item, removed items are null, local files have no id
        // unavailable show episodes are null
        let mut item = match &parent {
            Some(_) if entry.is_null() => continue,
            Some((typ, parent)) => {
                let mut child = entry.clone();
                child[*typ] = parent.clone();
                child
            }
            None if entry["is_local"].as_bool() == Some(true) => continue,
            None => entry["item"].clone(),
        };
        let Some(uri) = item["uri"].as_str().map(String::from) else {
            continue;
        };
        if let Err(e) = db_manager.cache_item_from_api(&uri, &item).await {
            warn!("Failed to cache {} from {}: {}.", uri, route, e);
        }
        item["added_at"] = entry["added_at"].clone();
        items.push(item);
    }
    return Ok((StatusCode::OK, serde_json::json!({ "items": items })));
}

// items of a playlist's DB copy from cache or spotify (4 at a time)
// an item that can't be fetched is ignored
async fn local_playlist_items(
    proxy: &ApiProxy,
    db_manager: &Arc<DBManager>,
    reccobeats: &ReccoBeatsProxy,
    uri: &str,
    copy: &[Entry],
) -> Result<(StatusCode, Value), ApiError> {
    // owned entries: a closure over &Entry is not Send for the warp filter
    let items: Vec<Value> = futures::stream::iter(copy.to_vec())
        .map(|entry| copy_entry_item(proxy, db_manager, reccobeats, uri, entry))
        .buffered(4)
        .filter_map(|item| async move { item })
        .collect()
        .await;
    return Ok((StatusCode::OK, serde_json::json!({ "items": items })));
}

async fn copy_entry_item(
    proxy: &ApiProxy,
    db_manager: &Arc<DBManager>,
    reccobeats: &ReccoBeatsProxy,
    playlist: &str,
    entry: Entry,
) -> Option<Value> {
    let (prefix, typ) = match get_uri_type(&entry.uri) {
        UriType::Episode => ("episodes", "episode"),
        _ => ("tracks", "track"),
    };
    let id = get_id_from_uri(&entry.uri).unwrap_or_default();
    let res = cached_or_live(
        proxy,
        db_manager,
        reccobeats,
        prefix,
        typ,
        &id,
        HashMap::new(),
    )
    .await;
    match res {
        Ok((StatusCode::OK, mut item)) => {
            item["added_at"] = serde_json::json!(entry.added_at);
            return Some(item);
        }
        res => {
            warn!(
                "Left {} out of {}: lookup failed ({:?}).",
                entry.uri,
                playlist,
                res.map(|r| r.0)
            );
            return None;
        }
    }
}

// Builds a GET route for a single-item lookup by Spotify ID, e.g. "api/spt-fwd/tracks/{id}".
// Serves from the SQLite cache when present; otherwise fetches live from Spotify and caches
// the result (best-effort) for next time. `prefix` is the plural route segment ("tracks"),
// `spotify_uri_type` is the singular form used in a spotify:<type>:<id> URI ("track").
fn construct_lookup_by_id_route(
    prefix: &'static str,
    spotify_uri_type: &'static str,
    api_proxies: Arc<RwLock<HashMap<u64, Arc<ApiProxy>>>>,
    db_manager: Arc<DBManager>,
    reccobeats: Arc<ReccoBeatsProxy>,
    last_request_time: Arc<Mutex<Instant>>,
    client_last_activity: Arc<Mutex<HashMap<u64, Instant>>>,
) -> impl Filter<Extract = (JsonReply,), Error = Rejection> + Clone {
    warp::path("api")
        .and(warp::path("spt-fwd"))
        .and(warp::path(prefix))
        .and(warp::path::param::<String>())
        .and(warp::path::end())
        .and(warp::get())
        .and(warp::query::<HashMap<String, String>>())
        .and_then(move |item_id: String, mut query: HashMap<String, String>| {
            let last_request_time = Arc::clone(&last_request_time);
            let api_proxies = Arc::clone(&api_proxies);
            let db_manager = Arc::clone(&db_manager);
            let reccobeats = Arc::clone(&reccobeats);
            let client_last_activity = Arc::clone(&client_last_activity);

            async move {
                update_last_request_time(&last_request_time).await;
                let route = format!("api/spt-fwd/{}/{}", prefix, item_id);
                let proxy =
                    match client_proxy(&mut query, &route, &api_proxies, &client_last_activity)
                        .await
                    {
                        Ok(proxy) => proxy,
                        Err(reply) => return Ok::<_, Rejection>(reply),
                    };
                let res = cached_or_live(
                    &proxy,
                    &db_manager,
                    &reccobeats,
                    prefix,
                    spotify_uri_type,
                    &item_id,
                    query,
                )
                .await;
                Ok::<_, Rejection>(json_reply(res))
            }
        })
}

// GET route for all items of a collection, e.g. "api/spt-fwd/playlists/{id}/items"
fn construct_all_items_route(
    prefix: &'static str,
    sub: &'static str,
    api_proxies: Arc<RwLock<HashMap<u64, Arc<ApiProxy>>>>,
    db_manager: Arc<DBManager>,
    reccobeats: Arc<ReccoBeatsProxy>,
    last_request_time: Arc<Mutex<Instant>>,
    client_last_activity: Arc<Mutex<HashMap<u64, Instant>>>,
) -> impl Filter<Extract = (JsonReply,), Error = Rejection> + Clone {
    warp::path("api")
        .and(warp::path("spt-fwd"))
        .and(warp::path(prefix))
        .and(warp::path::param::<String>())
        .and(warp::path(sub))
        .and(warp::path::end())
        .and(warp::get())
        .and(warp::query::<HashMap<String, String>>())
        .and_then(move |item_id: String, mut query: HashMap<String, String>| {
            let last_request_time = Arc::clone(&last_request_time);
            let api_proxies = Arc::clone(&api_proxies);
            let db_manager = Arc::clone(&db_manager);
            let reccobeats = Arc::clone(&reccobeats);
            let client_last_activity = Arc::clone(&client_last_activity);

            async move {
                update_last_request_time(&last_request_time).await;
                let route = format!("api/spt-fwd/{}/{}/{}", prefix, item_id, sub);
                let proxy =
                    match client_proxy(&mut query, &route, &api_proxies, &client_last_activity)
                        .await
                    {
                        Ok(proxy) => proxy,
                        Err(reply) => return Ok::<_, Rejection>(reply),
                    };
                let res = all_items(&proxy, &db_manager, &reccobeats, prefix, &item_id).await;
                Ok::<_, Rejection>(json_reply(res))
            }
        })
}

// GET api/spt-fwd/audio-features?ids=<spotify track ids, comma separated>
// features from db or reccobeats, best effort
fn construct_audio_features_route(
    api_proxies: Arc<RwLock<HashMap<u64, Arc<ApiProxy>>>>,
    db_manager: Arc<DBManager>,
    reccobeats: Arc<ReccoBeatsProxy>,
    last_request_time: Arc<Mutex<Instant>>,
    client_last_activity: Arc<Mutex<HashMap<u64, Instant>>>,
) -> impl Filter<Extract = (JsonReply,), Error = Rejection> + Clone {
    warp::path("api")
        .and(warp::path("spt-fwd"))
        .and(warp::path("audio-features"))
        .and(warp::path::end())
        .and(warp::get())
        .and(warp::query::<HashMap<String, String>>())
        .and_then(move |mut query: HashMap<String, String>| {
            let last_request_time = Arc::clone(&last_request_time);
            let api_proxies = Arc::clone(&api_proxies);
            let db_manager = Arc::clone(&db_manager);
            let reccobeats = Arc::clone(&reccobeats);
            let client_last_activity = Arc::clone(&client_last_activity);

            async move {
                update_last_request_time(&last_request_time).await;
                let route = "api/spt-fwd/audio-features";
                // no spotify call, but only known clients may use it
                if let Err(reply) =
                    client_proxy(&mut query, route, &api_proxies, &client_last_activity).await
                {
                    return Ok::<_, Rejection>(reply);
                }
                let uris: Vec<String> = query
                    .get("ids")
                    .map(|ids| ids.as_str())
                    .unwrap_or("")
                    .split(',')
                    .filter(|id| !id.is_empty())
                    .map(|id| format!("spotify:track:{}", id))
                    .collect();
                let features = reccobeats.features_for(&db_manager, &uris).await;
                let json = serde_json::json!({ "audio_features": features });
                Ok::<_, Rejection>(json_reply(Ok((StatusCode::OK, json))))
            }
        })
}

// GET api/spt-fwd/me/playlists[?ours=true] -> {"items": [...]}, see playlists::my_playlists
fn construct_my_playlists_route(
    api_proxies: Arc<RwLock<HashMap<u64, Arc<ApiProxy>>>>,
    db_manager: Arc<DBManager>,
    last_request_time: Arc<Mutex<Instant>>,
    client_last_activity: Arc<Mutex<HashMap<u64, Instant>>>,
) -> impl Filter<Extract = (JsonReply,), Error = Rejection> + Clone {
    warp::path("api")
        .and(warp::path("spt-fwd"))
        .and(warp::path("me"))
        .and(warp::path("playlists"))
        .and(warp::path::end())
        .and(warp::get())
        .and(warp::query::<HashMap<String, String>>())
        .and_then(move |mut query: HashMap<String, String>| {
            let last_request_time = Arc::clone(&last_request_time);
            let api_proxies = Arc::clone(&api_proxies);
            let db_manager = Arc::clone(&db_manager);
            let client_last_activity = Arc::clone(&client_last_activity);

            async move {
                update_last_request_time(&last_request_time).await;
                let route = "api/spt-fwd/me/playlists";
                let proxy = match client_proxy(
                    &mut query,
                    route,
                    &api_proxies,
                    &client_last_activity,
                )
                .await
                {
                    Ok(proxy) => proxy,
                    Err(reply) => return Ok::<_, Rejection>(reply),
                };
                let ours = query.get("ours").map(String::as_str) == Some("true");
                let res = playlists::my_playlists(&proxy, &db_manager, ours).await;
                Ok::<_, Rejection>(json_reply(res))
            }
        })
}

// POST/DELETE api/spt/playlists/... playlist changes, see playlists::handle
fn construct_playlist_route(
    api_proxies: Arc<RwLock<HashMap<u64, Arc<ApiProxy>>>>,
    db_manager: Arc<DBManager>,
    last_request_time: Arc<Mutex<Instant>>,
    client_last_activity: Arc<Mutex<HashMap<u64, Instant>>>,
) -> impl Filter<Extract = (JsonReply,), Error = Rejection> + Clone {
    warp::path("api")
        .and(warp::path("spt"))
        .and(warp::path("playlists"))
        .and(warp::path::tail())
        .and(warp::post().or(warp::delete()).unify())
        .and(warp::method())
        .and(warp::query::<HashMap<String, String>>())
        .and(warp::body::content_length_limit(1024 * 1024))
        .and(warp::body::json())
        .and_then(
            move |tail: warp::path::Tail,
                  method: warp::http::Method,
                  mut query: HashMap<String, String>,
                  body: Value| {
                let last_request_time = Arc::clone(&last_request_time);
                let api_proxies = Arc::clone(&api_proxies);
                let db_manager = Arc::clone(&db_manager);
                let client_last_activity = Arc::clone(&client_last_activity);

                async move {
                    update_last_request_time(&last_request_time).await;
                    let route = format!("api/spt/playlists/{}", tail.as_str());
                    let proxy =
                        match client_proxy(&mut query, &route, &api_proxies, &client_last_activity)
                            .await
                        {
                            Ok(proxy) => proxy,
                            Err(reply) => return Ok::<_, Rejection>(reply),
                        };
                    let res = playlists::handle(
                        &proxy,
                        &db_manager,
                        method.as_str(),
                        tail.as_str(),
                        &body,
                    )
                    .await;
                    Ok::<_, Rejection>(json_reply(res))
                }
            },
        )
}

// POST api/spt/play-stats {"uris": [...]} -> {"stats": [...]}
fn construct_play_stats_route(
    api_proxies: Arc<RwLock<HashMap<u64, Arc<ApiProxy>>>>,
    db_manager: Arc<DBManager>,
    last_request_time: Arc<Mutex<Instant>>,
    client_last_activity: Arc<Mutex<HashMap<u64, Instant>>>,
) -> impl Filter<Extract = (JsonReply,), Error = Rejection> + Clone {
    warp::path("api")
        .and(warp::path("spt"))
        .and(warp::path("play-stats"))
        .and(warp::path::end())
        .and(warp::post())
        .and(warp::query::<HashMap<String, String>>())
        .and(warp::body::content_length_limit(1024 * 1024))
        .and(warp::body::json())
        .and_then(move |mut query: HashMap<String, String>, body: Value| {
            let last_request_time = Arc::clone(&last_request_time);
            let api_proxies = Arc::clone(&api_proxies);
            let db_manager = Arc::clone(&db_manager);
            let client_last_activity = Arc::clone(&client_last_activity);

            async move {
                update_last_request_time(&last_request_time).await;
                let route = "api/spt/play-stats";
                let proxy = match client_proxy(
                    &mut query,
                    route,
                    &api_proxies,
                    &client_last_activity,
                )
                .await
                {
                    Ok(proxy) => proxy,
                    Err(reply) => return Ok::<_, Rejection>(reply),
                };
                let res = play_stats(&proxy, &db_manager, &body).await;
                Ok::<_, Rejection>(json_reply(res))
            }
        })
}

async fn play_stats(
    proxy: &ApiProxy,
    db_manager: &DBManager,
    body: &Value,
) -> Result<(StatusCode, Value), ApiError> {
    let Some(uris) = body["uris"].as_array() else {
        return Err(ApiError::ResponseError400);
    };
    let uris: Vec<String> = uris
        .iter()
        .filter_map(|u| u.as_str().map(String::from))
        .collect();
    let user_id = proxy
        .account_id()
        .await
        .ok_or(ApiError::ResponseDataError)?;
    let stats = db_manager
        .play_stats(&user_id, &uris)
        .await
        .map_err(|e| playlists::db_error("play stats", e))?;
    return Ok((StatusCode::OK, serde_json::json!({ "stats": stats })));
}

// GET routes (no body)
fn construct_json_fwd_route_no_body(
    full_route: &str,
    api_proxies: Arc<RwLock<HashMap<u64, Arc<ApiProxy>>>>,
    db_manager: Arc<DBManager>,
    last_request_time: Arc<Mutex<Instant>>,
    client_last_activity: Arc<Mutex<HashMap<u64, Instant>>>,
    route_function: Option<RouteFunc>,
) -> impl Filter<Extract = (warp::reply::WithStatus<warp::reply::Json>,), Error = Rejection> + Clone
{
    let full_route = full_route.to_string();
    let path_parts: Vec<_> = full_route.split('/').map(String::from).collect();
    let mut route = warp::any().boxed();
    for part in path_parts.iter() {
        route = route.and(warp::path(part.clone())).boxed();
    }

    route = route.and(warp::get()).boxed();

    route
        .and(warp::path::end())
        .and(warp::query::<HashMap<String, String>>())
        .and_then({
            let client_last_activity = Arc::clone(&client_last_activity);
            move |mut query: HashMap<String, String>| {
                let last_request_time = Arc::clone(&last_request_time);
                let api_proxies = Arc::clone(&api_proxies);
                let db_manager = Arc::clone(&db_manager);
                let full_route = full_route.clone();
                let client_last_activity = Arc::clone(&client_last_activity);

                async move {
                    update_last_request_time(&last_request_time).await;

                    // client_id is ours, don't forward it to spotify
                    let client_id = query
                        .remove("client_id")
                        .and_then(|s| s.parse::<u64>().ok());
                    if client_id.is_none() {
                        error!("Received call to route /{} without client_id.", full_route);
                        return Ok::<_, warp::Rejection>(warp::reply::with_status(
                            warp::reply::json(&serde_json::json!({})),
                            warp::http::StatusCode::FORBIDDEN,
                        ));
                    }

                    // Update client activity
                    {
                        let mut activity_map = client_last_activity.lock().await;
                        activity_map.insert(client_id.unwrap(), Instant::now());
                    }

                    info!(
                        "Received call to route /{} from client_id {}.",
                        full_route,
                        client_id.unwrap()
                    );

                    let proxy = if let Some(id) = client_id {
                        let proxies = api_proxies.read().await;
                        proxies.get(&id).map(Arc::clone)
                    } else {
                        None
                    };
                    if proxy.is_none() {
                        error!("No proxy found for client_id {}.", client_id.unwrap());
                        return Ok::<_, warp::Rejection>(warp::reply::with_status(
                            warp::reply::json(&serde_json::json!({})),
                            warp::http::StatusCode::FORBIDDEN,
                        ));
                    }

                    let proxy = proxy.unwrap();
                    let shortened_route = &full_route["api/spt-fwd/".len()..];

                    // Try DB cache for GET requests to immutable items
                    let res = if let Some(cached_json) =
                        try_db_cache(&db_manager, shortened_route).await
                    {
                        Ok((StatusCode::OK, cached_json))
                    } else if let Some(route_function) = route_function {
                        route_function(&proxy, &db_manager, Some(&query), None).await
                    } else {
                        proxy.get(shortened_route, Some(query)).await
                    };

                    match res {
                        Ok((status, json)) => {
                            info!(
                                "Forwarding request to route /{} with status {}.",
                                full_route, status
                            );
                            Ok::<_, warp::Rejection>(warp::reply::with_status(
                                warp::reply::json(&json),
                                status,
                            ))
                        }
                        Err(err) => {
                            warn!(
                                "Forwarding request to route /{} with status {}.",
                                full_route,
                                return_response_code(err.clone())
                            );
                            Ok::<_, warp::Rejection>(warp::reply::with_status(
                                warp::reply::json(&serde_json::json!({
                                    "error": format!("Error: {}", err)
                                })),
                                return_response_code(err),
                            ))
                        }
                    }
                }
            }
        })
}

fn construct_json_fwd_route_with_body(
    route_type: RouteType,
    full_route: &str,
    api_proxies: Arc<RwLock<HashMap<u64, Arc<ApiProxy>>>>,
    last_request_time: Arc<Mutex<Instant>>,
    client_last_activity: Arc<Mutex<HashMap<u64, Instant>>>,
) -> impl Filter<Extract = (warp::reply::WithStatus<warp::reply::Json>,), Error = Rejection> + Clone
{
    let full_route = full_route.to_string();
    let path_parts: Vec<_> = full_route.split('/').map(String::from).collect();
    let mut route = warp::any().boxed();
    for part in path_parts.iter() {
        route = route.and(warp::path(part.clone())).boxed();
    }

    // GET is built by construct_json_fwd_route_no_body, but stays valid here (body ignored)
    route = match route_type {
        RouteType::Get => route.and(warp::get()).boxed(),
        RouteType::Post => route.and(warp::post()).boxed(),
        RouteType::Put => route.and(warp::put()).boxed(),
        RouteType::Delete => route.and(warp::delete()).boxed(),
    };

    route
        .and(warp::path::end())
        .and(warp::query::<HashMap<String, String>>())
        .and(warp::body::json::<serde_json::Value>())
        .and_then({
            let client_last_activity = Arc::clone(&client_last_activity);
            let full_route = full_route.clone();
            let route_type = route_type.clone();

            move |mut query: HashMap<String, String>, body: serde_json::Value| {
                let last_request_time = Arc::clone(&last_request_time);
                let api_proxies = Arc::clone(&api_proxies);
                let full_route = full_route.clone();
                let route_type = route_type.clone();
                let client_last_activity = Arc::clone(&client_last_activity);

                async move {
                    update_last_request_time(&last_request_time).await;

                    // client_id is ours, don't forward it to spotify
                    let client_id = query
                        .remove("client_id")
                        .and_then(|s| s.parse::<u64>().ok());
                    if client_id.is_none() {
                        error!("Received call to route /{} without client_id.", full_route);
                        return Ok::<_, warp::Rejection>(warp::reply::with_status(
                            warp::reply::json(&serde_json::json!({})),
                            warp::http::StatusCode::FORBIDDEN,
                        ));
                    }

                    // Update client activity
                    {
                        let mut activity_map = client_last_activity.lock().await;
                        activity_map.insert(client_id.unwrap(), Instant::now());
                    }

                    info!(
                        "Received call to route /{} from client_id {}.",
                        full_route,
                        client_id.unwrap()
                    );

                    let proxy = if let Some(id) = client_id {
                        let proxies = api_proxies.read().await;
                        proxies.get(&id).map(Arc::clone)
                    } else {
                        None
                    };
                    if proxy.is_none() {
                        error!("No proxy found for client_id {}.", client_id.unwrap());
                        return Ok::<_, warp::Rejection>(warp::reply::with_status(
                            warp::reply::json(&serde_json::json!({})),
                            warp::http::StatusCode::FORBIDDEN,
                        ));
                    }

                    let proxy = proxy.unwrap();
                    let shortened_route = &full_route["api/spt-fwd/".len()..];
                    let res = match route_type.clone() {
                        RouteType::Get => proxy.get(shortened_route, Some(query)).await,
                        RouteType::Put => proxy.put(shortened_route, Some(body), Some(query)).await,
                        RouteType::Post => {
                            proxy.post(shortened_route, Some(body), Some(query)).await
                        }
                        RouteType::Delete => {
                            proxy.delete(shortened_route, Some(body), Some(query)).await
                        }
                    };

                    match res {
                        Ok((status, json)) => {
                            info!(
                                "Forwarding request to route /{} with status {}.",
                                full_route, status
                            );
                            Ok::<_, warp::Rejection>(warp::reply::with_status(
                                warp::reply::json(&json),
                                status,
                            ))
                        }
                        Err(err) => {
                            warn!(
                                "Forwarding request to route /{} with status {}.",
                                full_route,
                                return_response_code(err.clone())
                            );
                            Ok::<_, warp::Rejection>(warp::reply::with_status(
                                warp::reply::json(&serde_json::json!({
                                    "error": format!("Error: {}", err)
                                })),
                                return_response_code(err),
                            ))
                        }
                    }
                }
            }
        })
}

fn construct_json_fwd_route(
    route_type: RouteType,
    full_route: &str,
    db_manager: Arc<DBManager>,
    api_proxies: Arc<RwLock<HashMap<u64, Arc<ApiProxy>>>>,
    last_request_time: Arc<Mutex<Instant>>,
    client_last_activity: Arc<Mutex<HashMap<u64, Instant>>>,
    route_function: Option<RouteFunc>,
) -> impl Filter<Extract = (warp::reply::WithStatus<warp::reply::Json>,), Error = Rejection> + Clone
{
    if route_type == RouteType::Get {
        construct_json_fwd_route_no_body(
            full_route,
            api_proxies,
            db_manager,
            last_request_time,
            Arc::clone(&client_last_activity),
            route_function,
        )
        .boxed()
    } else {
        construct_json_fwd_route_with_body(
            route_type,
            full_route,
            api_proxies,
            last_request_time,
            Arc::clone(&client_last_activity),
        )
        .boxed()
    }
}

pub fn routes(
    account_proxy: Arc<ApiProxy>,
    api_proxies: Arc<RwLock<HashMap<u64, Arc<ApiProxy>>>>,
    db_manager: Arc<DBManager>,
    reccobeats: Arc<ReccoBeatsProxy>,
    next_client_id: Arc<Mutex<u64>>,
    last_request_time: Arc<Mutex<Instant>>,
    client_last_activity: Arc<Mutex<HashMap<u64, Instant>>>,
) -> impl Filter<Extract = impl Reply, Error = Rejection> + Clone {
    // Define the routes
    let json_fwd_get_routes = [
        "api/spt-fwd/me/player/currently-playing", // no db stuff
        "api/spt-fwd/me/player/devices",           // no db stuff
        "api/spt-fwd/me/player/queue",             // no db stuff
        "api/spt-fwd/me/player/recently-played",   // no db stuff
        "api/spt-fwd/me/player",                   // no db stuff
        "api/spt-fwd/search",                      // no db stuff
    ];

    let initial_route = construct_json_fwd_route(
        RouteType::Get,
        json_fwd_get_routes[0],
        Arc::clone(&db_manager),
        Arc::clone(&api_proxies),
        Arc::clone(&last_request_time),
        Arc::clone(&client_last_activity),
        route_function_mapper(json_fwd_get_routes[0]),
    )
    .boxed();
    let api_routes = json_fwd_get_routes
        .iter()
        .skip(1)
        .map(|route| {
            construct_json_fwd_route(
                RouteType::Get,
                route,
                Arc::clone(&db_manager),
                Arc::clone(&api_proxies),
                Arc::clone(&last_request_time),
                Arc::clone(&client_last_activity),
                route_function_mapper(route),
            )
        })
        .fold(initial_route, |acc, route| acc.or(route).unify().boxed());

    let json_fwd_put_routes = [
        "api/spt-fwd/me/player/play",   // no db stuff
        "api/spt-fwd/me/player/pause",  // no db stuff
        "api/spt-fwd/me/player",        // no db stuff
        "api/spt-fwd/me/player/seek",   // no db stuff
        "api/spt-fwd/me/player/volume", // no db stuff
    ];
    let api_routes = json_fwd_put_routes
        .iter()
        .map(|route| {
            construct_json_fwd_route(
                RouteType::Put,
                route,
                Arc::clone(&db_manager),
                Arc::clone(&api_proxies),
                Arc::clone(&last_request_time),
                Arc::clone(&client_last_activity),
                route_function_mapper(json_fwd_get_routes[0]),
            )
        })
        .fold(api_routes, |acc, route| acc.or(route).unify().boxed());

    let json_fwd_post_routes = [
        "api/spt-fwd/me/player/next",     // no db stuff
        "api/spt-fwd/me/player/previous", // no db stuff
        "api/spt-fwd/me/player/queue",    // no db stuff
    ];
    let api_routes = json_fwd_post_routes
        .iter()
        .map(|route| {
            construct_json_fwd_route(
                RouteType::Post,
                route,
                Arc::clone(&db_manager),
                Arc::clone(&api_proxies),
                Arc::clone(&last_request_time),
                Arc::clone(&client_last_activity),
                route_function_mapper(json_fwd_get_routes[0]),
            )
        })
        .fold(api_routes, |acc, route| acc.or(route).unify().boxed());

    //single-item lookups by spotify id, e.g. "api/spt-fwd/tracks/{id}"
    let lookup_by_id_routes: Vec<(&'static str, &'static str)> = vec![
        ("tracks", "track"),
        ("albums", "album"),
        ("artists", "artist"),
        ("episodes", "episode"),
        ("shows", "show"),
        ("playlists", "playlist"),
    ];
    let api_routes = lookup_by_id_routes
        .into_iter()
        .map(|(prefix, spotify_uri_type)| {
            construct_lookup_by_id_route(
                prefix,
                spotify_uri_type,
                Arc::clone(&api_proxies),
                Arc::clone(&db_manager),
                Arc::clone(&reccobeats),
                Arc::clone(&last_request_time),
                Arc::clone(&client_last_activity),
            )
        })
        .fold(api_routes, |acc, route| acc.or(route).unify().boxed());

    // every item of a collection, e.g. api/spt-fwd/playlists/{id}/items
    let api_routes = [
        ("playlists", "items"),
        ("albums", "tracks"),
        ("shows", "episodes"),
    ]
    .into_iter()
    .map(|(prefix, sub)| {
        construct_all_items_route(
            prefix,
            sub,
            Arc::clone(&api_proxies),
            Arc::clone(&db_manager),
            Arc::clone(&reccobeats),
            Arc::clone(&last_request_time),
            Arc::clone(&client_last_activity),
        )
    })
    .fold(api_routes, |acc, route| acc.or(route).unify().boxed());

    let api_routes = api_routes
        .or(construct_audio_features_route(
            Arc::clone(&api_proxies),
            Arc::clone(&db_manager),
            Arc::clone(&reccobeats),
            Arc::clone(&last_request_time),
            Arc::clone(&client_last_activity),
        ))
        .unify()
        .or(construct_play_stats_route(
            Arc::clone(&api_proxies),
            Arc::clone(&db_manager),
            Arc::clone(&last_request_time),
            Arc::clone(&client_last_activity),
        ))
        .unify()
        .or(construct_my_playlists_route(
            Arc::clone(&api_proxies),
            Arc::clone(&db_manager),
            Arc::clone(&last_request_time),
            Arc::clone(&client_last_activity),
        ))
        .unify()
        .or(construct_playlist_route(
            Arc::clone(&api_proxies),
            Arc::clone(&db_manager),
            Arc::clone(&last_request_time),
            Arc::clone(&client_last_activity),
        ))
        .unify()
        .boxed();

    let ping_route = warp::path("ping").and(warp::path::end()).and_then({
        let last_request_time = Arc::clone(&last_request_time);
        move || {
            let last_request_time = Arc::clone(&last_request_time);
            info!("Received call to route /ping.",);
            async move {
                update_last_request_time(&last_request_time).await;
                let v: Value = serde_json::json!({ "status": "ok" });
                return Ok::<_, warp::Rejection>(warp::reply::json(&v));
            }
        }
    });

    let root_route = warp::path::end().and_then({
        let last_request_time = Arc::clone(&last_request_time);
        move || {
            info!("Received call to route /.",);
            let last_request_time = Arc::clone(&last_request_time);
            async move {
                update_last_request_time(&last_request_time).await;
                return Ok::<_, warp::Rejection>(warp::reply::html("SPT Server is running!"));
            }
        }
    });

    let init_route = warp::path("init").and(warp::path::end()).and_then({
        let last_request_time = Arc::clone(&last_request_time);
        let api_proxies = Arc::clone(&api_proxies);
        let next_client_id = Arc::clone(&next_client_id);
        let client_last_activity = Arc::clone(&client_last_activity);
        let account_proxy = Arc::clone(&account_proxy);

        move || {
            info!("Received call to route /init.",);

            let last_request_time = Arc::clone(&last_request_time);
            let api_proxies = Arc::clone(&api_proxies);
            let next_client_id = Arc::clone(&next_client_id);
            let client_last_activity = Arc::clone(&client_last_activity);
            let account_proxy = Arc::clone(&account_proxy);

            async move {
                update_last_request_time(&last_request_time).await;

                let mut next_client_id_g = next_client_id.lock().await;

                let client_id_val = *next_client_id_g;
                *next_client_id_g += 1;

                {
                    // every client_id shares the account's proxy
                    let mut api_proxies = api_proxies.write().await;
                    api_proxies.insert(client_id_val, account_proxy);

                    debug!("Added client_id {} to API proxy map.", client_id_val);
                }
                {
                    let mut activity_map = client_last_activity.lock().await;
                    activity_map.insert(client_id_val, Instant::now());
                }

                let v: Value = serde_json::json!({ "client_id": client_id_val });
                return Ok::<_, warp::Rejection>(warp::reply::json(&v));
            }
        }
    });

    let auth_cb_route = warp::path("auth")
        .and(warp::path("cb"))
        .and(warp::path::end())
        .and(warp::query::<std::collections::HashMap<String, String>>())
        .and_then({
            let last_request_time = Arc::clone(&last_request_time);

            move |query: std::collections::HashMap<String, String>| {
                let last_request_time = Arc::clone(&last_request_time);
                let proxy = Arc::clone(&account_proxy);

                async move {
                    update_last_request_time(&last_request_time).await;

                    // proxy state, not a client_id
                    let state = query.get("state");
                    if state != Some(&proxy.auth_state()) {
                        error!("Received call to route /auth/cb with state {:?}.", state);
                        return Ok::<_, warp::Rejection>(warp::reply::html(
                            "Sorry, something went wrong.",
                        ));
                    }

                    info!("Received call to route /auth/cb.");

                    if let Some(code) = query.get("code") {
                        proxy.set_cb_auth_code(code.to_owned()).await;
                    } else {
                        error!("No callback authorization code found.");
                        return Ok::<_, warp::Rejection>(warp::reply::html(
                            "Sorry, something went wrong.",
                        ));
                    }

                    info!("Set callback authorization code.");

                    return Ok::<_, warp::Rejection>(warp::reply::html(
                        "Authorization received. You may close this tab.",
                    ));
                }
            }
        });

    return api_routes
        // .or(now_route)
        .or(ping_route)
        .or(init_route)
        .or(auth_cb_route)
        .or(root_route);
}

// no route needs a custom function now: play/skip/replay analytics come from the
// now-playing poll in server.rs which also sees changes made in other apps
fn route_function_mapper(_full_route: &str) -> Option<RouteFunc> {
    return None;
}

async fn update_last_request_time(last_request_time: &Arc<Mutex<Instant>>) {
    let mut last_time = last_request_time.lock().await;
    *last_time = Instant::now();
}
