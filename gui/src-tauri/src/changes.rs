// playlist changes that are only in spt so far, and sending them to spotify
use serde::Serialize;
use serde_json::Value;
use spt::client::core::playlist_manager::{PlaylistManager, SyncOp};

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Pending {
    pub uri: String,
    pub name: String,
    pub changes: Vec<String>, // "Add 3 tracks", oldest first
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pushed {
    pub uri: String, // a local playlist gets a new one on spotify
    pub deleted: bool,
    pub merged: bool,             // the playlist had also changed on spotify
    pub conflict: Option<String>, // why it stopped. what is left stays pending
    pub pushed: u64,
    pub total: u64,
}

pub async fn pending(api: &PlaylistManager<'_>) -> Result<Vec<Pending>, String> {
    let json = api.sync_json(&SyncOp::Pending, None).await?;
    return Ok(list(&json["playlists"]).iter().map(Pending::new).collect());
}

pub async fn push(api: &PlaylistManager<'_>, uri: &str) -> Result<Pushed, String> {
    let op = SyncOp::Push { ours: false };
    let json = api.sync_json(&op, Some(&[uri.to_string()])).await?;
    return json["results"]
        .get(0)
        .map(|r| Pushed::new(r, uri))
        .ok_or("the server did not say what it pushed".to_string());
}

pub async fn discard(api: &PlaylistManager<'_>, uri: &str) -> Result<(), String> {
    api.sync_json(&SyncOp::Discard, Some(&[uri.to_string()]))
        .await?;
    return Ok(());
}

impl Pending {
    fn new(json: &Value) -> Pending {
        let uri = json["uri"].as_str().unwrap_or_default().to_string();
        return Pending {
            name: json["name"].as_str().unwrap_or(&uri).to_string(),
            changes: list(&json["changes"]).iter().map(change_text).collect(),
            uri,
        };
    }
}

impl Pushed {
    fn new(json: &Value, uri: &str) -> Pushed {
        return Pushed {
            uri: json["new_uri"].as_str().unwrap_or(uri).to_string(),
            deleted: json["deleted"] == true,
            merged: json["merged"] == true,
            conflict: json["conflict"].as_str().map(str::to_string),
            pushed: json["pushed"].as_u64().unwrap_or(0),
            total: json["total"].as_u64().unwrap_or(0),
        };
    }
}

fn change_text(change: &Value) -> String {
    let n = change["items"].as_u64().unwrap_or(0);
    let tracks = format!("{} track{}", n, if n == 1 { "" } else { "s" });
    return match change["op"].as_str().unwrap_or("?") {
        "create" => format!("New playlist with {}", tracks),
        "add" => format!("Add {}", tracks),
        "remove" => format!("Remove {}", tracks),
        "dedupe" => "Remove repeats".to_string(),
        "delete" => "Delete the playlist".to_string(),
        op => op.to_string(),
    };
}

fn list(json: &Value) -> &[Value] {
    return json.as_array().map_or(&[], Vec::as_slice);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pending_changes_as_text() {
        let pending = Pending::new(&json!({"uri": "spt:playlist:2", "name": "Mix", "changes": [
            {"op": "create", "items": 3}, {"op": "add", "items": 1}, {"op": "dedupe", "items": null}
        ]}));
        assert_eq!(pending.name, "Mix");
        assert_eq!(
            pending.changes,
            [
                "New playlist with 3 tracks",
                "Add 1 track",
                "Remove repeats"
            ]
        );
        let unnamed = Pending::new(&json!({"uri": "spotify:playlist:a", "name": null}));
        assert_eq!(unnamed.name, "spotify:playlist:a");
    }

    #[test]
    fn push_results() {
        let created = json!({"new_uri": "spotify:playlist:x", "pushed": 2, "total": 2});
        let pushed = Pushed::new(&created, "spt:playlist:2");
        assert_eq!(
            (pushed.uri.as_str(), pushed.merged),
            ("spotify:playlist:x", false)
        );
        assert_eq!(pushed.conflict, None);
        let stopped = json!({"new_uri": null, "pushed": 1, "total": 3, "conflict": "nope"});
        let pushed = Pushed::new(&stopped, "spotify:playlist:y");
        assert_eq!(pushed.uri, "spotify:playlist:y");
        assert_eq!(
            (pushed.conflict.as_deref(), pushed.pushed),
            (Some("nope"), 1)
        );
    }
}
