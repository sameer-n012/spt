use crate::client::core::items::Item;
use rand::seq::SliceRandom;
use rand::Rng;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

// an artist is kept out of this many previous positions when possible
const SPREAD_WINDOW: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Uniform,  // every order equally likely
    Balanced, // fresh weight * play score weight, then artist spread
    Familiar, // recent listens first
    Fresh,    // recent listens last
}

pub const METHODS: &[(&str, Method)] = &[
    ("uniform", Method::Uniform),
    ("balanced", Method::Balanced),
    ("familiar", Method::Familiar),
    ("fresh", Method::Fresh),
];

impl Method {
    pub fn find(name: &str) -> Result<Method, String> {
        return METHODS
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, m)| *m)
            .ok_or(format!(
                "Error: unknown shuffle method `{}`, use {}",
                name,
                METHODS
                    .iter()
                    .map(|(n, _)| *n)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
    }

    pub fn needs_stats(&self) -> bool {
        return *self != Method::Uniform;
    }
}

// stats: uri -> {play_count, skip_count, replay_count, recency}
pub fn shuffle<R: Rng>(
    items: Vec<Item>,
    method: Method,
    stats: &HashMap<String, Value>,
    rng: &mut R,
) -> Vec<Item> {
    if method == Method::Uniform {
        let mut items = items;
        items.shuffle(rng);
        return items;
    }
    let weighted = weighted_order(items, rng, |item| {
        let s = stats.get(&item.id);
        let num = |key: &str| s.and_then(|s| s[key].as_f64()).unwrap_or(0.0);
        let recency = num("recency");
        match method {
            Method::Familiar => 1.0 + recency,
            Method::Fresh => 1.0 / (1.0 + recency),
            _ => {
                let score = (1.0 + num("play_count") + 2.0 * num("replay_count"))
                    / (1.0 + 2.0 * num("skip_count"));
                score.sqrt() / (1.0 + recency)
            }
        }
    });
    if method == Method::Balanced {
        return spread(weighted);
    }
    return weighted;
}

// weighted random order (Efraimidis-Spirakis): key u^(1/w), highest first
fn weighted_order<R: Rng, F: Fn(&Item) -> f64>(
    items: Vec<Item>,
    rng: &mut R,
    weight: F,
) -> Vec<Item> {
    let mut keyed: Vec<(f64, Item)> = items
        .into_iter()
        .map(|item| {
            let u: f64 = 1.0 - rng.gen_range(0.0..1.0); // (0, 1], ln(0) would be -inf
            (u.ln() / weight(&item).max(1e-9), item)
        })
        .collect();
    keyed.sort_by(|a, b| b.0.total_cmp(&a.0));
    return keyed.into_iter().map(|(_, item)| item).collect();
}

// track: first artist, episode: show, else none
fn artist(item: &Item) -> Option<String> {
    let data = item.data.as_ref()?;
    let owner = if data["type"] == "episode" {
        &data["show"]
    } else {
        &data["artists"][0]
    };
    return owner["id"]
        .as_str()
        .or(owner["name"].as_str())
        .map(String::from);
}

// keeps  order, but takes the first item whose artist is not in the last few items
fn spread(items: Vec<Item>) -> Vec<Item> {
    let artists: HashSet<Option<String>> = items.iter().map(artist).collect();
    let window = SPREAD_WINDOW.min(artists.len().saturating_sub(1));
    let mut rest = items;
    let mut result: Vec<Item> = Vec::with_capacity(rest.len());
    while !rest.is_empty() {
        let recent: Vec<Option<String>> = result.iter().rev().take(window).map(artist).collect();
        let next = rest
            .iter()
            .position(|item| {
                let a = artist(item);
                a.is_none() || !recent.contains(&a)
            })
            .unwrap_or(0);
        result.push(rest.remove(next));
    }
    return result;
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::SeedableRng;
    use serde_json::json;

    fn track(id: &str, artist: &str) -> Item {
        let data = json!({"type": "track", "artists": [{"id": artist}]});
        return Item::new(&format!("spotify:track:{}", id), Some(data));
    }

    fn ids(items: &[Item]) -> Vec<String> {
        return items.iter().map(|i| i.id[14..].to_string()).collect();
    }

    #[test]
    fn methods_by_name() {
        assert_eq!(Method::find("fresh"), Ok(Method::Fresh));
        assert!(Method::find("random").unwrap_err().contains("balanced"));
        assert!(!Method::Uniform.needs_stats());
    }

    #[test]
    fn every_method_keeps_all_items() {
        let items: Vec<Item> = (0..20).map(|i| track(&i.to_string(), "a")).collect();
        let mut rng = StdRng::seed_from_u64(1);
        for (_, method) in METHODS {
            let mut out = ids(&shuffle(items.clone(), *method, &HashMap::new(), &mut rng));
            out.sort();
            let mut all = ids(&items);
            all.sort();
            assert_eq!(out, all, "{:?}", method);
        }
    }

    #[test]
    fn familiar_first_fresh_last() {
        let items = vec![track("hot", "a"), track("cold", "b")];
        let stats = HashMap::from([("spotify:track:hot".to_string(), json!({"recency": 9.0}))]);
        let mut rng = StdRng::seed_from_u64(7);
        let hot_first = |method, rng: &mut StdRng| {
            (0..1000)
                .filter(|_| {
                    shuffle(items.clone(), method, &stats, rng)[0]
                        .id
                        .ends_with("hot")
                })
                .count()
        };
        assert!(hot_first(Method::Familiar, &mut rng) > 850);
        assert!(hot_first(Method::Fresh, &mut rng) < 150);
        let uniform = hot_first(Method::Uniform, &mut rng);
        assert!((400..600).contains(&uniform), "{}", uniform);
    }

    #[test]
    fn balanced_prefers_unskipped() {
        let items = vec![track("liked", "a"), track("skipped", "b")];
        let stats = HashMap::from([(
            "spotify:track:skipped".to_string(),
            json!({"skip_count": 5, "play_count": 0, "replay_count": 0, "recency": 0.0}),
        )]);
        let mut rng = StdRng::seed_from_u64(3);
        let liked_first = (0..1000)
            .filter(|_| {
                shuffle(items.clone(), Method::Balanced, &stats, &mut rng)[0]
                    .id
                    .ends_with("liked")
            })
            .count();
        assert!(liked_first > 700, "{}", liked_first);
    }

    #[test]
    fn spread_keeps_artists_apart() {
        let items: Vec<Item> = ["a1", "a2", "a3", "b1", "b2", "b3", "c1", "c2", "c3"]
            .iter()
            .map(|id| track(id, &id[..1]))
            .collect();
        assert_eq!(
            ids(&spread(items)),
            ["a1", "b1", "c1", "a2", "b2", "c2", "a3", "b3", "c3"]
        );
        // two artists: alternate
        let items: Vec<Item> = ["a1", "a2", "b1", "b2"]
            .iter()
            .map(|id| track(id, &id[..1]))
            .collect();
        assert_eq!(ids(&spread(items)), ["a1", "b1", "a2", "b2"]);
        // one artist: unchanged
        let items: Vec<Item> = ["a1", "a2"].iter().map(|id| track(id, "a")).collect();
        assert_eq!(ids(&spread(items)), ["a1", "a2"]);
    }
}
