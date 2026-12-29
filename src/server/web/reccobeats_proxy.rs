use crate::server::db::db_manager::DBManager;
use crate::util::errors::{self, ApiError};
use crate::util::uri_helper::get_id_from_uri;
use log::{debug, warn};
use reqwest::{Client, StatusCode};
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::RwLock;

// reccobeats only takes <=40 ids per request + rate limit times
const BATCH_SIZE: usize = 40;
const BATCH_PAUSE: Duration = Duration::from_millis(500);
// tracks that reccobeats doesn't know are not asked for again for this time
const UNKNOWN_FOR: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug)]
pub struct ReccoBeatsProxy {
    client: Client,
    base_url: String,
    backoff: RwLock<SystemTime>,
    unknown: RwLock<HashMap<String, Instant>>, // spotify id, time requested
}

impl ReccoBeatsProxy {
    pub fn new(base_url: String) -> Self {
        return ReccoBeatsProxy {
            client: Client::new(),
            base_url,
            backoff: RwLock::new(SystemTime::now()),
            unknown: RwLock::new(HashMap::new()),
        };
    }

    // audio features for one spotify track id, none if reccobeats doesn't know track
    pub async fn audio_features(&self, spotify_id: &str) -> Result<Option<Value>, ApiError> {
        let mut found = self.audio_features_batch(&[spotify_id.to_string()]).await?;
        return Ok(found.remove(spotify_id));
    }

    // batched version of audio_features()
    pub async fn audio_features_batch(
        &self,
        spotify_ids: &[String],
    ) -> Result<HashMap<String, Value>, ApiError> {
        if *self.backoff.read().await > SystemTime::now() {
            return Err(ApiError::ResponseError429);
        }

        // /v1/track/{id}/audio-features only takes reccobeats ids,
        // this route takes spotify ids
        let url = format!("{}/v1/audio-features", self.base_url);
        let response = match self
            .client
            .get(&url)
            .query(&[("ids", spotify_ids.join(","))])
            .send()
            .await
        {
            Ok(res) => res,
            Err(_) => return Err(ApiError::RequestError),
        };

        let status = response.status();
        match status {
            StatusCode::OK => {
                let json: Value = response
                    .json()
                    .await
                    .map_err(|_| ApiError::ResponseParseError)?;

                // results aren't in request order and don't echo the requested ids
                // the spotify id is the end of the spotify url
                let mut found = HashMap::new();
                for item in json["content"].as_array().into_iter().flatten() {
                    if let Some(id) = item["href"].as_str().and_then(|h| h.rsplit('/').next()) {
                        found.insert(id.to_string(), item.clone());
                    }
                }
                return Ok(found);
            }
            StatusCode::TOO_MANY_REQUESTS => {
                let retry_after = response
                    .headers()
                    .get("Retry-After")
                    .and_then(|header| header.to_str().ok())
                    .and_then(|value| value.parse::<u64>().ok())
                    .unwrap_or(5);
                *self.backoff.write().await = SystemTime::now() + Duration::from_secs(retry_after);
                return Err(ApiError::ResponseError429);
            }
            _ => return Err(errors::return_response_error(status)),
        }
    }

    // fetches and stores a cached track's audio features
    pub async fn cache_audio_features(&self, db_manager: &DBManager, uri: &str) {
        let Some(spotify_id) = get_id_from_uri(uri) else {
            return;
        };
        match self.audio_features(&spotify_id).await {
            Ok(Some(features)) => {
                if let Err(e) = db_manager.save_audio_features(uri, &features).await {
                    warn!("Failed to save audio features for {}: {}.", uri, e);
                }
            }
            Ok(None) => debug!("ReccoBeats has no audio features for {}.", uri),
            Err(e) => warn!("Failed to get audio features for {}: {}.", uri, e),
        }
    }

    // gets features for each track uri from db and reccobeats, saves to db.
    // if reccobeats fails, returns without the features for those tracks
    pub async fn features_for(&self, db_manager: &DBManager, uris: &[String]) -> Vec<Value> {
        let mut result = Vec::new();
        let mut missing = Vec::new();
        for uri in uris {
            match db_manager.get_audio_features(uri).await {
                Ok(Some(features)) => result.push(with_uri(features, uri)),
                _ => missing.extend(get_id_from_uri(uri).map(|id| (uri, id))),
            }
        }
        {
            let mut unknown = self.unknown.write().await;
            unknown.retain(|_, asked| asked.elapsed() < UNKNOWN_FOR);
            missing.retain(|(_, id)| !unknown.contains_key(id));
        }

        for (i, chunk) in missing.chunks(BATCH_SIZE).enumerate() {
            if i > 0 {
                tokio::time::sleep(BATCH_PAUSE).await;
            }
            let ids: Vec<String> = chunk.iter().map(|(_, id)| id.clone()).collect();
            let found = match self.audio_features_batch(&ids).await {
                Ok(found) => found,
                Err(e) => {
                    warn!(
                        "Failed to get audio features for {} tracks: {}.",
                        ids.len(),
                        e
                    );
                    break;
                }
            };
            for (uri, id) in chunk {
                let Some(features) = found.get(id) else {
                    let mut unknown = self.unknown.write().await;
                    unknown.insert(id.clone(), Instant::now());
                    continue;
                };
                if let Err(e) = db_manager.save_audio_features(uri, features).await {
                    warn!("Failed to save audio features for {}: {}.", uri, e);
                }
                result.push(with_uri(features.clone(), uri));
            }
        }
        return result;
    }
}

