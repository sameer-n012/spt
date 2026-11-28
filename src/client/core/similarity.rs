use crate::client::core::items::Item;
use serde_json::Value;
use std::collections::HashSet;

// audio features already in [0, 1] with weights
const UNIT_FEATURES: &[(&str, f64)] = &[
    ("acousticness", 0.06),
    ("danceability", 0.06),
    ("energy", 0.06),
    ("instrumentalness", 0.06),
    ("liveness", 0.06),
    ("speechiness", 0.06),
    ("valence", 0.06),
];
const TEMPO_WEIGHT: f64 = 0.08;
const LOUDNESS_WEIGHT: f64 = 0.05;
const KEY_WEIGHT: f64 = 0.05;
const ARTIST_WEIGHT: f64 = 0.20;
const ALBUM_WEIGHT: f64 = 0.08;
const YEAR_WEIGHT: f64 = 0.07;
const DURATION_WEIGHT: f64 = 0.03;
const EXPLICIT_WEIGHT: f64 = 0.02;

// differences at which a feature counts as not similar at all
const TEMPO_RANGE_BPM: f64 = 40.0;
const LOUDNESS_RANGE_DB: f64 = 20.0;
const YEAR_RANGE: f64 = 30.0;

pub fn is_track(item: &Item) -> bool {
    return item.id.starts_with("spotify:track:");
}

pub fn has_features(item: &Item) -> bool {
    return item
        .data
        .as_ref()
        .is_some_and(|d| d["audio_features"].is_object());
}

// weighted mean over features both tracks have
pub fn pair(a: &Value, b: &Value) -> f64 {
    let fa = |d: &Value, k: &str| d["audio_features"][k].as_f64();
    let both = |x: Option<f64>, y: Option<f64>| Some((x?, y?));

    let mut parts: Vec<(f64, Option<f64>)> = UNIT_FEATURES
        .iter()
        .map(|(k, w)| {
            (
                *w,
                both(fa(a, k), fa(b, k)).map(|(x, y)| 1.0 - (x - y).abs()),
            )
        })
        .collect();
    // half or double tempo counts as close (70 vs 140 bpm)
    let tempo = both(fa(a, "tempo"), fa(b, "tempo")).map(|(x, y)| {
        let d = (x - y)
            .abs()
            .min((2.0 * x - y).abs())
            .min((x - 2.0 * y).abs());
        1.0 - d / TEMPO_RANGE_BPM
    });
    parts.push((TEMPO_WEIGHT, tempo));
    let loudness = both(fa(a, "loudness"), fa(b, "loudness"))
        .map(|(x, y)| 1.0 - (x - y).abs() / LOUDNESS_RANGE_DB);
    parts.push((LOUDNESS_WEIGHT, loudness));
    parts.push((
        KEY_WEIGHT,
        both(key(a), key(b)).map(|(x, y)| key_similarity(x, y)),
    ));
    parts.push((ARTIST_WEIGHT, jaccard(&artists(a), &artists(b))));
    let album = |d: &Value| d["album"]["uri"].as_str().map(String::from);
    let same_album = match (album(a), album(b)) {
        (Some(x), Some(y)) => Some(if x == y { 1.0 } else { 0.0 }),
        _ => None,
    };
    parts.push((ALBUM_WEIGHT, same_album));
    let year = both(year(a), year(b)).map(|(x, y)| 1.0 - (x - y).abs() / YEAR_RANGE);
    parts.push((YEAR_WEIGHT, year));
    let duration = both(a["duration_ms"].as_f64(), b["duration_ms"].as_f64())
        .filter(|(x, y)| x.max(*y) > 0.0)
        .map(|(x, y)| 1.0 - (x - y).abs() / x.max(y));
    parts.push((DURATION_WEIGHT, duration));
    let explicit = match (a["explicit"].as_bool(), b["explicit"].as_bool()) {
        (Some(x), Some(y)) => Some(if x == y { 1.0 } else { 0.0 }),
        _ => None,
    };
    parts.push((EXPLICIT_WEIGHT, explicit));

    let (total, weight) = parts
        .iter()
        .filter_map(|(w, s)| s.map(|s| (w * s.clamp(0.0, 1.0), *w)))
        .fold((0.0, 0.0), |(t, ws), (x, w)| (t + x, ws + w));
    if weight == 0.0 {
        return 0.0;
    }
    return total / weight;
}

// pitch class 0..11, -1 or null = no key
fn key(d: &Value) -> Option<f64> {
    return d["audio_features"]["key"]
        .as_i64()
        .filter(|k| (0..12).contains(k))
        .map(|k| k as f64);
}

