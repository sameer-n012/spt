// what the window shows of playlists and tracks, made from the client's items
use serde::Serialize;
use serde_json::Value;
use spt::client::core::items::Item;
use spt::util::uri_helper::is_local_playlist;

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaylistKind {
    Own,
    Followed,
    Local, // not on spotify yet
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Playlist {
    pub uri: String,
    pub name: String,
    pub kind: PlaylistKind,
    pub count: Option<u64>, // not known for every playlist
}

impl Playlist {
    pub fn from_item(item: &Item) -> Playlist {
        let data = item.data.as_ref().unwrap_or(&Value::Null);
        let kind = if is_local_playlist(&item.id) {
            PlaylistKind::Local
        } else if data["ours"] == false {
            PlaylistKind::Followed
        } else {
            PlaylistKind::Own
        };
        return Playlist {
            uri: item.id.clone(),
            name: text(&data["name"]).unwrap_or(item.id.clone()),
            kind,
            // spotify renamed tracks to items, some answers still have the old name
            count: data["items"]["total"]
                .as_u64()
                .or(data["tracks"]["total"].as_u64()),
        };
    }
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub uri: String,
    pub name: String,
    pub by: Option<String>,
    pub duration_ms: Option<u64>,
    // only if a step needed the audio features, see commands::audio_features
    pub tempo: Option<f64>,
    pub energy: Option<f64>,
}

impl Row {
    pub fn from_item(item: &Item) -> Row {
        let data = item.data.as_ref().unwrap_or(&Value::Null);
        let artists: Vec<&str> = data["artists"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a["name"].as_str())
            .collect();
        let by = match artists.is_empty() {
            false => Some(artists.join(", ")),
            true => [
                &data["show"]["name"],
                &data["owner"]["display_name"],
                &data["publisher"],
            ]
            .into_iter()
            .find_map(text),
        };
        return Row {
            uri: item.id.clone(),
            name: text(&data["name"]).unwrap_or(item.id.clone()),
            by,
            duration_ms: data["duration_ms"].as_u64(),
            tempo: data["audio_features"]["tempo"].as_f64(),
            energy: data["audio_features"]["energy"].as_f64(),
        };
    }
}

fn text(value: &Value) -> Option<String> {
    return value
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(json: Value) -> Item {
        return Item::from_json(&json).unwrap();
    }

    #[test]
    fn playlist_kinds_and_counts() {
        let playlist = |uri: &str, rest: Value| {
            let mut json = json!({ "uri": uri, "name": "x" });
            json.as_object_mut()
                .unwrap()
                .extend(rest.as_object().unwrap().clone());
            let playlist = Playlist::from_item(&item(json));
            return (playlist.kind, playlist.count);
        };
        let uri = "spotify:playlist:a";
        assert_eq!(
            playlist(uri, json!({"ours": true, "items": {"total": 3}})),
            (PlaylistKind::Own, Some(3))
        );
        assert_eq!(
            playlist(uri, json!({"ours": false, "tracks": {"total": 4}})),
            (PlaylistKind::Followed, Some(4))
        );
        assert_eq!(
            playlist("spt:playlist:1", json!({"ours": true})),
            (PlaylistKind::Local, None)
        );
    }

    #[test]
    fn rows() {
        let track = json!({"uri": "spotify:track:a", "name": "A",
            "artists": [{"name": "X"}, {"name": "Y"}]});
        assert_eq!(Row::from_item(&item(track)).by.as_deref(), Some("X, Y"));
        let episode = json!({"uri": "spotify:episode:a", "name": "E", "show": {"name": "S"}});
        assert_eq!(Row::from_item(&item(episode)).by.as_deref(), Some("S"));
        let bare = Row::from_item(&Item::new("spotify:track:b", None));
        assert_eq!((bare.name.as_str(), bare.by), ("spotify:track:b", None));
    }
}