fn with_uri(mut features: Value, uri: &str) -> Value {
    features["uri"] = Value::from(uri);
    return features;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use warp::Filter;

    fn recorded() -> Value {
        return serde_json::json!({"content": [
            {"id": "834913ac-02bd-4134-a793-ec99eb5309f3",
             "href": "https://open.spotify.com/track/1fJFuvU2ldmeAm5nFIHcPP",
             "isrc": "USMC10110874", "acousticness": 7.15E-4, "danceability": 0.579,
             "energy": 0.928, "instrumentalness": 0.0, "key": 0, "liveness": 0.18,
             "loudness": -4.344, "mode": 1, "speechiness": 0.0411, "tempo": 95.594,
             "valence": 0.882},
            {"id": "50d5433c-969e-4d38-b3da-f23dc5a0cbf8",
             "href": "https://open.spotify.com/track/0EdMqiKs9LKXhspeQhl4RZ",
             "isrc": "GBAHT1901181", "acousticness": 6.44E-4, "danceability": 0.544,
             "energy": 0.892, "instrumentalness": 0.00266, "key": 9, "liveness": 0.0832,
             "loudness": -3.212, "mode": 0, "speechiness": 0.0591, "tempo": 118.005,
             "valence": 0.317}
        ]});
    }

    // reccobeats mock
    fn mock_server() -> (String, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let route = warp::path!("v1" / "audio-features")
            .and(warp::query::<HashMap<String, String>>())
            .map(move |q: HashMap<String, String>| {
                counter.fetch_add(1, Ordering::SeqCst);
                let ids = q.get("ids").cloned().unwrap_or_default();
                if ids == "limited" {
                    return warp::reply::with_status(
                        warp::reply::json(&serde_json::json!({})),
                        warp::http::StatusCode::TOO_MANY_REQUESTS,
                    );
                }
                let content: Vec<Value> = recorded()["content"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|item| {
                        let href = item["href"].as_str().unwrap();
                        ids.split(',').any(|id| href.ends_with(id))
                    })
                    .cloned()
                    .collect();
                let body = serde_json::json!({ "content": content });
                warp::reply::with_status(warp::reply::json(&body), warp::http::StatusCode::OK)
            });
        let (addr, server) = warp::serve(route).bind_ephemeral(([127, 0, 0, 1], 0));
        tokio::spawn(server);
        return (format!("http://{}", addr), calls);
    }

    #[tokio::test]
    async fn audio_features_matches_by_spotify_id() {
        let (url, _) = mock_server();
        let recco = ReccoBeatsProxy::new(url);

        let features = recco
            .audio_features("0EdMqiKs9LKXhspeQhl4RZ")
            .await
            .unwrap();
        assert_eq!(features.unwrap()["tempo"], 118.005);
        let features = recco
            .audio_features("1fJFuvU2ldmeAm5nFIHcPP")
            .await
            .unwrap();
        assert_eq!(features.unwrap()["tempo"], 95.594);
        assert_eq!(recco.audio_features("unknown").await.unwrap(), None);
    }

    #[tokio::test]
    async fn features_for_uses_db_then_one_batch() {
        let (url, calls) = mock_server();
        let recco = ReccoBeatsProxy::new(url);
        let path = std::env::temp_dir().join(format!("spt_rb_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut db = DBManager::new(path.to_str().unwrap().to_string(), 0);
        db.setup().await.unwrap();

        let track = serde_json::json!({
            "uri": "spotify:track:0EdMqiKs9LKXhspeQhl4RZ", "name": "T", "track_number": 1,
            "disc_number": 1, "duration_ms": 1000, "explicit": false, "artists": [],
            "album": {"uri": "spotify:album:a", "name": "A", "album_type": "album",
                      "release_date": "2020-01-01"}
        });
        db.cache_item_from_api("spotify:track:0EdMqiKs9LKXhspeQhl4RZ", &track)
            .await
            .unwrap();

        let uris: Vec<String> = [
            "0EdMqiKs9LKXhspeQhl4RZ",
            "1fJFuvU2ldmeAm5nFIHcPP",
            "unknown",
        ]
        .iter()
        .map(|id| format!("spotify:track:{}", id))
        .collect();
        let tempos = |features: Vec<Value>| {
            let mut t: Vec<String> = features
                .iter()
                .map(|f| format!("{} {}", f["uri"].as_str().unwrap(), f["tempo"]))
                .collect();
            t.sort();
            t
        };
        let expected = [
            "spotify:track:0EdMqiKs9LKXhspeQhl4RZ 118.005",
            "spotify:track:1fJFuvU2ldmeAm5nFIHcPP 95.594",
        ];

        assert_eq!(tempos(recco.features_for(&db, &uris).await), expected);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        assert_eq!(tempos(recco.features_for(&db, &uris).await), expected);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        let unknown = [uris[2].clone()];
        assert!(recco.features_for(&db, &unknown).await.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!(db
            .get_audio_features("spotify:track:0EdMqiKs9LKXhspeQhl4RZ")
            .await
            .unwrap()
            .is_some());

        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn rate_limit_sets_backoff_and_skips_calls() {
        let (url, calls) = mock_server();
        let recco = ReccoBeatsProxy::new(url);

        assert!(matches!(
            recco.audio_features("limited").await,
            Err(ApiError::ResponseError429)
        ));
        assert!(matches!(
            recco.audio_features("1fJFuvU2ldmeAm5nFIHcPP").await,
            Err(ApiError::ResponseError429)
        ));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
