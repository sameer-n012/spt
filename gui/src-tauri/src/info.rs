// the info panel: everything that is known about one item
use serde::Serialize;
use serde_json::Value;
use spt::client::cli::eval::PlayerApi;
use spt::client::cli::formatter;
use spt::client::core::playback_manager::PlaybackManager;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Info {
    pub kind: String, // "track", "playlist", ...
    pub fields: Vec<Field>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Field {
    pub label: String,
    pub parts: Vec<Part>,
}

// with a uri, the text is the name of another item
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Part {
    pub text: String,
    pub uri: Option<String>,
}

impl Field {
    fn text(label: &str, text: String) -> Field {
        return Field {
            label: label.to_string(),
            parts: vec![Part { text, uri: None }],
        };
    }
}

pub async fn item(api: &PlaybackManager<'_>, uri: &str) -> Result<Info, String> {
    let item = api.lookup(uri).await?;
    let data = item.data.unwrap_or_default();
    let mut info = Info {
        kind: data["type"].as_str().unwrap_or("item").to_string(),
        fields: fields(&data),
    };
    if info.kind == "track" {
        // the rest is still good to show if these fail
        match api.audio_features(&[uri.to_string()]).await {
            Ok(found) => info.fields.extend(features(found.get(uri))),
            Err(e) => info.fields.push(Field::text("audio features", e)),
        }
    }
    return Ok(info);
}

fn fields(data: &Value) -> Vec<Field> {
    return formatter::item_fields(data)
        .into_iter()
        .flat_map(|(label, text)| match label {
            "artists" => {
                let artists = data["artists"].as_array().into_iter().flatten();
                return vec![Field {
                    label: label.to_string(),
                    parts: artists.filter_map(link).collect(),
                }];
            }
            // the text of an album has its date too, but a link is only the name
            "album" | "show" => {
                let mut fields = vec![Field {
                    label: label.to_string(),
                    parts: link(&data[label]).into_iter().collect(),
                }];
                if let Some(date) = data[label]["release_date"].as_str() {
                    fields.push(Field::text("release date", date.to_string()));
                }
                return fields;
            }
            _ => vec![Field::text(label, text)],
        })
        .collect();
}

fn link(item: &Value) -> Option<Part> {
    return Some(Part {
        text: item["name"].as_str()?.to_string(),
        uri: item["uri"].as_str().map(str::to_string),
    });
}

fn features(found: Option<&Value>) -> Vec<Field> {
    return match found.and_then(formatter::audio_features) {
        Some(parts) => parts
            .into_iter()
            .map(|(label, value)| Field::text(label, value))
            .collect(),
        None => vec![Field::text("audio features", "not known".to_string())],
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_of_other_items_have_their_uri() {
        let track = json!({"type": "track", "uri": "spotify:track:t", "name": "Song",
            "album": {"name": "LP", "uri": "spotify:album:l", "release_date": "1993"},
            "artists": [{"name": "A", "uri": "spotify:artist:a"}, {"name": "B"}]});
        let fields = fields(&track);
        let parts = |label: &str| -> Vec<(&str, Option<&str>)> {
            let field = fields.iter().find(|f| f.label == label).unwrap();
            return field
                .parts
                .iter()
                .map(|p| (p.text.as_str(), p.uri.as_deref()))
                .collect();
        };
        assert_eq!(
            parts("artists"),
            [("A", Some("spotify:artist:a")), ("B", None)]
        );
        assert_eq!(parts("album"), [("LP", Some("spotify:album:l"))]);
        assert_eq!(parts("release date"), [("1993", None)]);
        assert_eq!(parts("uri"), [("spotify:track:t", None)]);
    }

    #[test]
    fn audio_features_are_fields() {
        let found = json!({"tempo": 120.0, "energy": 0.5});
        let labels: Vec<String> = features(Some(&found))
            .into_iter()
            .map(|f| format!("{} {}", f.label, f.parts[0].text))
            .collect();
        assert_eq!(labels, ["tempo 120.0 bpm", "energy 0.50"]);
        assert_eq!(features(None)[0].parts[0].text, "not known");
    }
}
