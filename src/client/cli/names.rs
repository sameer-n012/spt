// item args given by name instead of uri (SPT-34)
use crate::client::cli::eval::PlayerApi;
use crate::client::cli::parser::Arg;
use crate::client::core::items::Item;
use crate::client::core::search_manager::SEARCH_TYPES;

// what an arg may name
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Playlist, // only own playlists (they are the only ones we can change)
    Any,
}

pub fn is_uri(text: &str) -> bool {
    return ["spotify:", "spt:", "device:"]
        .iter()
        .any(|p| text.starts_with(p));
}

// uris and quoted args are one reference each, other words next to each other are one name:
// `Road Trip spotify:track:a "Song A" "Song B"` -> Road Trip, the uri, Song A, Song B
pub fn group(plain: &[&Arg]) -> Vec<String> {
    let mut refs: Vec<String> = Vec::new();
    let mut words: Vec<&str> = Vec::new();
    for arg in plain {
        if arg.quoted || is_uri(&arg.text) {
            if !words.is_empty() {
                refs.push(words.join(" "));
                words.clear();
            }
            refs.push(arg.text.clone());
        } else {
            words.push(&arg.text);
        }
    }
    if !words.is_empty() {
        refs.push(words.join(" "));
    }
    return refs;
}

// the id is the last part of a uri (spotify:playlist:<id>, device:<id>)
fn bare_id(uri: &str) -> &str {
    return uri.rsplit(':').next().unwrap_or(uri);
}

// exact name, case ignored
fn same_name(item: &Item, name: &str) -> bool {
    return item
        .data
        .as_ref()
        .and_then(|d| d["name"].as_str())
        .is_some_and(|n| n.to_lowercase() == name.to_lowercase());
}

// an id match comes before a name match
pub fn find<'a>(items: &'a [Item], text: &str) -> Option<&'a Item> {
    return items
        .iter()
        .find(|i| bare_id(&i.id) == text)
        .or_else(|| items.iter().find(|i| same_name(i, text)));
}

// the lists names are looked up in, each fetched at most once per command.
// devices are not here: no item command takes device args (`device` finds its own names)
#[derive(Default)]
pub struct Names {
    playlists: Option<Vec<Item>>,
    recent: Option<Vec<Item>>,
}

impl Names {
    // the uri for a uri, playlist id or name. order: own playlists (id, then name),
    // recently played, then spotify search (first exact match)
    pub async fn resolve<A: PlayerApi>(
        &mut self,
        api: &mut A,
        text: &str,
        scope: Scope,
    ) -> Result<String, String> {
        if is_uri(text) {
            return Ok(text.to_string());
        }
        if self.playlists.is_none() {
            self.playlists = Some(api.playlists(false).await?);
        }
        if let Some(item) = find(self.playlists.as_deref().unwrap_or(&[]), text) {
            return Ok(item.id.clone());
        }
        if scope == Scope::Playlist {
            return Err(format!(
                "Error: you have no playlist named `{}`; use a playlist uri",
                text
            ));
        }

        if self.recent.is_none() {
            self.recent = Some(api.recent(50).await?);
        }
        let recent = self.recent.as_deref().unwrap_or(&[]);
        if let Some(item) = recent.iter().find(|i| same_name(i, text)) {
            return Ok(item.id.clone());
        }

        let types: Vec<String> = SEARCH_TYPES.iter().map(|t| t.to_string()).collect();
        let found = api.search(text, &types, 10).await?;
        if let Some(item) = found.iter().find(|i| same_name(i, text)) {
            return Ok(item.id.clone());
        }
        return Err(format!(
            "Error: nothing named `{}` found; use a uri, or quote each name, e.g. \"Song A\" \"Song B\"",
            text
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arg(text: &str, quoted: bool) -> Arg {
        return Arg {
            text: text.to_string(),
            quoted,
        };
    }

    #[test]
    fn groups_words_into_names() {
        let args = [
            arg("Road", false),
            arg("Trip", false),
            arg("spotify:track:a", false),
            arg("Song A", true),
            arg("Song", false),
            arg("B", false),
            arg("and", true),
        ];
        let refs: Vec<&Arg> = args.iter().collect();
        assert_eq!(
            group(&refs),
            ["Road Trip", "spotify:track:a", "Song A", "Song B", "and"]
        );
        assert!(group(&[]).is_empty());
    }

    #[test]
    fn id_before_name() {
        let item = |uri: &str, name: &str| {
            Item::new(uri, Some(serde_json::json!({"uri": uri, "name": name})))
        };
        // the second item is named like the first one's id
        let items = [
            item("spotify:playlist:p1", "Mix"),
            item("spotify:playlist:p2", "p1"),
        ];
        assert_eq!(find(&items, "p1").unwrap().id, "spotify:playlist:p1");
        assert_eq!(find(&items, "mix").unwrap().id, "spotify:playlist:p1");
        assert!(find(&items, "Mi").is_none());
    }
}