// steps apart on the circle of fifths (0..6), 0 steps = 1, opposite = 0
fn key_similarity(a: f64, b: f64) -> f64 {
    let fifths = |k: f64| (k as i64 * 7) % 12;
    let d = (fifths(a) - fifths(b)).abs();
    return 1.0 - d.min(12 - d) as f64 / 6.0;
}

fn artists(d: &Value) -> HashSet<String> {
    return d["artists"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a["id"].as_str().or(a["name"].as_str()).map(String::from))
        .collect();
}

fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> Option<f64> {
    if a.is_empty() || b.is_empty() {
        return None;
    }
    return Some(a.intersection(b).count() as f64 / a.union(b).count() as f64);
}

fn year(d: &Value) -> Option<f64> {
    return d["album"]["release_date"].as_str()?.get(..4)?.parse().ok();
}

// (mean of s^p)^(1/p): p = 1 is the mean, a larger p moves it toward the best match
fn power_mean(scores: impl Iterator<Item = f64>, focus: f64) -> Option<f64> {
    let (sum, n) = scores.fold((0.0, 0usize), |(s, n), x| (s + x.powf(focus), n + 1));
    if n == 0 {
        return None;
    }
    return Some((sum / n as f64).powf(1.0 / focus));
}

// how close one track is to a list of tracks
pub fn closeness(item: &Value, reference: &[&Value], focus: f64) -> Option<f64> {
    return power_mean(reference.iter().map(|r| pair(item, r)), focus);
}

// mean over the `from` tracks of their closeness to the `to` tracks (single direction)
fn coverage(from: &[&Value], to: &[&Value], focus: f64) -> Option<f64> {
    let per_item: Vec<f64> = from
        .iter()
        .filter_map(|a| closeness(a, to, focus))
        .collect();
    return power_mean(per_item.into_iter(), 1.0);
}

// symmetric, mean of both directions so commutative
// with focus 1 both directions are the mean of all n * m pair scores
pub fn similarity(left: &[&Value], right: &[&Value], focus: f64) -> Option<f64> {
    let there = coverage(left, right, focus)?;
    let back = coverage(right, left, focus)?;
    return Some((there + back) / 2.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn track(artist: &str, album: &str, energy: f64, tempo: f64) -> Value {
        return json!({
            "artists": [{"id": artist}], "album": {"uri": album, "release_date": "2000-01-01"},
            "duration_ms": 200000, "explicit": false,
            "audio_features": {"energy": energy, "tempo": tempo, "key": 0, "loudness": -6.0}
        });
    }

    #[test]
    fn pair_scores() {
        let a = track("x", "al", 0.5, 120.0);
        assert!((pair(&a, &a) - 1.0).abs() < 1e-9);
        let b = track("y", "bl", 0.5, 120.0);
        let ab = pair(&a, &b);
        assert!(ab < 1.0 && ab > 0.5, "{}", ab);
        assert!((pair(&a, &track("x", "al", 0.5, 60.0)) - 1.0).abs() < 1e-9);
        assert_eq!(pair(&json!({}), &json!({})), 0.0);
        let plain = json!({"artists": [{"id": "x"}], "album": {"uri": "al"}});
        assert!((pair(&plain, &plain) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn keys_on_circle_of_fifths() {
        assert_eq!(key_similarity(0.0, 0.0), 1.0); // C, C
        assert!((key_similarity(0.0, 7.0) - 5.0 / 6.0).abs() < 1e-9); // C, G: 1 step
        assert_eq!(key_similarity(0.0, 6.0), 0.0); // C, F#: opposite
    }

    #[test]
    fn averages_and_focus() {
        let a = track("x", "al", 0.5, 120.0);
        let far = json!({"artists": [{"id": "z"}], "album": {"uri": "zl"}});
        let (sa, sf) = (pair(&a, &a), pair(&a, &far));
        assert_eq!(sf, 0.0);
        assert!((closeness(&a, &[&a, &far], 1.0).unwrap() - (sa + sf) / 2.0).abs() < 1e-9);
        assert!(closeness(&a, &[&a, &far], 20.0).unwrap() > 0.95);
        let s = similarity(&[&a, &far], &[&a, &far], 1.0).unwrap();
        assert!((s - (sa + sf + sf + pair(&far, &far)) / 4.0).abs() < 1e-9);

        // A = {a} is covered by B = {a, far} (~1), B is half covered by A (~0.5)
        let ab = similarity(&[&a], &[&a, &far], 50.0).unwrap();
        let ba = similarity(&[&a, &far], &[&a], 50.0).unwrap();
        assert!((ab - ba).abs() < 1e-12);
        assert!((ab - 0.75).abs() < 0.02, "{}", ab);
        assert_eq!(closeness(&a, &[], 1.0), None);
        assert_eq!(similarity(&[], &[&a], 1.0), None);
    }
}
