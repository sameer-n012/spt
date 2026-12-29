use serde_json::Value;

pub fn print_track_pretty(json: &Value, indent_level: usize) -> String {
    return format!(
        "{}\"{}\" - {} by {}",
        "\t".repeat(indent_level),
        json["name"].as_str().unwrap_or("null"),
        json["album"]["name"].as_str().unwrap_or("null"),
        json["artists"][0]["name"].as_str().unwrap_or("null"),
    );
}

pub fn print_episode_pretty(json: &Value, indent_level: usize) -> String {
    return format!(
        "{}\"{}\" - {} by {}",
        "\t".repeat(indent_level),
        json["name"].as_str().unwrap_or("null"),
        json["show"]["name"].as_str().unwrap_or("null"),
        json["show"]["publisher"].as_str().unwrap_or("null"),
    );
}

pub fn print_track_episode_pretty(json: &Value, indent_level: usize) -> String {
    if json["type"] == "track" {
        return print_track_pretty(json, indent_level);
    } else if json["type"] == "episode" {
        return print_episode_pretty(json, indent_level);
    }

    return format!("{}Unknown Item", "\t".repeat(indent_level),);
}

pub fn print_item_pretty(json: &Value, indent_level: usize) -> String {
    let by = match json["type"].as_str() {
        Some("album") => &json["artists"][0]["name"],
        Some("playlist") => &json["owner"]["display_name"],
        Some("show") => &json["publisher"],
        Some("episode") if json["show"].is_null() => {
            return format!(
                "{}\"{}\"",
                "\t".repeat(indent_level),
                json["name"].as_str().unwrap_or("null")
            )
        }
        Some("artist") => {
            return format!(
                "{}{}",
                "\t".repeat(indent_level),
                json["name"].as_str().unwrap_or("null")
            )
        }
        _ => return print_track_episode_pretty(json, indent_level),
    };
    if by.is_null() {
        return format!(
            "{}\"{}\"",
            "\t".repeat(indent_level),
            json["name"].as_str().unwrap_or("null")
        );
    }
    return format!(
        "{}\"{}\" by {}",
        "\t".repeat(indent_level),
        json["name"].as_str().unwrap_or("null"),
        by.as_str().unwrap_or("null")
    );
}

const PITCH_CLASSES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
const UNIT_FEATURES: [&str; 7] = [
    "energy",
    "danceability",
    "valence",
    "acousticness",
    "instrumentalness",
    "liveness",
    "speechiness",
];

// m:ss, or h:mm:ss from one hour
fn duration(ms: i64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        return format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
    }
    return format!("{}:{:02}", s / 60, s % 60);
}

fn yes_no(b: bool) -> String {
    return if b { "yes" } else { "no" }.to_string();
}

// (label, value) per audio feature. None if the features are not known
pub fn audio_features(f: &Value) -> Option<Vec<(&'static str, String)>> {
    if !f.is_object() {
        return None;
    }
    let mut parts = Vec::new();
    if let Some(t) = f["tempo"].as_f64() {
        parts.push(("tempo", format!("{:.1} bpm", t)));
    }
    if let Some(k) = f["key"]
        .as_u64()
        .and_then(|k| PITCH_CLASSES.get(k as usize))
    {
        parts.push(("key", k.to_string()));
    }
    if let Some(l) = f["loudness"].as_f64() {
        parts.push(("loudness", format!("{:.1} dB", l)));
    }
    for name in UNIT_FEATURES {
        if let Some(v) = f[name].as_f64() {
            parts.push((name, format!("{:.2}", v)));
        }
    }
    return Some(parts);
}

