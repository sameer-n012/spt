use crate::client::core::items::Item;
use serde_json::Value;
use std::cmp::Ordering;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyType {
    Text,   // filter: contains, case insensitive
    Number, // filter: range 50.. / ..120 / 90..120 / 120
    Bool,   // filter: true / false
}

#[derive(Debug)]
pub struct Key {
    pub name: &'static str,
    pub kind: KeyType,
    // json pointers to item data
    pub paths: &'static [&'static str],
}

const fn key(name: &'static str, kind: KeyType, paths: &'static [&'static str]) -> Key {
    return Key { name, kind, paths };
}

// sort and filter keys
pub const KEYS: &[Key] = &[
    key("name", KeyType::Text, &["/name"]),
    key(
        "artist",
        KeyType::Text,
        &["/artists/0/name", "/show/publisher"],
    ),
    key("album", KeyType::Text, &["/album/name", "/show/name"]),
    key(
        "release_date",
        KeyType::Text,
        &["/album/release_date", "/release_date"],
    ),
    key("added_at", KeyType::Text, &["/added_at"]),
    key("duration_ms", KeyType::Number, &["/duration_ms"]),
    key("explicit", KeyType::Bool, &["/explicit"]),
    key("tempo", KeyType::Number, &["/audio_features/tempo"]),
    key("energy", KeyType::Number, &["/audio_features/energy"]),
    key(
        "danceability",
        KeyType::Number,
        &["/audio_features/danceability"],
    ),
    key("valence", KeyType::Number, &["/audio_features/valence"]),
    key(
        "acousticness",
        KeyType::Number,
        &["/audio_features/acousticness"],
    ),
    key(
        "instrumentalness",
        KeyType::Number,
        &["/audio_features/instrumentalness"],
    ),
    key("liveness", KeyType::Number, &["/audio_features/liveness"]),
    key("loudness", KeyType::Number, &["/audio_features/loudness"]),
    key(
        "speechiness",
        KeyType::Number,
        &["/audio_features/speechiness"],
    ),
    key("similarity", KeyType::Number, &["/similarity"]),
];

pub fn find(name: &str) -> Result<&'static Key, String> {
    return KEYS.iter().find(|k| k.name == name).ok_or_else(|| {
        let names: Vec<&str> = KEYS.iter().map(|k| k.name).collect();
        format!(
            "Error: unknown key `{}`, keys are: {}",
            name,
            names.join(", ")
        )
    });
}

#[derive(Debug, Clone, PartialEq)]
pub enum Filter {
    Range(Option<f64>, Option<f64>), // inclusive, none is unbounded
    Contains(String),                // case insensitive contains
    Is(bool),
}

impl Key {
    pub fn needs_features(&self) -> bool {
        return self.paths.iter().any(|p| p.starts_with("/audio_features/"));
    }

