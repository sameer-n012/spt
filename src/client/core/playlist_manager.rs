use crate::client::core::items::Item;
use crate::client::local_api_proxy::ApiProxy;
use crate::util::uri_helper::{get_id_from_uri, get_uri_type, UriType};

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
}