// (label, value) per field that the item has
pub fn item_fields(json: &Value) -> Vec<(&'static str, String)> {
    let text = |p: &str| json.pointer(p).and_then(Value::as_str).map(String::from);
    let num = |p: &str| json.pointer(p).and_then(Value::as_i64);
    let flag = |p: &str| json.pointer(p).and_then(Value::as_bool).map(yes_no);
    let names = |p: &str| {
        let list: Vec<&str> = json
            .pointer(p)
            .and_then(Value::as_array)?
            .iter()
            .filter_map(|v| v["name"].as_str().or(v.as_str()))
            .collect();
        Some(list.join(", ")).filter(|s| !s.is_empty())
    };
    let dated = |name: Option<String>, date: Option<String>| match (name, date) {
        (Some(n), Some(d)) => Some(format!("{} ({})", n, d)),
        (n, _) => n,
    };

    let mut fields: Vec<(&str, Option<String>)> = vec![("uri", text("/uri"))];
    match json["type"].as_str() {
        Some("track") => fields.extend([
            ("artists", names("/artists")),
            (
                "album",
                dated(text("/album/name"), text("/album/release_date")),
            ),
            ("duration", num("/duration_ms").map(duration)),
            ("explicit", flag("/explicit")),
        ]),
        Some("episode") => fields.extend([
            ("show", text("/show/name")),
            ("publisher", text("/show/publisher")),
            ("release date", text("/release_date")),
            ("duration", num("/duration_ms").map(duration)),
            ("explicit", flag("/explicit")),
        ]),
        Some("album") => fields.extend([
            ("artists", names("/artists")),
            ("release date", text("/release_date")),
            ("type", text("/album_type")),
            ("tracks", num("/total_tracks").map(|n| n.to_string())),
        ]),
        Some("artist") => fields.push(("genres", names("/genres"))),
        Some("playlist") => fields.extend([
            ("owner", text("/owner/display_name")),
            ("public", flag("/public")),
            (
                "items",
                num("/items/total")
                    .or(num("/tracks/total"))
                    .map(|n| n.to_string()),
            ),
            (
                "description",
                text("/description").filter(|d| !d.is_empty()),
            ),
        ]),
        Some("show") => fields.extend([
            ("publisher", text("/publisher")),
            ("episodes", num("/total_episodes").map(|n| n.to_string())),
            ("explicit", flag("/explicit")),
        ]),
        _ => {}
    }
    fields.push(("added", text("/added_at")));
    return fields
        .into_iter()
        .filter_map(|(label, value)| Some((label, value?)))
        .collect();
}

pub fn print_item_info(json: &Value, features: bool) -> String {
    let mut fields = item_fields(json);
    if features && json["type"] == "track" {
        let line = match audio_features(&json["audio_features"]) {
            Some(parts) => parts
                .iter()
                .map(|(name, value)| format!("{} {}", name, value))
                .collect::<Vec<String>>()
                .join(", "),
            None => "none".to_string(),
        };
        fields.push(("audio features", line));
    }

    let mut lines = vec![print_item_pretty(json, 0)];
    lines.extend(
        fields
            .iter()
            .map(|(label, value)| format!("  {}: {}", label, value)),
    );
    return lines.join("\n");
}

pub fn print_track(json: &Value, indent_level: usize) -> String {
    print_track_episode(json, indent_level)
}

pub fn print_episode(json: &Value, indent_level: usize) -> String {
    print_track_episode(json, indent_level)
}

pub fn print_track_episode(json: &Value, indent_level: usize) -> String {
    return format!(
        "{}{}",
        "\t".repeat(indent_level),
        json["uri"].as_str().unwrap_or("null")
    );
}

pub fn print_item_list(json: &Value, indent_level: usize) -> String {
    json.as_array()
        .unwrap_or(&vec![])
        .iter()
        .map(|item| print_track_episode(item, indent_level))
        .collect::<Vec<String>>()
        .join("\n")
}

pub fn print_item_list_pretty(json: &Value, indent_level: usize) -> String {
    json.as_array()
        .map(|arr| {
            arr.iter()
                .map(|item| print_track_episode_pretty(item, indent_level))
                .collect::<Vec<String>>()
                .join("\n")
        })
        .unwrap_or(format!("{}{}", "\t".repeat(indent_level), "None"))
}

pub fn print_device_pretty(json: &Value, indent_level: usize) -> String {
    return format!(
        "{}{} ({})",
        "\t".repeat(indent_level),
        json["name"].as_str().unwrap_or("null"),
        json["id"].as_str().unwrap_or("null")
    );
}

pub fn print_device(json: &Value, indent_level: usize) -> String {
    return format!(
        "{}{}",
        "\t".repeat(indent_level),
        json["id"].as_str().unwrap_or("null")
    );
}

pub fn print_device_list(json: &Value, indent_level: usize) -> String {
    json.as_array()
        .unwrap_or(&vec![])
        .iter()
        .map(|item| print_device(item, indent_level))
        .collect::<Vec<String>>()
        .join("\n")
}

