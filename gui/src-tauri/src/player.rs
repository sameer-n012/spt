// the player panel: what is playing, and the buttons
use crate::library::Row;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use spt::client::cli::eval::PlayerApi;
use spt::client::core::items::Item;
use spt::client::core::playback_manager::{
    PlayRequest, PlaybackManager, PlayerStatus, Repeat, NO_DEVICE, REFUSED,
};

const RECENT: u8 = 30; // tracks in the tab

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Player {
    pub item: Option<Row>, // None for ads
    pub is_playing: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub progress_ms: u64,
    pub device: Option<Device>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Device {
    pub id: Option<String>, // None = can't be picked from here
    pub name: String,
    pub volume: Option<u8>, // None = can't be set from here
}

impl Player {
    fn from_status(status: PlayerStatus) -> Player {
        return Player {
            item: status.item.as_ref().map(Row::from_item),
            is_playing: status.is_playing,
            shuffle: status.shuffle,
            repeat: status.repeat,
            progress_ms: status.progress_ms,
            device: status.device.map(|d| Device {
                id: d.id,
                name: d.name,
                volume: d.volume,
            }),
        };
    }
}

impl Device {
    fn from_item(item: &Item) -> Option<Device> {
        let id = item.id.strip_prefix("device:")?;
        let data = item.data.as_ref().unwrap_or(&Value::Null);
        // restricted devices don't accept commands
        if data["is_restricted"] == true {
            return None;
        }
        return Some(Device {
            id: Some(id.to_string()),
            name: data["name"].as_str().unwrap_or(id).to_string(),
            volume: data["volume_percent"]
                .as_u64()
                .and_then(|v| u8::try_from(v).ok()),
        });
    }
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PlayerAction {
    Play,
    Pause,
    Next,
    Previous,
    Seek { ms: u64 },
    Volume { level: u8 },
    Shuffle { on: bool },
    Repeat { mode: Repeat },
    Device { id: String },
}

// None = no active device
pub async fn status(api: &PlaybackManager<'_>) -> Result<Option<Player>, String> {
    let status = api.status().await.map_err(for_window)?;
    return Ok(status.map(Player::from_status));
}

pub async fn devices(api: &PlaybackManager<'_>) -> Result<Vec<Device>, String> {
    let items = api.devices().await.map_err(for_window)?;
    return Ok(items.iter().filter_map(Device::from_item).collect());
}

pub async fn up_next(api: &PlaybackManager<'_>) -> Result<Vec<Row>, String> {
    let items = api.queue().await.map_err(for_window)?;
    return Ok(items.iter().map(Row::from_item).collect());
}

// the last played one first
pub async fn recent(api: &PlaybackManager<'_>) -> Result<Vec<Row>, String> {
    let items = api.recent(RECENT).await.map_err(for_window)?;
    return Ok(items.iter().map(Row::from_item).collect());
}

pub async fn act(api: &PlaybackManager<'_>, action: &PlayerAction) -> Result<(), String> {
    let result = match action {
        PlayerAction::Play => api.play().await.map(drop),
        PlayerAction::Pause => api.pause().await.map(drop),
        PlayerAction::Next => api.next(1).await.map(drop),
        PlayerAction::Previous => api.previous(1).await.map(drop),
        PlayerAction::Seek { ms } => api.seek(*ms).await,
        PlayerAction::Volume { level } => api.set_volume((*level).min(100)).await.map(drop),
        PlayerAction::Shuffle { on } => api.set_shuffle(*on).await,
        PlayerAction::Repeat { mode } => api.set_repeat(*mode).await,
        PlayerAction::Device { id } => api.transfer(id, "").await.map(drop),
    };
    return result.map_err(for_window);
}

// plays these tracks from uris[first] on
pub async fn play(
    api: &PlaybackManager<'_>,
    uris: Vec<String>,
    first: usize,
) -> Result<(), String> {
    let request = PlayRequest::Items { uris, first };
    return api.start(&request).await.map_err(for_window);
}

// an error says how many tracks are in the queue already
pub async fn queue(api: &PlaybackManager<'_>, uris: &[String]) -> Result<(), String> {
    return match api.queue_add(uris).await {
        Ok(_) => Ok(()),
        Err(e) => Err(e
            .replace(NO_DEVICE, "No active device, pick one in the player")
            .replace(REFUSED, "Spotify doesn’t allow this right now")),
    };
}

// the client's messages name commands of the terminal, the window has buttons
fn for_window(message: String) -> String {
    if message.contains(NO_DEVICE) {
        return "No active device. Pick one, wait a moment and try again".to_string();
    }
    if message.contains(REFUSED) {
        return "Spotify doesn’t allow this right now".to_string();
    }
    return message;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn actions_from_the_window() {
        let action = |json: Value| serde_json::from_value::<PlayerAction>(json);
        assert_eq!(action(json!({"kind": "play"})).unwrap(), PlayerAction::Play);
        assert_eq!(
            action(json!({"kind": "seek", "ms": 1500})).unwrap(),
            PlayerAction::Seek { ms: 1500 }
        );
        assert_eq!(
            action(json!({"kind": "shuffle", "on": true})).unwrap(),
            PlayerAction::Shuffle { on: true }
        );
        assert_eq!(
            action(json!({"kind": "repeat", "mode": "one"})).unwrap(),
            PlayerAction::Repeat { mode: Repeat::One }
        );
        assert!(action(json!({"kind": "volume", "level": -1})).is_err());
    }

    #[test]
    fn devices_without_restricted_ones() {
        let device = |data: Value| Device::from_item(&Item::new("device:d", Some(data)));
        let phone = device(json!({"name": "Phone", "volume_percent": 40})).unwrap();
        assert_eq!(
            (phone.id.as_deref(), phone.name.as_str(), phone.volume),
            (Some("d"), "Phone", Some(40))
        );
        assert_eq!(device(json!({"name": "TV", "is_restricted": true})), None);
    }

    #[test]
    fn messages_do_not_name_terminal_commands() {
        let skipped = format!("Skipped 0 tracks.\n{}", NO_DEVICE);
        assert!(for_window(skipped).starts_with("No active device. Pick one, "));
        assert!(!for_window(REFUSED.to_string()).contains("e.g."));
        assert_eq!(for_window("other".to_string()), "other");
    }
}
