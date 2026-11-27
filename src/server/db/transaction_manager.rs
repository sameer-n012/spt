use crate::server::db::db_manager::DBManager;
use crate::server::db::playlist_ops::{self, Entry};
use crate::util::errors::DBError;
use crate::util::uri_helper::is_local_playlist;
use serde_json::{json, Value};

// single row in playlist_transactions that is not yet pushed
#[derive(Debug, Clone, PartialEq)]
pub struct Transaction {
    pub id: i64,
    pub op: String, // create, add, remove, dedupe or delete
    pub payload: Value,
    pub created_at: i64, // unix seconds
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Add(Vec<String>),
    Remove(Vec<String>), // every copy of each uri
    Dedupe,
    Delete,
}

impl Change {
    pub fn op(&self) -> &'static str {
        return match self {
            Change::Add(_) => "add",
            Change::Remove(_) => "remove",
            Change::Dedupe => "dedupe",
            Change::Delete => "delete",
        };
    }

    // none for create or a bad row
    pub fn from_transaction(t: &Transaction) -> Option<Change> {
        let uris = || -> Option<Vec<String>> {
            return t.payload["uris"]
                .as_array()?
                .iter()
                .map(|u| u.as_str().map(String::from))
                .collect();
        };
        return match t.op.as_str() {
            "add" => Some(Change::Add(uris()?)),
            "remove" => Some(Change::Remove(uris()?)),
            "dedupe" => Some(Change::Dedupe),
            "delete" => Some(Change::Delete),
            _ => None,
        };
    }

    pub fn payload(&self) -> Value {
        return match self {
            Change::Add(uris) | Change::Remove(uris) => json!({ "uris": uris }),
            Change::Dedupe | Change::Delete => json!({}),
        };
    }

    // applies the change to an item copy with the playlist_ops functions,
    // returns how many entries were added or removed
    pub fn apply(&self, items: &mut Vec<Entry>, added_at: &str) -> usize {
        return match self {
            Change::Add(uris) => {
                playlist_ops::append(items, uris, added_at);
                uris.len()
            }
            Change::Remove(uris) => playlist_ops::remove(items, uris),
            Change::Dedupe => playlist_ops::dedupe(items),
            Change::Delete => 0,
        };
    }
}

// playlist local state
#[derive(Debug, PartialEq, Eq)]
pub enum LocalState {
    None,         // no pending changes: read and change the spotify version
    Items,        // pending changes: the DB copy is the current version
    Deleted,      // deleted with --local, push deletes it on spotify
    UnknownLocal, // spt:playlist:<n> that does not exist (deleted or never made)
}

#[derive(Debug)]
pub struct TransactionManager<'a> {
    db: &'a DBManager,
}

impl<'a> TransactionManager<'a> {
    pub fn new(db: &'a DBManager) -> Self {
        return TransactionManager { db };
    }

    pub async fn state(&self, uri: &str) -> Result<LocalState, DBError> {
        let pending = self.db.pending_transactions(uri).await?;
        return Ok(local_state(uri, &pending));
    }

    // returns the spt:playlist:<n> uri
    pub async fn create(
        &self,
        user_id: &str,
        name: &str,
        public: bool,
        uris: &[String],
        added_at: &str,
    ) -> Result<String, DBError> {
        let mut items = Vec::new();
        playlist_ops::append(&mut items, uris, added_at);
        let payload = json!({ "name": name, "public": public, "uris": uris });
        return self
            .db
            .create_local_playlist(user_id, name, public, &items, &payload)
            .await;
    }

    // returns how many entries were added or removed
    // delete of a spotify playlist is logged only, so reads see it as deleted
    pub async fn change(
        &self,
        uri: &str,
        mut items: Vec<Entry>,
        change: &Change,
        added_at: &str,
    ) -> Result<usize, DBError> {
        if *change == Change::Delete {
            if is_local_playlist(uri) {
                self.db.delete_playlist(uri).await?;
            } else {
                self.db
                    .save_local_change(uri, None, change.op(), &change.payload())
                    .await?;
            }
            return Ok(0);
        }
        let n = change.apply(&mut items, added_at);
        self.db
            .save_local_change(uri, Some(&items), change.op(), &change.payload())
            .await?;
        return Ok(n);
    }
}

pub fn local_state(uri: &str, pending: &[Transaction]) -> LocalState {
    if pending.iter().any(|t| t.op == "delete") {
        return LocalState::Deleted;
    }
    return match (pending.is_empty(), is_local_playlist(uri)) {
        (false, _) => LocalState::Items,
        (true, true) => LocalState::UnknownLocal,
        (true, false) => LocalState::None,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tx(op: &str) -> Transaction {
        return Transaction {
            id: 1,
            op: op.to_string(),
            payload: json!({}),
            created_at: 0,
        };
    }

    #[test]
    fn states() {
        let (s, l) = ("spotify:playlist:p", "spt:playlist:1");
        assert_eq!(local_state(s, &[]), LocalState::None);
        assert_eq!(local_state(l, &[]), LocalState::UnknownLocal);
        assert_eq!(local_state(s, &[tx("add")]), LocalState::Items);
        assert_eq!(local_state(l, &[tx("create")]), LocalState::Items);
        assert_eq!(
            local_state(s, &[tx("add"), tx("delete")]),
            LocalState::Deleted
        );
    }

    #[test]
    fn change_apply_and_payload() {
        let mut items = Vec::new();
        let (a, b) = ("spotify:track:a".to_string(), "spotify:track:b".to_string());
        let add = Change::Add(vec![a.clone(), b.clone(), a.clone()]);
        assert_eq!(add.apply(&mut items, "t"), 3);
        assert_eq!(add.payload(), json!({ "uris": [a, b, a] }));
        assert_eq!(Change::Dedupe.apply(&mut items, "t"), 1);
        assert_eq!(Change::Remove(vec![a.clone()]).apply(&mut items, "t"), 1);
        assert_eq!(items.len(), 1);
        assert_eq!(Change::Delete.payload(), json!({}));
        assert_eq!(Change::Delete.op(), "delete");
    }

    #[test]
    fn change_from_row() {
        for change in [
            Change::Add(vec!["spotify:track:a".to_string()]),
            Change::Remove(vec![]),
            Change::Dedupe,
            Change::Delete,
        ] {
            let mut row = tx(change.op());
            row.payload = change.payload();
            assert_eq!(Change::from_transaction(&row), Some(change));
        }
        assert_eq!(Change::from_transaction(&tx("create")), None);
        assert_eq!(Change::from_transaction(&tx("add")), None); // no uris
    }
}
