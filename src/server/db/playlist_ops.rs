// Operations on a playlist's item list
// Requires no network or DB access
// Remote changes apply them to the DB copy after spotify accepts the change
// Local changes and push replay should use the same functions

// spotify takes at most this many items per add/remove request
pub const MAX_ITEMS_PER_REQUEST: usize = 100;

// one item of a playlist copy
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub uri: String,
    pub added_at: Option<String>,
}

pub fn append(items: &mut Vec<Entry>, uris: &[String], added_at: &str) {
    items.extend(uris.iter().map(|uri| Entry {
        uri: uri.clone(),
        added_at: Some(added_at.to_string()),
    }));
}

// removes every copy of each uri (same as spotify),
// returns how many entries went
pub fn remove(items: &mut Vec<Entry>, uris: &[String]) -> usize {
    let before = items.len();
    items.retain(|e| !uris.contains(&e.uri));
    return before - items.len();
}

// keeps the first copy of each uri,
// returns how many entries went
pub fn dedupe(items: &mut Vec<Entry>) -> usize {
    let before = items.len();
    let mut seen = std::collections::HashSet::new();
    items.retain(|e| seen.insert(e.uri.clone()));
    return before - items.len();
}

// the spotify list after the dedupe_plan ran
pub fn dedupe_list(uris: &mut Vec<Option<String>>) {
    let mut seen = std::collections::HashSet::new();
    uris.retain(|u| match u {
        Some(u) if !u.starts_with("spotify:local:") => seen.insert(u.clone()),
        _ => true,
    });
}

// how to dedupe on spotify, which can only remove every copy of a uri
// remove each repeated uri, then insert one copy back at the position of its first copy
#[derive(Debug, Default, PartialEq, Eq)]
pub struct DedupePlan {
    pub remove: Vec<String>,
    // (position, uris): runs of neighbouring positions are one request
    pub insert: Vec<(usize, Vec<String>)>,
}

// `uris` is the full spotify list in order, None for an item without a uri (removed item)
// local files are never treated as repeated, spotify can't remove them by uri.
pub fn dedupe_plan(uris: &[Option<String>]) -> DedupePlan {
    let mut counts = std::collections::HashMap::new();
    for uri in uris.iter().flatten() {
        *counts.entry(uri.as_str()).or_insert(0) += 1;
    }
    let mut plan = DedupePlan::default();
    let mut seen = std::collections::HashSet::new();
    let mut position = 0; // position in the deduped list
    for uri in uris {
        let Some(uri) = uri.as_ref().filter(|u| !u.starts_with("spotify:local:")) else {
            position += 1;
            continue;
        };
        if !seen.insert(uri.as_str()) {
            continue;
        }
        if counts[uri.as_str()] > 1 {
            plan.remove.push(uri.clone());
            match plan.insert.last_mut() {
                Some((start, run))
                    if *start + run.len() == position && run.len() < MAX_ITEMS_PER_REQUEST =>
                {
                    run.push(uri.clone())
                }
                _ => plan.insert.push((position, vec![uri.clone()])),
            }
        }
        position += 1;
    }
    return plan;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(uris: &[&str]) -> Vec<Entry> {
        return uris
            .iter()
            .map(|u| Entry {
                uri: u.to_string(),
                added_at: None,
            })
            .collect();
    }

    fn uris(items: &[Entry]) -> Vec<&str> {
        return items.iter().map(|e| e.uri.as_str()).collect();
    }

    fn apply(list: &[Option<String>], plan: &DedupePlan) -> Vec<Option<String>> {
        let mut out: Vec<Option<String>> = list
            .iter()
            .filter(|u| u.as_ref().is_none_or(|u| !plan.remove.contains(u)))
            .cloned()
            .collect();
        for (position, run) in &plan.insert {
            for (i, uri) in run.iter().enumerate() {
                out.insert(position + i, Some(uri.clone()));
            }
        }
        return out;
    }

    #[test]
    fn append_remove_dedupe() {
        let mut items = entries(&["a", "b", "a", "c"]);
        append(&mut items, &["d".to_string(), "a".to_string()], "now");
        assert_eq!(uris(&items), ["a", "b", "a", "c", "d", "a"]);
        assert_eq!(items[4].added_at.as_deref(), Some("now"));

        assert_eq!(dedupe(&mut items), 2);
        assert_eq!(uris(&items), ["a", "b", "c", "d"]);

        assert_eq!(remove(&mut items, &["b".to_string(), "x".to_string()]), 1);
        assert_eq!(uris(&items), ["a", "c", "d"]);
    }

    #[test]
    fn dedupe_plan_gives_deduped_list() {
        // deduped: a b d c - e local local, so a b go back at 0 and c at 3
        let list: Vec<Option<String>> = ["a", "b", "a", "d", "c", "b", "-", "c", "e", "local"]
            .iter()
            .map(|u| match *u {
                "-" => None,
                "local" => Some("spotify:local:x".to_string()),
                u => Some(u.to_string()),
            })
            .collect();
        let mut with_local_repeat = list.clone();
        with_local_repeat.push(Some("spotify:local:x".to_string()));

        let plan = dedupe_plan(&with_local_repeat);
        assert_eq!(plan.remove, ["a", "b", "c"]);
        assert_eq!(
            plan.insert,
            [
                (0, vec!["a".to_string(), "b".to_string()]),
                (3, vec!["c".to_string()])
            ]
        );

        let mut expected: Vec<Option<String>> = Vec::new();
        for u in &with_local_repeat {
            if u.is_none() || u.as_deref() == Some("spotify:local:x") || !expected.contains(u) {
                expected.push(u.clone());
            }
        }
        assert_eq!(apply(&with_local_repeat, &plan), expected);
        let mut deduped = with_local_repeat.clone();
        dedupe_list(&mut deduped);
        assert_eq!(deduped, expected);
        assert_eq!(dedupe_plan(&[Some("a".to_string())]), DedupePlan::default());
    }

    #[test]
    fn dedupe_plan_splits_long_runs() {
        let list: Vec<Option<String>> = (0..250)
            .chain(0..250)
            .map(|i| Some(format!("t{}", i)))
            .collect();
        let plan = dedupe_plan(&list);
        let sizes: Vec<(usize, usize)> = plan.insert.iter().map(|(p, r)| (*p, r.len())).collect();
        assert_eq!(sizes, [(0, 100), (100, 100), (200, 50)]);
        assert_eq!(apply(&list, &plan), list[..250].to_vec());
    }
}