pub fn print_device_list_pretty(json: &Value, indent_level: usize) -> String {
    json.as_array()
        .map(|arr| {
            arr.iter()
                .map(|item| print_device_pretty(item, indent_level))
                .collect::<Vec<String>>()
                .join("\n")
        })
        .unwrap_or(format!("{}{}", "\t".repeat(indent_level), "None"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn track() -> Value {
        return json!({
            "type": "track", "uri": "spotify:track:t", "name": "Song",
            "album": {"name": "Album"}, "artists": [{"name": "Artist"}]
        });
    }

    fn episode() -> Value {
        return json!({
            "type": "episode", "uri": "spotify:episode:e", "name": "Ep",
            "show": {"name": "Show", "publisher": "Pub"}
        });
    }

    #[test]
    fn items() {
        assert_eq!(
            print_track_episode_pretty(&track(), 1),
            "\t\"Song\" - Album by Artist"
        );
        assert_eq!(
            print_track_episode_pretty(&episode(), 0),
            "\"Ep\" - Show by Pub"
        );
        assert_eq!(print_track_episode_pretty(&json!({}), 0), "Unknown Item");
        assert_eq!(print_item_pretty(&track(), 0), "\"Song\" - Album by Artist");
        let album = json!({"type": "album", "name": "LP", "artists": [{"name": "Band"}]});
        assert_eq!(print_item_pretty(&album, 1), "\t\"LP\" by Band");
        let playlist = json!({"type": "playlist", "name": "Mix", "owner": {"display_name": "me"}});
        assert_eq!(print_item_pretty(&playlist, 0), "\"Mix\" by me");
        let show = json!({"type": "show", "name": "Pod", "publisher": "Pub"});
        assert_eq!(print_item_pretty(&show, 0), "\"Pod\" by Pub");
        let artist = json!({"type": "artist", "name": "Band"});
        assert_eq!(print_item_pretty(&artist, 0), "Band");
        assert_eq!(print_item_pretty(&episode(), 0), "\"Ep\" - Show by Pub");
        let cached_album = json!({"type": "album", "name": "LP"});
        assert_eq!(print_item_pretty(&cached_album, 0), "\"LP\"");
        let bare_episode = json!({"type": "episode", "name": "Ep"});
        assert_eq!(print_item_pretty(&bare_episode, 0), "\"Ep\"");
        assert_eq!(print_track_episode(&track(), 1), "\tspotify:track:t");
        assert_eq!(print_track_episode(&json!({}), 0), "null");
    }

    #[test]
    fn item_info() {
        let mut t = track();
        t["album"]["release_date"] = json!("1993-03-01");
        t["duration_ms"] = json!(274000);
        t["explicit"] = json!(false);
        t["audio_features"] = json!({"tempo": 120.0, "key": 1, "loudness": -6.25, "energy": 0.5});
        assert_eq!(
            print_item_info(&t, false),
            "\"Song\" - Album by Artist\n  uri: spotify:track:t\n  artists: Artist\n  \
                album: Album (1993-03-01)\n  duration: 4:34\n  explicit: no"
        );
        assert!(print_item_info(&t, true)
            .ends_with("  audio features: tempo 120.0 bpm, key C#, loudness -6.2 dB, energy 0.50"));
        assert!(print_item_info(&track(), true).ends_with("  audio features: none"));
        let playlist = json!({"type": "playlist", "name": "Mix", "uri": "spotify:playlist:p",
            "owner": {"display_name": "me"}, "public": true, "items": {"total": 12},
            "description": ""});
        assert_eq!(
            print_item_info(&playlist, true),
            "\"Mix\" by me\n  uri: spotify:playlist:p\n  owner: me\n  public: yes\n  items: 12"
        );
        let mut ep = episode();
        ep["duration_ms"] = json!(3_725_000);
        assert!(print_item_info(&ep, false).contains("  duration: 1:02:05"));
    }

    #[test]
    fn item_lists() {
        let list = json!([track(), episode()]);
        assert_eq!(
            print_item_list(&list, 0),
            "spotify:track:t\nspotify:episode:e"
        );
        assert_eq!(
            print_item_list_pretty(&list, 0),
            "\"Song\" - Album by Artist\n\"Ep\" - Show by Pub"
        );
        assert_eq!(print_item_list(&json!({}), 0), "");
        assert_eq!(print_item_list_pretty(&json!({}), 1), "\tNone");
    }

    #[test]
    fn device_lists() {
        let list = json!([{"name": "Phone", "id": "p1"}, {"name": "Laptop", "id": "l1"}]);
        assert_eq!(print_device_list(&list, 0), "p1\nl1");
        assert_eq!(
            print_device_list_pretty(&list, 1),
            "\tPhone (p1)\n\tLaptop (l1)"
        );
        assert_eq!(print_device_list_pretty(&json!({}), 0), "None");
    }
}
