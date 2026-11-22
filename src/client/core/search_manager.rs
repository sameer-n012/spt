use crate::client::core::items::Item;
use crate::client::local_api_proxy::ApiProxy;
use crate::util::uri_helper::{get_id_from_uri, get_uri_type, UriType};
use serde_json::Value;
use std::collections::HashMap;

// ids per request
const FEATURE_BATCH: usize = 100;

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
        let endpoint = match get_uri_type(uri) {
            UriType::Track => format!("api/spt-fwd/tracks/{}", id),
            UriType::Episode => format!("api/spt-fwd/episodes/{}", id),
            _ => return Err(format!("Error: can't look up {}", uri)),
        };
        let (_, json) = self
            .api_manager
            .get(&endpoint, None)
            .await
            .map_err(|e| format!("Error: couldn't get {}: {}", uri, e))?;
        return Item::from_json(&json).ok_or(format!("Error: couldn't get {}", uri));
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
