use serde_json::Value;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct Item {
    pub id: String,
    pub data: Option<Value>,
}

impl Item {
    pub fn new(id: &str, data: Option<Value>) -> Self {
        return Item {
            id: id.to_string(),
            data,
        };
    }

    // a spotify object as json, null gives none
    pub fn from_json(json: &Value) -> Option<Item> {
        return json["uri"]
            .as_str()
            .map(|uri| Item::new(uri, Some(json.clone())));
    }

    // json array to vec, nulls filtered out
    pub fn from_array(json: &Value) -> Vec<Item> {
        return json
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Item::from_json)
            .collect();
    }

    pub fn is_device(&self) -> bool {
        return self.id.starts_with("device:");
    }

    pub fn is_playable(&self) -> bool {
        return self.id.starts_with("spotify:track:") || self.id.starts_with("spotify:episode:");
    }
}

// left items, then right items
pub fn cat(mut left: Vec<Item>, right: Vec<Item>) -> Vec<Item> {
    left.extend(right);
    return left;
}

// max(count left, count right)
pub fn union(left: Vec<Item>, right: Vec<Item>) -> Vec<Item> {
    let mut left_counts = counts(&left);
    let mut result = left;
    for item in right {
        match left_counts.get_mut(&item.id) {
            Some(n) if *n > 0 => *n -= 1,
            _ => result.push(item),
        }
    }
    return result;
}

// min(count left, count right)
pub fn intersect(left: Vec<Item>, right: Vec<Item>) -> Vec<Item> {
    let mut right_counts = counts(&right);
    return left
        .into_iter()
        .filter(|item| match right_counts.get_mut(&item.id) {
            Some(n) if *n > 0 => {
                *n -= 1;
                true
            }
            _ => false,
        })
        .collect();
}

// max(0, count left - count right)
pub fn diff(left: Vec<Item>, right: Vec<Item>) -> Vec<Item> {
    let mut right_counts = counts(&right);
    return left
        .into_iter()
        .filter(|item| match right_counts.get_mut(&item.id) {
            Some(n) if *n > 0 => {
                *n -= 1;
                false
            }
            _ => true,
        })
        .collect();
}

fn counts(items: &[Item]) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for item in items {
        *counts.entry(item.id.clone()).or_insert(0) += 1;
    }
    return counts;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(ids: &str) -> Vec<Item> {
        return ids
            .split_whitespace()
            .map(|id| Item::new(id, None))
            .collect();
    }

    fn ids(items: Vec<Item>) -> String {
        return items
            .into_iter()
            .map(|i| i.id)
            .collect::<Vec<_>>()
            .join(" ");
    }

    #[test]
    fn multiset_operators() {
        let l = || items("a b a");
        let r = || items("c a b c");
        assert_eq!(ids(cat(l(), r())), "a b a c a b c");
        assert_eq!(ids(union(l(), r())), "a b a c c");
        assert_eq!(ids(intersect(l(), r())), "a b");
        assert_eq!(ids(diff(l(), r())), "a");
        assert_eq!(ids(diff(r(), l())), "c c");
        assert_eq!(ids(union(items(""), r())), "c a b c");
        assert_eq!(ids(intersect(l(), items(""))), "");
    }

    #[test]
    fn item_kinds() {
        assert!(Item::new("device:abc", None).is_device());
        assert!(Item::new("spotify:episode:e", None).is_playable());
        assert!(!Item::new("spotify:album:a", None).is_playable());
    }

    #[test]
    fn items_from_json() {
        let track = serde_json::json!({"uri": "spotify:track:t", "name": "T"});
        assert_eq!(Item::from_json(&track).unwrap().id, "spotify:track:t");
        assert!(Item::from_json(&Value::Null).is_none());
        let list = serde_json::json!([track, null]);
        assert_eq!(ids(Item::from_array(&list)), "spotify:track:t");
    }
}