    fn value<'a>(&self, item: &'a Item) -> Option<&'a Value> {
        let data = item.data.as_ref()?;
        return self
            .paths
            .iter()
            .filter_map(|p| data.pointer(p))
            .find(|v| !v.is_null());
    }

    // items without value always go last
    pub fn compare(&self, a: &Item, b: &Item, desc: bool) -> Ordering {
        let (a, b) = (self.value(a), self.value(b));
        let order = match (a, b) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Greater,
            (Some(_), None) => return Ordering::Less,
            (Some(a), Some(b)) => match self.kind {
                KeyType::Number => a
                    .as_f64()
                    .partial_cmp(&b.as_f64())
                    .unwrap_or(Ordering::Equal),
                KeyType::Bool => a.as_bool().cmp(&b.as_bool()),
                KeyType::Text => text(a).to_lowercase().cmp(&text(b).to_lowercase()),
            },
        };
        return if desc { order.reverse() } else { order };
    }

    pub fn parse_filter(&self, value: &str) -> Result<Filter, String> {
        let bad = || format!("Error: bad value `{}` for --{}", value, self.name);
        match self.kind {
            KeyType::Text => return Ok(Filter::Contains(value.to_lowercase())),
            KeyType::Bool => return value.parse::<bool>().map(Filter::Is).map_err(|_| bad()),
            KeyType::Number => {
                let num = |s: &str| match s {
                    "" => Ok(None),
                    s => s.parse::<f64>().map(Some).map_err(|_| bad()),
                };
                let (min, max) = match value.split_once("..") {
                    Some((min, max)) => (num(min)?, num(max)?),
                    None => {
                        let exact = num(value)?.ok_or_else(bad)?;
                        (Some(exact), Some(exact))
                    }
                };
                if min.is_none() && max.is_none() {
                    return Err(bad());
                }
                return Ok(Filter::Range(min, max));
            }
        }
    }

    // items without a value never match
    pub fn matches(&self, filter: &Filter, item: &Item) -> bool {
        let Some(value) = self.value(item) else {
            return false;
        };
        match filter {
            Filter::Range(min, max) => value
                .as_f64()
                .is_some_and(|v| min.is_none_or(|min| v >= min) && max.is_none_or(|max| v <= max)),
            Filter::Contains(part) => text(value).to_lowercase().contains(part),
            Filter::Is(b) => value.as_bool() == Some(*b),
        }
    }
}

fn text(value: &Value) -> String {
    return value
        .as_str()
        .map(String::from)
        .unwrap_or_else(|| value.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn track(name: &str, tempo: Option<f64>) -> Item {
        let mut data = json!({"name": name, "artists": [{"name": "Muse"}], "explicit": false});
        if let Some(tempo) = tempo {
            data["audio_features"] = json!({ "tempo": tempo });
        }
        return Item::new(&format!("spotify:track:{}", name), Some(data));
    }

    #[test]
    fn find_keys() {
        assert!(find("tempo").unwrap().needs_features());
        assert!(!find("artist").unwrap().needs_features());
        assert!(find("bogus").unwrap_err().contains("tempo"));
    }

    #[test]
    fn compare_puts_missing_last() {
        let tempo = find("tempo").unwrap();
        let mut items = [
            track("a", Some(120.0)),
            track("b", None),
            track("c", Some(90.0)),
        ];
        items.sort_by(|x, y| tempo.compare(x, y, false));
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(
            ids,
            ["spotify:track:c", "spotify:track:a", "spotify:track:b"]
        );
        items.sort_by(|x, y| tempo.compare(x, y, true));
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(
            ids,
            ["spotify:track:a", "spotify:track:c", "spotify:track:b"]
        );

        let name = find("name").unwrap();
        assert_eq!(
            name.compare(&track("B", None), &track("a", None), false),
            Ordering::Greater
        );
    }

    #[test]
    fn filters() {
        let tempo = find("tempo").unwrap();
        let parse = |v: &str| tempo.parse_filter(v);
        assert_eq!(parse("50..").unwrap(), Filter::Range(Some(50.0), None));
        assert_eq!(parse("..120").unwrap(), Filter::Range(None, Some(120.0)));
        assert_eq!(
            parse("-10..-3").unwrap(),
            Filter::Range(Some(-10.0), Some(-3.0))
        );
        assert_eq!(
            parse("120").unwrap(),
            Filter::Range(Some(120.0), Some(120.0))
        );
        assert!(parse("..").is_err());
        assert!(parse("fast").is_err());

        let range = parse("90..120").unwrap();
        assert!(tempo.matches(&range, &track("a", Some(120.0))));
        assert!(!tempo.matches(&range, &track("a", Some(121.0))));
        assert!(!tempo.matches(&range, &track("a", None)));

        let artist = find("artist").unwrap();
        assert!(artist.matches(&artist.parse_filter("MU").unwrap(), &track("a", None)));
        let explicit = find("explicit").unwrap();
        assert!(explicit.matches(&explicit.parse_filter("false").unwrap(), &track("a", None)));
        assert!(explicit.parse_filter("no").is_err());
    }
}
