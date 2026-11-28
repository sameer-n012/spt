use crate::client::core::items::Item;
use crate::client::local_api_proxy::ApiProxy;
use crate::util::uri_helper::{get_id_from_uri, get_uri_type, UriType};
use serde_json::Value;
use std::collections::HashMap;

// ids per request
const FEATURE_BATCH: usize = 100;
// search results per type per request (dev mode max)
const SEARCH_PAGE: u8 = 10;
pub const SEARCH_TYPES: &[&str] = &["track", "album", "artist", "playlist", "show", "episode"];

#[derive(Debug)]
pub struct SearchManager<'a> {
    api_manager: &'a mut ApiProxy,
}

impl<'a> SearchManager<'a> {
    pub fn new(api_manager: &'a mut ApiProxy) -> Self {
        return SearchManager { api_manager };
    }

    pub async fn lookup(&self, uri: &str) -> Result<Item, String> {
        let id = get_id_from_uri(uri).ok_or(format!("Error: bad uri {}", uri))?;
        let prefix = match get_uri_type(uri) {
            UriType::Track => "tracks",
            UriType::Episode => "episodes",
            UriType::Album => "albums",
            UriType::Artist => "artists",
            UriType::Playlist => "playlists",
            UriType::Show => "shows",
            UriType::Unknown => return Err(format!("Error: can't look up {}", uri)),
        };
        let endpoint = format!("api/spt-fwd/{}/{}", prefix, id);
        let (_, json) = self
            .api_manager
            .get(&endpoint, None)
            .await
            .map_err(|e| format!("Error: couldn't get {}: {}", uri, e))?;
        return Item::from_json(&json).ok_or(format!("Error: couldn't get {}", uri));
    }

    pub async fn search(&self, query: &str, types: &[String], n: u8) -> Result<Vec<Item>, String> {
        let mut found: Vec<Vec<Item>> = vec![Vec::new(); types.len()];
        let mut open: Vec<usize> = (0..types.len()).collect();
        let mut offset = 0;
        while !open.is_empty() && offset < n {
            let limit = SEARCH_PAGE.min(n - offset);
            let type_list: Vec<&str> = open.iter().map(|&i| types[i].as_str()).collect();
            let params = HashMap::from([
                ("q".to_string(), query.to_string()),
                ("type".to_string(), type_list.join(",")),
                ("limit".to_string(), limit.to_string()),
                ("offset".to_string(), offset.to_string()),
            ]);
            let (_, json) = self
                .api_manager
                .get("api/spt-fwd/search", Some(params))
                .await
                .map_err(|e| format!("Error: couldn't search: {}", e))?;
            // results are under the plural type name, e.g. "tracks"
            open.retain(|&i| {
                let page = &json[format!("{}s", types[i])];
                found[i].extend(Item::from_array(&page["items"]));
                return !page["next"].is_null();
            });
            offset += limit;
        }
        return Ok(found.into_iter().flatten().collect());
    }

    // returns {play_count, skip_count, replay_count, recency}
    // only returns items with play data
    pub async fn play_stats(&self, uris: &[String]) -> Result<HashMap<String, Value>, String> {
        let body = serde_json::json!({ "uris": uris });
        let (_, json) = self
            .api_manager
            .post("api/spt/play-stats", Some(body), None)
            .await
            .map_err(|e| format!("Error: couldn't get play stats: {}", e))?;
        return Ok(json["stats"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| Some((s["uri"].as_str()?.to_string(), s.clone())))
            .collect());
    }

    pub async fn audio_features(&self, uris: &[String]) -> Result<HashMap<String, Value>, String> {
        let ids: Vec<String> = uris.iter().filter_map(|u| get_id_from_uri(u)).collect();
        let mut result = HashMap::new();
        for chunk in ids.chunks(FEATURE_BATCH) {
            let params = HashMap::from([("ids".to_string(), chunk.join(","))]);
            let (_, json) = self
                .api_manager
                .get("api/spt-fwd/audio-features", Some(params))
                .await
                .map_err(|e| format!("Error: couldn't get audio features: {}", e))?;
            for features in json["audio_features"].as_array().into_iter().flatten() {
                if let Some(uri) = features["uri"].as_str() {
                    result.insert(uri.to_string(), features.clone());
                }
            }
        }
        return Ok(result);
    }
}
