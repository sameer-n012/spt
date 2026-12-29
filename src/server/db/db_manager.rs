use crate::server::db::playlist_ops::Entry;
use crate::server::db::transaction_manager::Transaction;
use crate::util::errors::DBError;
use crate::util::uri_helper::{get_id_from_uri, get_uri_type, UriType, LOCAL_PLAYLIST_PREFIX};
use serde_json::{json, Value};
use sqlx::Row;
use std::collections::HashMap;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use sqlx::{sqlite::SqliteConnectOptions, SqlitePool};

// schema embedded at compile time so the server does not depend on cwd
const DB_SETUP_SQL: &str = include_str!("../../../scripts/sql/db_setup.sql");

// analytics thresholds (ms), positions come from the 10s now-playing poll
const SKIP_MAX_MS: i64 = 30000; // left before this: skip, else play
const REPLAY_MAX_MS: i64 = 10000; // same item back below this: replay

// a listen this old counts half as much for recency
const RECENCY_HALF_LIFE_SECS: f64 = 30.0 * 24.0 * 3600.0; // 30 days

// sum of 0.5^(age / half-life) over listens (plays + replays)
pub fn recency(total_listens: i64, last_played: Option<i64>, logged: &[i64], now: i64) -> f64 {
    let weight = |at: i64| 0.5_f64.powf((now - at).max(0) as f64 / RECENCY_HALF_LIFE_SECS);
    let unlogged = (total_listens - logged.len() as i64).max(0);
    let unlogged_at = logged.iter().min().copied().or(last_played);
    let old = match unlogged_at {
        Some(at) => unlogged as f64 * weight(at),
        None => 0.0,
    };
    return logged.iter().map(|&at| weight(at)).sum::<f64>() + old;
}

// name, description, public, collaborative, snapshot_id, owner id, owner display name
type PlaylistRow = (String, Option<String>, bool, bool, String, String, String);

type SqliteTx<'a> = sqlx::Transaction<'a, sqlx::Sqlite>;

// replaces the rows of a playlist's item copy
async fn replace_items(tx: &mut SqliteTx<'_>, uri: &str, items: &[Entry]) -> Result<(), DBError> {
    sqlx::query("DELETE FROM playlist_items WHERE playlist_uri = $1")
        .bind(uri)
        .execute(&mut **tx)
        .await
        .map_err(|_| DBError::QueryError)?;
    for (position, entry) in items.iter().enumerate() {
        sqlx::query(
            "INSERT INTO playlist_items (playlist_uri, position, item_uri, added_at) \
                VALUES ($1, $2, $3, $4)",
        )
        .bind(uri)
        .bind(position as i64)
        .bind(&entry.uri)
        .bind(&entry.added_at)
        .execute(&mut **tx)
        .await
        .map_err(|_| DBError::QueryError)?;
    }
    return Ok(());
}

// appends a pending change to playlist_transactions
// returns its id
async fn log_transaction(
    tx: &mut SqliteTx<'_>,
    uri: &str,
    op: &str,
    payload: &serde_json::Value,
) -> Result<i64, DBError> {
    let res = sqlx::query(
        "INSERT INTO playlist_transactions (playlist_uri, op, payload, created_at) \
            VALUES ($1, $2, $3, $4)",
    )
    .bind(uri)
    .bind(op)
    .bind(payload.to_string())
    .bind(chrono::Utc::now().timestamp())
    .execute(&mut **tx)
    .await
    .map_err(|_| DBError::QueryError)?;
    return Ok(res.last_insert_rowid());
}

fn artist_json(uri: &str, name: &str) -> serde_json::Value {
    return serde_json::json!({
        "type": "artist",
        "uri": uri,
        "id": get_id_from_uri(uri),
        "name": name,
    });
}

#[derive(Debug, Clone)]
pub struct DBManager {
    connection: Option<SqlitePool>,
    db_url: String,
    db_port: u16,
}

impl DBManager {
    pub fn new(db_url: String, db_port: u16) -> Self {
        DBManager {
            connection: None,
            db_url,
            db_port,
        }
    }

    // DB Caching: Get/Insert Methods for Each Item Type
    // get_* rebuilds the spotify api response from the cache data

    pub async fn get_track(&self, uri: &str) -> Result<Option<serde_json::Value>, DBError> {
        let row: Option<(String, String, i64, i64, i64, bool)> = sqlx::query_as(
            "SELECT name, album_uri, track_number, disc_number, duration_ms, explicit \
                FROM tracks WHERE uri = $1",
        )
        .bind(uri)
        .fetch_optional(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError)?;
        let Some((name, album_uri, track_number, disc_number, duration_ms, explicit)) = row else {
            return Ok(None);
        };

        // rowid keeps insert order (spotify order for main artist first)
        let artists: Vec<(String, String)> = sqlx::query_as(
            "SELECT a.uri, a.name FROM track_artists ta JOIN artists a ON a.uri = ta.artist_uri \
                WHERE ta.track_uri = $1 ORDER BY ta.rowid",
        )
        .bind(uri)
        .fetch_all(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError)?;

        return Ok(Some(serde_json::json!({
            "type": "track",
            "uri": uri,
            "id": get_id_from_uri(uri),
            "name": name,
            "track_number": track_number,
            "disc_number": disc_number,
            "duration_ms": duration_ms,
            "explicit": explicit,
            "album": self.get_album(&album_uri).await?,
            "artists": artists
                .iter()
                .map(|(uri, name)| artist_json(uri, name))
                .collect::<Vec<_>>(),
        })));
    }

    pub async fn insert_track(&self, track: &crate::models::track::Track) -> Result<(), DBError> {
        let query = track.generate_insert_query();
        query
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?;
        Ok(())
    }

    pub async fn get_album(&self, uri: &str) -> Result<Option<serde_json::Value>, DBError> {
        let row: Option<(String, String, String)> =
            sqlx::query_as("SELECT name, type, release_date FROM albums WHERE uri = $1")
                .bind(uri)
                .fetch_optional(self.connection.as_ref().unwrap())
                .await
                .map_err(|_| DBError::QueryError)?;
        return Ok(row.map(|(name, album_type, release_date)| {
            serde_json::json!({
                "type": "album",
                "uri": uri,
                "id": get_id_from_uri(uri),
                "name": name,
                "album_type": album_type,
                "release_date": release_date,
            })
        }));
    }

    pub async fn insert_album(&self, album: &crate::models::album::Album) -> Result<(), DBError> {
        let query = album.generate_insert_query();
        query
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?;
        Ok(())
    }

    pub async fn get_artist(&self, uri: &str) -> Result<Option<serde_json::Value>, DBError> {
        let name: Option<String> = sqlx::query_scalar("SELECT name FROM artists WHERE uri = $1")
            .bind(uri)
            .fetch_optional(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?;
        return Ok(name.map(|name| artist_json(uri, &name)));
    }

    pub async fn insert_artist(
        &self,
        artist: &crate::models::artist::Artist,
    ) -> Result<(), DBError> {
        let query = artist.generate_insert_query();
        query
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?;
        Ok(())
    }

    pub async fn get_playlist(&self, uri: &str) -> Result<Option<serde_json::Value>, DBError> {
        // owner id is the spotify id, users.user_id is the account_id
        let row: Option<PlaylistRow> = sqlx::query_as(
            "SELECT p.name, p.description, p.public, p.collaborative, p.snapshot_id, \
                    COALESCE(u.spotify_id, u.user_id), u.display_name \
                    FROM playlists p JOIN users u ON u.user_id = p.user_id WHERE p.uri = $1",
        )
        .bind(uri)
        .fetch_optional(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError)?;
        return Ok(row.map(
            |(name, description, public, collaborative, snapshot_id, owner_id, owner_name)| {
                serde_json::json!({
                    "type": "playlist",
                    "uri": uri,
                    "id": get_id_from_uri(uri),
                    "name": name,
                    "description": description,
                    "public": public,
                    "collaborative": collaborative,
                    "snapshot_id": snapshot_id,
                    "owner": {
                        "type": "user",
                        "uri": format!("spotify:user:{}", owner_id),
                        "id": owner_id,
                        "display_name": owner_name,
                    },
                })
            },
        ));
    }

    pub async fn insert_playlist(
        &self,
        playlist: &crate::models::playlist::Playlist,
    ) -> Result<(), DBError> {
        let query = playlist.generate_insert_query();
        query
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?;
        Ok(())
    }

    // DB copy of a playlist's items in order, None when there is no copy
    pub async fn get_playlist_items(&self, uri: &str) -> Result<Option<Vec<Entry>>, DBError> {
        let pool = self.connection.as_ref().unwrap();
        let snapshot: Option<Option<String>> =
            sqlx::query_scalar("SELECT items_snapshot_id FROM playlists WHERE uri = $1")
                .bind(uri)
                .fetch_optional(pool)
                .await
                .map_err(|_| DBError::QueryError)?;
        if snapshot.flatten().is_none() {
            return Ok(None);
        }
        let rows: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT item_uri, added_at FROM playlist_items WHERE playlist_uri = $1 \
                ORDER BY position",
        )
        .bind(uri)
        .fetch_all(pool)
        .await
        .map_err(|_| DBError::QueryError)?;
        return Ok(Some(
            rows.into_iter()
                .map(|(uri, added_at)| Entry { uri, added_at })
                .collect(),
        ));
    }

    // replaces the copy of a playlist's items
    // the playlist itself must be cached already
    pub async fn save_playlist_items(
        &self,
        uri: &str,
        items: &[Entry],
        snapshot_id: &str,
    ) -> Result<(), DBError> {
        let mut tx = self
            .connection
            .as_ref()
            .unwrap()
            .begin()
            .await
            .map_err(|_| DBError::QueryError)?;
        let updated = sqlx::query("UPDATE playlists SET items_snapshot_id = $1 WHERE uri = $2")
            .bind(snapshot_id)
            .bind(uri)
            .execute(&mut *tx)
            .await
            .map_err(|_| DBError::QueryError)?;
        if updated.rows_affected() == 0 {
            // playlist not cached, rolled back on drop
            return Err(DBError::QueryError);
        }
        replace_items(&mut tx, uri, items).await?;
        return tx.commit().await.map_err(|_| DBError::QueryError);
    }

    // a local change in one DB transaction
    // the log row, and the new item copy if given
    // the copy keeps its items_snapshot_id (the spotify base of the local changes)
    pub async fn save_local_change(
        &self,
        uri: &str,
        items: Option<&[Entry]>,
        op: &str,
        payload: &serde_json::Value,
    ) -> Result<(), DBError> {
        let mut tx = self
            .connection
            .as_ref()
            .unwrap()
            .begin()
            .await
            .map_err(|_| DBError::QueryError)?;
        if let Some(items) = items {
            let base: Option<Option<String>> =
                sqlx::query_scalar("SELECT items_snapshot_id FROM playlists WHERE uri = $1")
                    .bind(uri)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(|_| DBError::QueryError)?;
            if base.flatten().is_none() {
                // no copy to change, rolled back on drop
                return Err(DBError::QueryError);
            }
            replace_items(&mut tx, uri, items).await?;
        }
        log_transaction(&mut tx, uri, op, payload).await?;
        return tx.commit().await.map_err(|_| DBError::QueryError);
    }

    // new local playlist with its items and create row, returns the uri
    // the uri is spt:playlist:<id of the create row>
    // snapshot ids are "" since no spotify version
    pub async fn create_local_playlist(
        &self,
        user_id: &str,
        name: &str,
        public: bool,
        items: &[Entry],
        payload: &serde_json::Value,
    ) -> Result<String, DBError> {
        let mut tx = self
            .connection
            .as_ref()
            .unwrap()
            .begin()
            .await
            .map_err(|_| DBError::QueryError)?;
        let id = log_transaction(&mut tx, "", "create", payload).await?;
        let uri = format!("{}{}", LOCAL_PLAYLIST_PREFIX, id);
        sqlx::query("UPDATE playlist_transactions SET playlist_uri = $1 WHERE id = $2")
            .bind(&uri)
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(|_| DBError::QueryError)?;
        sqlx::query(
            "INSERT INTO playlists (uri, user_id, name, public, collaborative, snapshot_id, \
                items_snapshot_id) VALUES ($1, $2, $3, $4, FALSE, '', '')",
        )
        .bind(&uri)
        .bind(user_id)
        .bind(name)
        .bind(public)
        .execute(&mut *tx)
        .await
        .map_err(|_| DBError::QueryError)?;
        replace_items(&mut tx, &uri, items).await?;
        tx.commit().await.map_err(|_| DBError::QueryError)?;
        return Ok(uri);
    }

    // playlists with changes not pushed yet
    pub async fn pending_playlists(&self) -> Result<Vec<String>, DBError> {
        return sqlx::query_scalar(
            "SELECT playlist_uri FROM playlist_transactions WHERE pushed_at IS NULL \
                GROUP BY playlist_uri ORDER BY MIN(id)",
        )
        .fetch_all(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError);
    }

    // the spotify snapshot that the item copy is based on
    pub async fn items_base(&self, uri: &str) -> Result<Option<String>, DBError> {
        let base: Option<Option<String>> =
            sqlx::query_scalar("SELECT items_snapshot_id FROM playlists WHERE uri = $1")
                .bind(uri)
                .fetch_optional(self.connection.as_ref().unwrap())
                .await
                .map_err(|_| DBError::QueryError)?;
        return Ok(base.flatten());
    }

    // the spotify playlist that a pushed local playlist became
    pub async fn alias_target(&self, local_uri: &str) -> Result<Option<String>, DBError> {
        return sqlx::query_scalar("SELECT uri FROM playlists WHERE local_uri = $1")
            .bind(local_uri)
            .fetch_optional(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError);
    }

    // marks one change as sent to spotify
    pub async fn mark_pushed(&self, id: i64) -> Result<(), DBError> {
        sqlx::query("UPDATE playlist_transactions SET pushed_at = $1 WHERE id = $2")
            .bind(chrono::Utc::now().timestamp())
            .bind(id)
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?;
        return Ok(());
    }

    // drops the pending changes of a spotify playlist and its item copy,
    pub async fn discard_pending(&self, uri: &str) -> Result<(), DBError> {
        let mut tx = self
            .connection
            .as_ref()
            .unwrap()
            .begin()
            .await
            .map_err(|_| DBError::QueryError)?;
        for query in [
            "DELETE FROM playlist_transactions WHERE playlist_uri = $1 AND pushed_at IS NULL",
            "DELETE FROM playlist_items WHERE playlist_uri = $1",
            "UPDATE playlists SET items_snapshot_id = NULL WHERE uri = $1",
        ] {
            sqlx::query(query)
                .bind(uri)
                .execute(&mut *tx)
                .await
                .map_err(|_| DBError::QueryError)?;
        }
        return tx.commit().await.map_err(|_| DBError::QueryError);
    }

    // a local playlist was created on spotify as `uri` (already cached with cache_item_from_api):
    // its item copy and pending changes move to `uri` with `snapshot` (the new, empty
    // playlist) as the base, the local uri becomes an alias, and the create row becomes an
    // add row of its items (same id, so the changes keep their order for the replay)
    pub async fn adopt_local_playlist(
        &self,
        local_uri: &str,
        uri: &str,
        snapshot: &str,
    ) -> Result<(), DBError> {
        let mut tx = self
            .connection
            .as_ref()
            .unwrap()
            .begin()
            .await
            .map_err(|_| DBError::QueryError)?;
        let create: Option<(i64, String)> = sqlx::query_as(
            "SELECT id, payload FROM playlist_transactions \
                WHERE playlist_uri = $1 AND op = 'create' AND pushed_at IS NULL",
        )
        .bind(local_uri)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| DBError::QueryError)?;
        let (create_id, payload) = create.ok_or(DBError::QueryError)?;
        let payload: serde_json::Value =
            serde_json::from_str(&payload).map_err(|_| DBError::QueryError)?;
        let add = serde_json::json!({ "uris": payload["uris"] });

        sqlx::query("UPDATE playlist_transactions SET op = 'add', payload = $1 WHERE id = $2")
            .bind(add.to_string())
            .bind(create_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| DBError::QueryError)?;
        sqlx::query(
            "UPDATE playlist_transactions SET playlist_uri = $1 \
                WHERE playlist_uri = $2 AND pushed_at IS NULL",
        )
        .bind(uri)
        .bind(local_uri)
        .execute(&mut *tx)
        .await
        .map_err(|_| DBError::QueryError)?;
        sqlx::query("UPDATE playlist_items SET playlist_uri = $1 WHERE playlist_uri = $2")
            .bind(uri)
            .bind(local_uri)
            .execute(&mut *tx)
            .await
            .map_err(|_| DBError::QueryError)?;
        sqlx::query("DELETE FROM playlists WHERE uri = $1")
            .bind(local_uri)
            .execute(&mut *tx)
            .await
            .map_err(|_| DBError::QueryError)?;
        let updated = sqlx::query(
            "UPDATE playlists SET local_uri = $1, items_snapshot_id = $2 WHERE uri = $3",
        )
        .bind(local_uri)
        .bind(snapshot)
        .bind(uri)
        .execute(&mut *tx)
        .await
        .map_err(|_| DBError::QueryError)?;
        if updated.rows_affected() == 0 {
            // new playlist not cached, rolled back on drop
            return Err(DBError::QueryError);
        }
        return tx.commit().await.map_err(|_| DBError::QueryError);
    }

    // changes not pushed yet, oldest first
    pub async fn pending_transactions(&self, uri: &str) -> Result<Vec<Transaction>, DBError> {
        let rows: Vec<(i64, String, String, i64)> = sqlx::query_as(
            "SELECT id, op, payload, created_at FROM playlist_transactions \
                WHERE playlist_uri = $1 AND pushed_at IS NULL ORDER BY id",
        )
        .bind(uri)
        .fetch_all(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError)?;
        return rows
            .into_iter()
            .map(|(id, op, payload, created_at)| {
                Ok(Transaction {
                    id,
                    op,
                    payload: serde_json::from_str(&payload).map_err(|_| DBError::QueryError)?,
                    created_at,
                })
            })
            .collect();
    }

    // removes a playlist, its item copy and its change log
    // used when it is deleted on spotify or locally
    pub async fn delete_playlist(&self, uri: &str) -> Result<(), DBError> {
        let mut tx = self
            .connection
            .as_ref()
            .unwrap()
            .begin()
            .await
            .map_err(|_| DBError::QueryError)?;
        for query in [
            "DELETE FROM playlist_transactions WHERE playlist_uri = $1",
            "DELETE FROM playlist_items WHERE playlist_uri = $1",
            "DELETE FROM playlists WHERE uri = $1",
        ] {
            sqlx::query(query)
                .bind(uri)
                .execute(&mut *tx)
                .await
                .map_err(|_| DBError::QueryError)?;
        }
        return tx.commit().await.map_err(|_| DBError::QueryError);
    }

    // the spotify id of a signed-in user (users.user_id is the account_id)
    pub async fn spotify_id(&self, user_id: &str) -> Result<Option<String>, DBError> {
        let id: Option<Option<String>> =
            sqlx::query_scalar("SELECT spotify_id FROM users WHERE user_id = $1")
                .bind(user_id)
                .fetch_optional(self.connection.as_ref().unwrap())
                .await
                .map_err(|_| DBError::QueryError)?;
        return Ok(id.flatten());
    }

    // true when the playlist has local changes that are not pushed yet
    pub async fn has_pending_changes(&self, uri: &str) -> Result<bool, DBError> {
        return sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM playlist_transactions \
                WHERE playlist_uri = $1 AND pushed_at IS NULL)",
        )
        .bind(uri)
        .fetch_one(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError);
    }

    pub async fn get_episode(&self, uri: &str) -> Result<Option<serde_json::Value>, DBError> {
        // episode_number is left out, spotify doesn't have it (always 0 when cached)
        let row: Option<(String, String, String, Option<String>, i64, bool)> = sqlx::query_as(
            "SELECT name, show_uri, release_date, description, duration_ms, explicit \
                FROM episodes WHERE uri = $1",
        )
        .bind(uri)
        .fetch_optional(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError)?;
        let Some((name, show_uri, release_date, description, duration_ms, explicit)) = row else {
            return Ok(None);
        };

        return Ok(Some(serde_json::json!({
            "type": "episode",
            "uri": uri,
            "id": get_id_from_uri(uri),
            "name": name,
            "release_date": release_date,
            "description": description,
            "duration_ms": duration_ms,
            "explicit": explicit,
            "show": self.get_show(&show_uri).await?,
        })));
    }

    pub async fn insert_episode(
        &self,
        episode: &crate::models::episode::Episode,
    ) -> Result<(), DBError> {
        let query = episode.generate_insert_query();
        query
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?;
        Ok(())
    }

    pub async fn get_show(&self, uri: &str) -> Result<Option<serde_json::Value>, DBError> {
        let row: Option<(String, String, Option<String>)> =
            sqlx::query_as("SELECT name, publisher, description FROM shows WHERE uri = $1")
                .bind(uri)
                .fetch_optional(self.connection.as_ref().unwrap())
                .await
                .map_err(|_| DBError::QueryError)?;
        return Ok(row.map(|(name, publisher, description)| {
            serde_json::json!({
                "type": "show",
                "uri": uri,
                "id": get_id_from_uri(uri),
                "name": name,
                "publisher": publisher,
                "description": description,
            })
        }));
    }

    pub async fn insert_show(&self, show: &crate::models::show::Show) -> Result<(), DBError> {
        let query = show.generate_insert_query();
        query
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?;
        Ok(())
    }

    // --- Cached OAuth token storage (dev/test convenience, see cached_auth_tokens) ---

    pub async fn save_cached_auth_tokens(
        &self,
        spotify_client_id: &str,
        access_token: Option<&str>,
        access_token_expiry_unix: Option<i64>,
        refresh_token: &str,
        updated_at_unix: i64,
    ) -> Result<(), DBError> {
        sqlx::query(
            "INSERT INTO cached_auth_tokens \
                (spotify_client_id, access_token, access_token_expiry, refresh_token, updated_at) \
                VALUES ($1, $2, $3, $4, $5) \
                ON CONFLICT(spotify_client_id) DO UPDATE SET \
                access_token = excluded.access_token, \
                access_token_expiry = excluded.access_token_expiry, \
                refresh_token = excluded.refresh_token, \
                updated_at = excluded.updated_at",
        )
        .bind(spotify_client_id)
        .bind(access_token)
        .bind(access_token_expiry_unix)
        .bind(refresh_token)
        .bind(updated_at_unix)
        .execute(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError)?;

        Ok(())
    }

    pub async fn load_cached_auth_tokens(
        &self,
        spotify_client_id: &str,
    ) -> Result<Option<(Option<String>, Option<i64>, String)>, DBError> {
        let row = sqlx::query(
            "SELECT access_token, access_token_expiry, refresh_token \
                FROM cached_auth_tokens WHERE spotify_client_id = $1",
        )
        .bind(spotify_client_id)
        .fetch_optional(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError)?;

        Ok(row.map(|r| {
            let access_token: Option<String> = r.try_get("access_token").unwrap_or(None);
            let access_token_expiry: Option<i64> = r.try_get("access_token_expiry").unwrap_or(None);
            let refresh_token: String = r.try_get("refresh_token").unwrap_or_default();
            (access_token, access_token_expiry, refresh_token)
        }))
    }

    // --- Cache population from live Spotify API responses ---
    //
    // Called after a cache-miss fetch (see routes.rs's per-item lookup routes) to store the
    // freshly-fetched item so the next lookup can be served from SQLite instead of hitting
    // Spotify again. Best-effort: a mapping/insert failure here should never fail the request
    // that's already carrying a perfectly good live API response back to the caller.
    //
    // Spotify's response shapes don't line up 1:1 with this project's flatter DB schema (nested
    // album/artist/show objects, renamed fields like album_type vs. this schema's `type`), so
    // each cache_*_from_api method below re-maps fields before handing them to the existing
    // Model::from_api_record()/generate_insert_query() pair.

    pub async fn cache_item_from_api(
        &self,
        uri: &str,
        api_json: &serde_json::Value,
    ) -> Result<(), DBError> {
        match get_uri_type(uri) {
            UriType::Track => self.cache_track_from_api(api_json).await,
            UriType::Album => self.cache_album_from_api(api_json).await,
            UriType::Artist => self.cache_artist_from_api(api_json).await,
            UriType::Episode => self.cache_episode_from_api(api_json).await,
            UriType::Show => self.cache_show_from_api(api_json).await,
            UriType::Playlist => self.cache_playlist_from_api(api_json).await,
            UriType::Unknown => Err(DBError::InvalidURI),
        }
    }

    async fn cache_track_from_api(&self, json: &serde_json::Value) -> Result<(), DBError> {
        // Cache the embedded SimplifiedAlbumObject/SimplifiedArtistObjects first (best-effort —
        // a failure here shouldn't stop the track itself from being cached).
        let _ = self.cache_album_from_api(&json["album"]).await;
        if let Some(artists) = json["artists"].as_array() {
            for artist_json in artists {
                let _ = self.cache_artist_from_api(artist_json).await;
            }
        }

        let mapped = serde_json::json!({
            "uri": json["uri"].clone(),
            "name": json["name"].clone(),
            "album_uri": json["album"]["uri"].clone(),
            "track_number": json["track_number"].clone(),
            "disc_number": json["disc_number"].clone(),
            "duration_ms": json["duration_ms"].clone(),
            "explicit": json["explicit"].clone(),
            "popularity": json["popularity"].clone(), // deprecated field; commonly absent/null
        });

        let track = crate::models::track::Track::from_api_record(mapped, None)
            .map_err(|_| DBError::CacheParseError)?;

        track
            .generate_insert_query()
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?;

        if let Some(artists) = json["artists"].as_array() {
            for artist_json in artists {
                if let Some(artist_uri) = artist_json["uri"].as_str() {
                    let _ = sqlx::query(
                        "INSERT OR IGNORE INTO track_artists (track_uri, artist_uri) VALUES ($1, $2)",
                    )
                    .bind(&track.uri)
                    .bind(artist_uri)
                    .execute(self.connection.as_ref().unwrap())
                    .await;
                }
            }
        }

        Ok(())
    }

    async fn cache_album_from_api(&self, json: &serde_json::Value) -> Result<(), DBError> {
        let mapped = serde_json::json!({
            "uri": json["uri"].clone(),
            "name": json["name"].clone(),
            "type": json["album_type"].clone(), // Spotify calls this `album_type`, not `type`
            "release_date": json["release_date"].clone(),
        });

        let album = crate::models::album::Album::from_api_record(mapped)
            .map_err(|_| DBError::CacheParseError)?;

        album
            .generate_insert_query()
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?;

        Ok(())
    }

    async fn cache_artist_from_api(&self, json: &serde_json::Value) -> Result<(), DBError> {
        // Spotify's ArtistObject already has flat uri/name fields matching this model directly.
        let artist = crate::models::artist::Artist::from_api_record(json.clone())
            .map_err(|_| DBError::CacheParseError)?;

        artist
            .generate_insert_query()
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?;

        Ok(())
    }

    async fn cache_show_from_api(&self, json: &serde_json::Value) -> Result<(), DBError> {
        // Spotify's Show/SimplifiedShowObject already has flat uri/name/publisher/description
        // fields matching this model directly.
        let show = crate::models::show::Show::from_api_record(json.clone())
            .map_err(|_| DBError::CacheParseError)?;

        show.generate_insert_query()
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?;

        Ok(())
    }

    async fn cache_episode_from_api(&self, json: &serde_json::Value) -> Result<(), DBError> {
        // Cache the embedded SimplifiedShowObject first (best-effort).
        let _ = self.cache_show_from_api(&json["show"]).await;

        let mapped = serde_json::json!({
            "uri": json["uri"].clone(),
            "name": json["name"].clone(),
            "show_uri": json["show"]["uri"].clone(),
            // Spotify's episode objects don't expose a stored episode-number field the way this
            // schema expects one; default to 0 rather than dropping the episode from the cache.
            "episode_number": if json["episode_number"].is_null() {
                serde_json::json!(0)
            } else {
                json["episode_number"].clone()
            },
            "release_date": json["release_date"].clone(),
            "description": json["description"].clone(),
            "duration_ms": json["duration_ms"].clone(),
            "explicit": json["explicit"].clone(),
        });

        let episode = crate::models::episode::Episode::from_api_record(mapped, None)
            .map_err(|_| DBError::CacheParseError)?;

        episode
            .generate_insert_query()
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?;

        Ok(())
    }

    async fn cache_playlist_from_api(&self, json: &serde_json::Value) -> Result<(), DBError> {
        let owner_id = json["owner"]["id"].as_str().unwrap_or_default().to_string();
        let display_name = json["owner"]["display_name"]
            .as_str()
            .unwrap_or(&owner_id)
            .to_string();

        // a signed-in owner already has a row keyed by account_id, else key by spotify id
        let user_id: String = sqlx::query_scalar("SELECT user_id FROM users WHERE spotify_id = $1")
            .bind(&owner_id)
            .fetch_optional(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?
            .unwrap_or(owner_id);

        // playlists.user_id has no other source of truth here; ensure a minimal placeholder
        // user row exists for the owner so caching a playlist doesn't depend on its owner ever
        // having authorized this app themselves.
        let _ = sqlx::query(
            "INSERT INTO users (user_id, display_name) VALUES ($1, $2) \
                ON CONFLICT(user_id) DO NOTHING",
        )
        .bind(&user_id)
        .bind(&display_name)
        .execute(self.connection.as_ref().unwrap())
        .await;

        let mapped = serde_json::json!({
            "uri": json["uri"].clone(),
            "user_id": user_id,
            "name": json["name"].clone(),
            "description": json["description"].clone(),
            "public": json["public"].clone(),
            "collaborative": json["collaborative"].clone(),
            "snapshot_id": json["snapshot_id"].clone(),
        });

        let playlist = crate::models::playlist::Playlist::from_api_record(mapped)
            .map_err(|_| DBError::CacheParseError)?;

        playlist
            .generate_insert_query()
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?;

        Ok(())
    }

    // Removes a cached token entry once its refresh token is confirmed dead (e.g. Spotify's
    // token endpoint returned invalid_grant), so a future server start doesn't keep retrying a
    // refresh token that can never succeed again before falling back to browser auth.
    pub async fn delete_cached_auth_tokens(&self, spotify_client_id: &str) -> Result<(), DBError> {
        sqlx::query("DELETE FROM cached_auth_tokens WHERE spotify_client_id = $1")
            .bind(spotify_client_id)
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?;

        Ok(())
    }

    pub async fn setup(&mut self) -> Result<(), DBError> {
        let db_addr = if self.db_port > 0 {
            format!("{}:{}", self.db_url, self.db_port)
        } else {
            self.db_url.clone()
        };

        let opts = SqliteConnectOptions::from_str(&db_addr)
            .map_err(|_| DBError::ConnectionError)?
            .create_if_missing(true);

        let conn = SqlitePool::connect_with(opts)
            .await
            .map_err(|_| DBError::ConnectionError)?;

        self.connection = Some(conn);

        // runs on every start, contains only CREATE TABLE IF NOT EXISTS so safe
        // & adds new tables to a DB file that was made with an older schema.
        sqlx::query(DB_SETUP_SQL)
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::SetupError)?;

        // columns added later, CREATE TABLE IF NOT EXISTS won't add them to old DBs
        self.add_column_if_missing("users", "spotify_id", "TEXT")
            .await?;
        self.add_column_if_missing("playlists", "items_snapshot_id", "TEXT")
            .await?;
        self.add_column_if_missing("playlists", "local_uri", "TEXT")
            .await?;
        sqlx::query("CREATE UNIQUE INDEX IF NOT EXISTS users_spotify_id ON users (spotify_id)")
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::SetupError)?;

        Ok(())
    }

    async fn add_column_if_missing(
        &self,
        table: &str,
        column: &str,
        sql_type: &str,
    ) -> Result<(), DBError> {
        let exists: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM pragma_table_info($1) WHERE name = $2")
                .bind(table)
                .bind(column)
                .fetch_one(self.connection.as_ref().unwrap())
                .await
                .map_err(|_| DBError::SetupError)?;
        if exists == 0 {
            sqlx::query(&format!(
                "ALTER TABLE {} ADD COLUMN {} {}",
                table, column, sql_type
            ))
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::SetupError)?;
        }
        return Ok(());
    }

    // stores a reccobeats audio-features object on a cached track
    pub async fn save_audio_features(
        &self,
        uri: &str,
        features: &serde_json::Value,
    ) -> Result<(), DBError> {
        sqlx::query(
            "UPDATE tracks SET acousticness = $1, danceability = $2, energy = $3, \
                instrumentalness = $4, liveness = $5, loudness = $6, speechiness = $7, \
                tempo = $8, valence = $9, pitch_class_key = $10 WHERE uri = $11",
        )
        .bind(features["acousticness"].as_f64())
        .bind(features["danceability"].as_f64())
        .bind(features["energy"].as_f64())
        .bind(features["instrumentalness"].as_f64())
        .bind(features["liveness"].as_f64())
        .bind(features["loudness"].as_f64())
        .bind(features["speechiness"].as_f64())
        .bind(features["tempo"].as_f64())
        .bind(features["valence"].as_f64())
        // -1 means no key detected
        .bind(features["key"].as_i64().filter(|k| *k >= 0))
        .bind(uri)
        .execute(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError)?;

        Ok(())
    }

    // stored audio features in reccobeats field names,
    // none if the track or its features are missing
    pub async fn get_audio_features(
        &self,
        uri: &str,
    ) -> Result<Option<serde_json::Value>, DBError> {
        let row = sqlx::query(
            "SELECT acousticness, danceability, energy, instrumentalness, liveness, loudness, \
                speechiness, tempo, valence, pitch_class_key FROM tracks \
                WHERE uri = $1 AND tempo IS NOT NULL",
        )
        .bind(uri)
        .fetch_optional(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError)?;

        let Some(row) = row else {
            return Ok(None);
        };
        let num = |col: &str| row.try_get::<Option<f64>, _>(col).ok().flatten();
        return Ok(Some(serde_json::json!({
            "acousticness": num("acousticness"),
            "danceability": num("danceability"),
            "energy": num("energy"),
            "instrumentalness": num("instrumentalness"),
            "liveness": num("liveness"),
            "loudness": num("loudness"),
            "speechiness": num("speechiness"),
            "tempo": num("tempo"),
            "valence": num("valence"),
            "key": row.try_get::<Option<i64>, _>("pitch_class_key").ok().flatten(),
        })));
    }

    // upserts signed in user using account_id
    pub async fn save_signed_in_user(
        &self,
        account_id: &str,
        spotify_id: &str,
        display_name: &str,
    ) -> Result<(), DBError> {
        sqlx::query(
            "INSERT INTO users (user_id, spotify_id, display_name) VALUES ($1, $2, $3) \
                ON CONFLICT(user_id) DO UPDATE SET \
                spotify_id = excluded.spotify_id, display_name = excluded.display_name",
        )
        .bind(account_id)
        .bind(spotify_id)
        .bind(display_name)
        .execute(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError)?;

        sqlx::query("UPDATE playlists SET user_id = $1 WHERE user_id = $2")
            .bind(account_id)
            .bind(spotify_id)
            .execute(self.connection.as_ref().unwrap())
            .await
            .map_err(|_| DBError::QueryError)?;

        Ok(())
    }

    // counter must be:
    // play_count, skip_count, or replay_count
    async fn increment_count(
        &self,
        user_id: &str,
        uri: &str,
        counter: &'static str,
    ) -> Result<(), DBError> {
        let (table, uri_col) = match get_uri_type(uri) {
            UriType::Track => ("user_track_analytics", "track_uri"),
            UriType::Episode => ("user_track_episode_analytics", "episode_uri"),
            _ => return Err(DBError::InvalidURI),
        };

        sqlx::query(&format!(
            "INSERT INTO {0} (user_id, {1}, {2}, last_played) VALUES ($1, $2, 1, CURRENT_TIMESTAMP) \
                ON CONFLICT(user_id, {1}) DO UPDATE SET \
                {2} = {2} + 1, last_played = CURRENT_TIMESTAMP",
            table, uri_col, counter
        ))
        .bind(user_id)
        .bind(uri)
        .execute(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError)?;

        sqlx::query(
            "INSERT INTO plays (user_id, item_uri, kind, played_at) \
                VALUES ($1, $2, $3, CAST(strftime('%s', 'now') AS INTEGER))",
        )
        .bind(user_id)
        .bind(uri)
        .bind(counter.trim_end_matches("_count"))
        .execute(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError)?;

        Ok(())
    }

    pub async fn play_stats(&self, user_id: &str, uris: &[String]) -> Result<Vec<Value>, DBError> {
        let uri_list = serde_json::to_string(uris).map_err(|_| DBError::QueryError)?;
        let counters: Vec<(String, i64, i64, i64, Option<i64>)> = sqlx::query_as(
            "SELECT uri, play_count, skip_count, replay_count, \
                CAST(strftime('%s', last_played) AS INTEGER) FROM ( \
                SELECT track_uri AS uri, play_count, skip_count, replay_count, last_played \
                    FROM user_track_analytics WHERE user_id = $1 \
                UNION ALL \
                SELECT episode_uri AS uri, play_count, skip_count, replay_count, last_played \
                    FROM user_track_episode_analytics WHERE user_id = $1) \
                WHERE uri IN (SELECT value FROM json_each($2))",
        )
        .bind(user_id)
        .bind(&uri_list)
        .fetch_all(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError)?;

        let listens: Vec<(String, i64)> = sqlx::query_as(
            "SELECT item_uri, played_at FROM plays \
                WHERE user_id = $1 AND kind IN ('play', 'replay') \
                AND item_uri IN (SELECT value FROM json_each($2))",
        )
        .bind(user_id)
        .bind(&uri_list)
        .fetch_all(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError)?;
        let mut listens_by_uri: HashMap<String, Vec<i64>> = HashMap::new();
        for (uri, played_at) in listens {
            listens_by_uri.entry(uri).or_default().push(played_at);
        }

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| DBError::QueryError)?
            .as_secs() as i64;
        return Ok(counters
            .into_iter()
            .map(|(uri, plays, skips, replays, last_played)| {
                let logged = listens_by_uri.get(&uri).map(Vec::as_slice).unwrap_or(&[]);
                let recency = recency(plays + replays, last_played, logged, now);
                json!({"uri": uri, "play_count": plays, "skip_count": skips,
                    "replay_count": replays, "recency": recency})
            })
            .collect());
    }

    pub async fn check_item_in_db(&self, uri: &str) -> Result<bool, DBError> {
        let table_name = match get_uri_type(uri) {
            UriType::Track => "tracks",
            UriType::Episode => "episodes",
            UriType::Album => "albums",
            UriType::Artist => "artists",
            UriType::Playlist => "playlists",
            UriType::Show => "shows",
            _ => {
                return Err(DBError::InvalidURI);
            }
        };

        let res = sqlx::query(&format!(
            "SELECT COUNT(1) as count FROM {} WHERE uri = $1",
            table_name
        ))
        .bind(uri)
        .fetch_one(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError)?;

        let count: i64 = res.try_get("count").unwrap_or(0);
        return Ok(count > 0);
    }

    pub async fn update_track_information(&self, _uri: &str) -> Result<(), DBError> {
        // TODO implement
        return Ok(());
    }

    pub async fn update_item_information_if_needed(
        &self,
        uri: &str,
        force_update: bool,
    ) -> Result<(), DBError> {
        if force_update || !self.check_item_in_db(uri).await? {
            // get whether item is track or episode in match
            match get_uri_type(uri) {
                UriType::Track => {
                    // fetch track information from Spotify API and update DB
                }
                UriType::Episode => {
                    // fetch episode information from Spotify API and update DB
                }
                UriType::Album => {
                    // fetch album information from Spotify API and update DB
                }
                UriType::Artist => {
                    // fetch artist information from Spotify API and update DB
                }
                UriType::Playlist => {
                    // fetch playlist information from Spotify API and update DB
                }
                UriType::Show => {
                    // fetch show information from Spotify API and update DB
                }
                _ => {
                    return Err(DBError::InvalidURI);
                }
            }
        }

        // TODO implement
        return Ok(());
    }

    pub async fn update_now_playing(
        &self,
        user_id: &str,
        uri: &str,
        position: i64,
    ) -> Result<(), DBError> {
        // last seen item/position for this user, none on first poll
        let prev: Option<(String, i64)> =
            sqlx::query_as("SELECT item_uri, position FROM play_history WHERE user_id = $1")
                .bind(user_id)
                .fetch_optional(self.connection.as_ref().unwrap())
                .await
                .map_err(|_| DBError::QueryError)?;

        sqlx::query(
            "INSERT INTO play_history (user_id, item_uri, position, updated_at) \
                VALUES ($1, $2, $3, CURRENT_TIMESTAMP) \
                ON CONFLICT(user_id) DO UPDATE SET \
                item_uri = excluded.item_uri, position = excluded.position, \
                updated_at = excluded.updated_at",
        )
        .bind(user_id)
        .bind(uri)
        .bind(position)
        .execute(self.connection.as_ref().unwrap())
        .await
        .map_err(|_| DBError::QueryError)?;

        match prev {
            // same item jumped back near the start: replayed
            Some((prev_uri, prev_pos))
                if prev_uri == uri && position < REPLAY_MAX_MS && position < prev_pos =>
            {
                self.increment_count(user_id, uri, "replay_count").await?;
            }

            // moved on to another item: left early is a skip, else a play
            Some((prev_uri, prev_pos)) if prev_uri != uri => {
                let counter = if prev_pos < SKIP_MAX_MS {
                    "skip_count"
                } else {
                    "play_count"
                };
                self.increment_count(user_id, &prev_uri, counter).await?;
            }
            _ => {}
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn setup_adds_missing_tables_to_existing_db() {
        let path = std::env::temp_dir().join(format!("spt_setup_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let url = path.to_str().unwrap().to_string();

        let mut db = DBManager::new(url.clone(), 0);
        db.setup().await.unwrap();
        let pool = db.connection.as_ref().unwrap();
        sqlx::query("DROP TABLE cached_auth_tokens")
            .execute(pool)
            .await
            .unwrap();
        pool.close().await;

        let mut db = DBManager::new(url.clone(), 0);
        db.setup().await.unwrap();
        db.setup().await.unwrap();
        db.save_cached_auth_tokens("app", None, None, "refresh", 0)
            .await
            .unwrap();
        let cached = db.load_cached_auth_tokens("app").await.unwrap();
        assert_eq!(cached, Some((None, None, "refresh".to_string())));

        db.connection.as_ref().unwrap().close().await;
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn setup_adds_spotify_id_to_old_users_table() {
        let path = std::env::temp_dir().join(format!("spt_users_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let url = path.to_str().unwrap().to_string();

        // users table as created by the schema before spotify_id existed
        let opts = SqliteConnectOptions::from_str(&url)
            .unwrap()
            .create_if_missing(true);
        let pool = SqlitePool::connect_with(opts).await.unwrap();
        sqlx::query("CREATE TABLE users (user_id TEXT PRIMARY KEY, display_name TEXT NOT NULL)")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        let mut db = DBManager::new(url, 0);
        db.setup().await.unwrap();
        db.setup().await.unwrap();
        db.save_signed_in_user("acc", "sid", "Me").await.unwrap();

        db.connection.as_ref().unwrap().close().await;
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn playlist_item_copy() {
        let path = std::env::temp_dir().join(format!("spt_copy_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut db = DBManager::new(path.to_str().unwrap().to_string(), 0);
        db.setup().await.unwrap();
        let uri = "spotify:playlist:p";
        let entry = |u: &str| Entry {
            uri: u.to_string(),
            added_at: Some("t".to_string()),
        };

        assert!(db.save_playlist_items(uri, &[], "s1").await.is_err());
        let playlist = serde_json::json!({
            "uri": uri, "name": "P", "public": false, "collaborative": false,
            "snapshot_id": "s", "owner": {"id": "sid", "display_name": "Me"}
        });
        db.cache_item_from_api(uri, &playlist).await.unwrap();
        assert_eq!(db.get_playlist_items(uri).await.unwrap(), None);

        let items = [
            entry("spotify:track:a"),
            entry("spotify:track:b"),
            entry("spotify:track:a"),
        ];
        db.save_playlist_items(uri, &items, "s1").await.unwrap();
        assert_eq!(db.get_playlist_items(uri).await.unwrap().unwrap(), items);
        db.save_playlist_items(uri, &items[1..], "s2")
            .await
            .unwrap();
        assert_eq!(
            db.get_playlist_items(uri).await.unwrap().unwrap(),
            &items[1..]
        );

        db.cache_item_from_api(uri, &playlist).await.unwrap();
        assert_eq!(db.get_playlist_items(uri).await.unwrap().unwrap().len(), 2);

        assert!(!db.has_pending_changes(uri).await.unwrap());
        sqlx::query(
            "INSERT INTO playlist_transactions (playlist_uri, op, created_at) VALUES ($1, 'add', 0)",
        )
        .bind(uri)
        .execute(db.connection.as_ref().unwrap())
        .await
        .unwrap();
        assert!(db.has_pending_changes(uri).await.unwrap());

        db.delete_playlist(uri).await.unwrap();
        assert_eq!(db.get_playlist_items(uri).await.unwrap(), None);
        assert!(db.get_playlist(uri).await.unwrap().is_none());

        db.connection.as_ref().unwrap().close().await;
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn local_playlist_changes() {
        use crate::server::db::transaction_manager::{Change, LocalState, TransactionManager};
        let path = std::env::temp_dir().join(format!("spt_local_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut db = DBManager::new(path.to_str().unwrap().to_string(), 0);
        db.setup().await.unwrap();
        db.save_signed_in_user("acc", "sid", "Me").await.unwrap();
        let manager = TransactionManager::new(&db);
        let (a, b) = ("spotify:track:a".to_string(), "spotify:track:b".to_string());
        let uris = |items: Vec<Entry>| items.into_iter().map(|e| e.uri).collect::<Vec<_>>();
        async fn ops(db: &DBManager, uri: &str) -> Vec<String> {
            let pending = db.pending_transactions(uri).await.unwrap();
            return pending.into_iter().map(|t| t.op).collect();
        }

        let local = manager
            .create("acc", "Mix", false, &[a.clone(), b.clone()], "t")
            .await
            .unwrap();
        assert!(local.starts_with("spt:playlist:"));
        let cached = db.get_playlist(&local).await.unwrap().unwrap();
        assert_eq!(
            (cached["name"].clone(), cached["owner"]["id"].clone()),
            ("Mix".into(), "sid".into())
        );
        let copy = db.get_playlist_items(&local).await.unwrap().unwrap();
        let n = manager
            .change(&local, copy, &Change::Add(vec![a.clone()]), "t")
            .await
            .unwrap();
        assert_eq!(n, 1);
        let copy = db.get_playlist_items(&local).await.unwrap().unwrap();
        assert_eq!(uris(copy.clone()), [a.clone(), b.clone(), a.clone()]);
        assert_eq!(manager.state(&local).await.unwrap(), LocalState::Items);
        assert_eq!(ops(&db, &local).await, ["create", "add"]);
        let payload = &db.pending_transactions(&local).await.unwrap()[0].payload;
        assert_eq!(payload["name"], "Mix");

        manager
            .change(&local, copy, &Change::Delete, "t")
            .await
            .unwrap();
        assert!(db.get_playlist(&local).await.unwrap().is_none());
        assert_eq!(
            manager.state(&local).await.unwrap(),
            LocalState::UnknownLocal
        );
        let next = manager.create("acc", "Mix", false, &[], "t").await.unwrap();
        assert_ne!(next, local);

        let uri = "spotify:playlist:p";
        let playlist = serde_json::json!({
            "uri": uri, "name": "P", "public": false, "collaborative": false,
            "snapshot_id": "s", "owner": {"id": "sid", "display_name": "Me"}
        });
        db.cache_item_from_api(uri, &playlist).await.unwrap();
        let base = [Entry {
            uri: a.clone(),
            added_at: None,
        }];
        assert!(manager
            .change(uri, base.to_vec(), &Change::Dedupe, "t")
            .await
            .is_err()); // no copy yet: the route copies spotify's items first
        db.save_playlist_items(uri, &base, "s1").await.unwrap();
        assert_eq!(manager.state(uri).await.unwrap(), LocalState::None);
        manager
            .change(uri, base.to_vec(), &Change::Remove(vec![a.clone()]), "t")
            .await
            .unwrap();
        assert_eq!(db.get_playlist_items(uri).await.unwrap(), Some(vec![]));
        let snapshot: Option<String> =
            sqlx::query_scalar("SELECT items_snapshot_id FROM playlists WHERE uri = $1")
                .bind(uri)
                .fetch_one(db.connection.as_ref().unwrap())
                .await
                .unwrap();
        assert_eq!(snapshot.as_deref(), Some("s1"));
        manager
            .change(uri, vec![], &Change::Delete, "t")
            .await
            .unwrap();
        assert_eq!(manager.state(uri).await.unwrap(), LocalState::Deleted);
        assert_eq!(ops(&db, uri).await, ["remove", "delete"]);

        db.connection.as_ref().unwrap().close().await;
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn push_side_queries() {
        use crate::server::db::transaction_manager::{Change, TransactionManager};
        let path = std::env::temp_dir().join(format!("spt_push_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut db = DBManager::new(path.to_str().unwrap().to_string(), 0);
        db.setup().await.unwrap();
        db.save_signed_in_user("acc", "sid", "Me").await.unwrap();
        let manager = TransactionManager::new(&db);
        let a = "spotify:track:a".to_string();

        // local playlist with create + dedupe, adopted as spotify:playlist:new
        let local = manager
            .create("acc", "Mix", false, &[a.clone(), a.clone()], "t")
            .await
            .unwrap();
        let copy = db.get_playlist_items(&local).await.unwrap().unwrap();
        manager
            .change(&local, copy, &Change::Dedupe, "t")
            .await
            .unwrap();
        assert_eq!(
            db.pending_playlists().await.unwrap(),
            std::slice::from_ref(&local)
        );
        let new = "spotify:playlist:new";
        let created = serde_json::json!({
            "uri": new, "name": "Mix", "public": false, "collaborative": false,
            "snapshot_id": "s0", "owner": {"id": "sid", "display_name": "Me"}
        });
        db.cache_item_from_api(new, &created).await.unwrap();
        db.adopt_local_playlist(&local, new, "s0").await.unwrap();

        assert!(db.get_playlist(&local).await.unwrap().is_none());
        assert_eq!(db.alias_target(&local).await.unwrap().as_deref(), Some(new));
        assert_eq!(db.items_base(new).await.unwrap().as_deref(), Some("s0"));
        assert_eq!(db.get_playlist_items(new).await.unwrap().unwrap().len(), 1);
        let pending = db.pending_transactions(new).await.unwrap();
        let changes: Vec<_> = pending.iter().map(Change::from_transaction).collect();
        assert_eq!(
            changes,
            [
                Some(Change::Add(vec![a.clone(), a.clone()])),
                Some(Change::Dedupe)
            ]
        );
        // a second adopt finds no create row
        assert!(db.adopt_local_playlist(&local, new, "s0").await.is_err());

        db.mark_pushed(pending[0].id).await.unwrap();
        assert_eq!(db.pending_transactions(new).await.unwrap().len(), 1);
        db.discard_pending(new).await.unwrap();
        assert!(db.pending_playlists().await.unwrap().is_empty());
        assert_eq!(db.get_playlist_items(new).await.unwrap(), None);
        // re-caching (e.g. a lookup) keeps the alias
        db.cache_item_from_api(new, &created).await.unwrap();
        assert_eq!(db.alias_target(&local).await.unwrap().as_deref(), Some(new));

        db.connection.as_ref().unwrap().close().await;
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn signed_in_user_owns_own_playlists() {
        let path = std::env::temp_dir().join(format!("spt_owner_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut db = DBManager::new(path.to_str().unwrap().to_string(), 0);
        db.setup().await.unwrap();

        let playlist = |uri: &str| {
            serde_json::json!({
                "uri": uri, "name": "P", "public": true, "collaborative": false, "snapshot_id": "s",
                "owner": {"id": "sid", "display_name": "Me"}
            })
        };
        let owner = |uri: &str| {
            sqlx::query_scalar::<_, String>("SELECT user_id FROM playlists WHERE uri = $1")
                .bind(uri.to_string())
                .fetch_one(db.connection.as_ref().unwrap())
        };

        // cached before sign-in: placeholder owner, then moved to the account row on sign-in
        db.cache_playlist_from_api(&playlist("spotify:playlist:p1"))
            .await
            .unwrap();
        assert_eq!(owner("spotify:playlist:p1").await.unwrap(), "sid");
        db.save_signed_in_user("acc", "sid", "Me").await.unwrap();
        assert_eq!(owner("spotify:playlist:p1").await.unwrap(), "acc");

        // cached after sign-in: uses the account row directly
        db.cache_playlist_from_api(&playlist("spotify:playlist:p2"))
            .await
            .unwrap();
        assert_eq!(owner("spotify:playlist:p2").await.unwrap(), "acc");

        db.connection.as_ref().unwrap().close().await;
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn recency_decays_and_fills_unlogged_plays() {
        let day = 24 * 3600;
        let now = 100 * day;
        assert_eq!(recency(0, None, &[], now), 0.0);
        assert!((recency(1, None, &[now], now) - 1.0).abs() < 1e-9);
        // one half-life old
        assert!((recency(1, None, &[now - 30 * day], now) - 0.5).abs() < 1e-9);
        // 3 plays before the log, last_played today, nothing logged
        assert!((recency(3, Some(now), &[], now) - 3.0).abs() < 1e-9);
        // 2 unlogged plays take the weight of the oldest logged one
        let r = recency(4, Some(now), &[now, now - 30 * day], now);
        assert!((r - (1.0 + 0.5 + 2.0 * 0.5)).abs() < 1e-9);
        // fewer counted than logged, no negative part
        assert!((recency(0, None, &[now], now) - 1.0).abs() < 1e-9);
    }

    #[tokio::test]
    async fn now_playing_counts_play_skip_replay() {
        let path = std::env::temp_dir().join(format!("spt_np_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut db = DBManager::new(path.to_str().unwrap().to_string(), 0);
        db.setup().await.unwrap();
        db.save_signed_in_user("acc", "sid", "Me").await.unwrap();

        // a currently-playing item
        for uri in ["spotify:track:t1", "spotify:track:t2"] {
            let track = serde_json::json!({
                "uri": uri, "name": "T", "track_number": 1, "disc_number": 1,
                "duration_ms": 200000, "explicit": false,
                "album": {"uri": "spotify:album:a", "name": "A", "album_type": "album",
                          "release_date": "2020-01-01"},
                "artists": [{"uri": "spotify:artist:r", "name": "R"}]
            });
            db.cache_item_from_api(uri, &track).await.unwrap();
        }

        let polls = [
            ("spotify:track:t1", 0), // first poll: nothing to count
            ("spotify:track:t1", 40000),
            ("spotify:track:t2", 1000), // t1 left after 30s: play
            ("spotify:track:t2", 20000),
            ("spotify:track:t2", 2000), // t2 back near the start: replay
            ("spotify:track:t2", 2000), // paused: nothing
            ("spotify:track:t1", 0),    // t2 left before 30s: skip
        ];
        for (uri, pos) in polls {
            db.update_now_playing("acc", uri, pos).await.unwrap();
        }

        let counts = |uri: &'static str| {
            sqlx::query_as::<_, (i64, i64, i64)>(
                "SELECT play_count, skip_count, replay_count FROM user_track_analytics \
                    WHERE user_id = 'acc' AND track_uri = $1",
            )
            .bind(uri)
            .fetch_one(db.connection.as_ref().unwrap())
        };
        assert_eq!(counts("spotify:track:t1").await.unwrap(), (1, 0, 0));
        assert_eq!(counts("spotify:track:t2").await.unwrap(), (0, 1, 1));

        let kinds: Vec<(String, String)> =
            sqlx::query_as("SELECT item_uri, kind FROM plays WHERE user_id = 'acc' ORDER BY id")
                .fetch_all(db.connection.as_ref().unwrap())
                .await
                .unwrap();
        let kinds: Vec<(&str, &str)> = kinds.iter().map(|(u, k)| (&u[14..], k.as_str())).collect();
        assert_eq!(kinds, [("t1", "play"), ("t2", "replay"), ("t2", "skip")]);

        // just logged listens weigh ~1, skips don't count, unknown uris are left out
        let uris = ["t1", "t2", "t3"].map(|id| format!("spotify:track:{}", id));
        let stats = db.play_stats("acc", &uris).await.unwrap();
        assert_eq!(stats.len(), 2);
        for s in &stats {
            assert!((s["recency"].as_f64().unwrap() - 1.0).abs() < 0.01, "{}", s);
        }
        assert!(db.play_stats("other", &uris).await.unwrap().is_empty());

        db.connection.as_ref().unwrap().close().await;
        let _ = std::fs::remove_file(&path);
    }

    // every field the cache returns must equal the live response's field/type
    fn assert_subset(cached: &serde_json::Value, live: &serde_json::Value, path: &str) {
        match (cached, live) {
            (serde_json::Value::Object(c), serde_json::Value::Object(l)) => {
                for (k, v) in c {
                    assert!(l.contains_key(k), "{}.{} not in live response", path, k);
                    assert_subset(v, &l[k], &format!("{}.{}", path, k));
                }
            }
            (serde_json::Value::Array(c), serde_json::Value::Array(l)) => {
                assert_eq!(c.len(), l.len(), "{} length", path);
                for (i, (c, l)) in c.iter().zip(l).enumerate() {
                    assert_subset(c, l, &format!("{}[{}]", path, i));
                }
            }
            _ => assert_eq!(cached, live, "{}", path),
        }
    }

    #[tokio::test]
    async fn cached_items_match_spotify_shape() {
        let path = std::env::temp_dir().join(format!("spt_shape_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut db = DBManager::new(path.to_str().unwrap().to_string(), 0);
        db.setup().await.unwrap();

        let artist = |id: &str| {
            serde_json::json!({"type": "artist", "uri": format!("spotify:artist:{}", id),
                "id": id, "name": id.to_uppercase(), "href": "x"})
        };
        let mut track = serde_json::json!({
            "type": "track", "uri": "spotify:track:t", "id": "t", "name": "Song",
            "track_number": 3, "disc_number": 1, "duration_ms": 200000, "explicit": true,
            "popularity": 50, "is_local": false,
            "album": {"type": "album", "uri": "spotify:album:a", "id": "a", "name": "Album",
                      "album_type": "single", "release_date": "2020-01-01", "total_tracks": 1},
            "artists": [artist("main"), artist("feat")]
        });
        db.cache_item_from_api("spotify:track:t", &track)
            .await
            .unwrap();
        let cached = db.get_track("spotify:track:t").await.unwrap().unwrap();
        assert_subset(&cached, &track, "track");
        assert_eq!(cached["artists"][0]["name"], "MAIN");

        // recaching updates the row
        track["name"] = "Song (Remastered)".into();
        db.cache_item_from_api("spotify:track:t", &track)
            .await
            .unwrap();
        let cached = db.get_track("spotify:track:t").await.unwrap().unwrap();
        assert_subset(&cached, &track, "track");

        let episode = serde_json::json!({
            "type": "episode", "uri": "spotify:episode:e", "id": "e", "name": "Ep",
            "release_date": "2021-02-03", "description": "D", "duration_ms": 3600000,
            "explicit": false,
            "show": {"type": "show", "uri": "spotify:show:s", "id": "s", "name": "Show",
                     "publisher": "Pub", "description": "SD"}
        });
        db.cache_item_from_api("spotify:episode:e", &episode)
            .await
            .unwrap();
        let cached = db.get_episode("spotify:episode:e").await.unwrap().unwrap();
        assert_subset(&cached, &episode, "episode");

        // signed-in user: spotify returns the spotify id, not our account_id
        db.save_signed_in_user("acc", "sid", "Me").await.unwrap();
        let playlist = serde_json::json!({
            "type": "playlist", "uri": "spotify:playlist:p", "id": "p", "name": "P",
            "description": null, "public": false, "collaborative": false, "snapshot_id": "s",
            "owner": {"type": "user", "uri": "spotify:user:sid", "id": "sid", "display_name": "Me"}
        });
        db.cache_item_from_api("spotify:playlist:p", &playlist)
            .await
            .unwrap();
        let cached = db
            .get_playlist("spotify:playlist:p")
            .await
            .unwrap()
            .unwrap();
        assert_subset(&cached, &playlist, "playlist");

        db.connection.as_ref().unwrap().close().await;
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn model_user_analytics_queries_use_real_tables() {
        use crate::models::episode::Episode;
        use crate::models::track::Track;

        let path = std::env::temp_dir().join(format!("spt_ua_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut db = DBManager::new(path.to_str().unwrap().to_string(), 0);
        db.setup().await.unwrap();
        db.save_signed_in_user("acc", "sid", "Me").await.unwrap();
        let pool = db.connection.clone().unwrap();

        let ua = serde_json::json!({"user_id": "acc", "play_count": 2, "skip_count": 1,
            "replay_count": 0, "last_played": null});
        let counts = |sql: &'static str| {
            sqlx::query_as::<_, (i64, i64, i64)>(sql)
                .fetch_optional(db.connection.as_ref().unwrap())
        };

        let track_json = serde_json::json!({
            "uri": "spotify:track:t", "name": "T", "track_number": 1, "disc_number": 1,
            "duration_ms": 1000, "explicit": false, "artists": [],
            "album": {"uri": "spotify:album:a", "name": "A", "album_type": "album",
                      "release_date": "2020-01-01"}
        });
        db.cache_item_from_api("spotify:track:t", &track_json)
            .await
            .unwrap();
        let mut track = Track::from_api_record(
            serde_json::json!({"uri": "spotify:track:t", "name": "T",
                "album_uri": "spotify:album:a", "track_number": 1, "disc_number": 1,
                "duration_ms": 1000, "explicit": false}),
            Some(ua.clone()),
        )
        .unwrap();
        let track_sql = "SELECT play_count, skip_count, replay_count FROM user_track_analytics \
            WHERE user_id = 'acc' AND track_uri = 'spotify:track:t'";

        let insert = track.generate_user_analytics_insert_query("acc").unwrap();
        insert.execute(&pool).await.unwrap();
        db.increment_count("acc", "spotify:track:t", "skip_count")
            .await
            .unwrap();
        assert_eq!(counts(track_sql).await.unwrap(), Some((2, 2, 0)));

        track.user_analytics.as_mut().unwrap().play_count = 5;
        let update = track.generate_user_analytics_update_query("acc").unwrap();
        update.execute(&pool).await.unwrap();
        assert_eq!(counts(track_sql).await.unwrap(), Some((5, 1, 0)));

        let delete = track.generate_user_analytics_delete_query("acc");
        delete.execute(&pool).await.unwrap();
        assert_eq!(counts(track_sql).await.unwrap(), None);

        let episode_json = serde_json::json!({
            "uri": "spotify:episode:e", "name": "E", "release_date": "2021-01-01",
            "duration_ms": 1000, "explicit": false,
            "show": {"uri": "spotify:show:s", "name": "S", "publisher": "P"}
        });
        db.cache_item_from_api("spotify:episode:e", &episode_json)
            .await
            .unwrap();
        let episode = Episode::from_api_record(
            serde_json::json!({"uri": "spotify:episode:e", "name": "E",
                "show_uri": "spotify:show:s", "episode_number": 0,
                "release_date": "2021-01-01", "duration_ms": 1000, "explicit": false}),
            Some(ua),
        )
        .unwrap();
        let episode_sql = "SELECT play_count, skip_count, replay_count \
            FROM user_track_episode_analytics \
            WHERE user_id = 'acc' AND episode_uri = 'spotify:episode:e'";

        let insert = episode.generate_user_analytics_insert_query("acc").unwrap();
        insert.execute(&pool).await.unwrap();
        assert_eq!(counts(episode_sql).await.unwrap(), Some((2, 1, 0)));
        let delete = episode.generate_user_analytics_delete_query("acc");
        delete.execute(&pool).await.unwrap();
        assert_eq!(counts(episode_sql).await.unwrap(), None);

        pool.close().await;
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn audio_features_saved_and_kept_on_recache() {
        let path = std::env::temp_dir().join(format!("spt_af_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut db = DBManager::new(path.to_str().unwrap().to_string(), 0);
        db.setup().await.unwrap();

        let track = serde_json::json!({
            "uri": "spotify:track:t", "name": "T", "track_number": 1, "disc_number": 1,
            "duration_ms": 1000, "explicit": false, "artists": [],
            "album": {"uri": "spotify:album:a", "name": "A", "album_type": "album",
                      "release_date": "2020-01-01"}
        });
        db.cache_item_from_api("spotify:track:t", &track)
            .await
            .unwrap();
        assert_eq!(
            db.get_audio_features("spotify:track:t").await.unwrap(),
            None
        );

        let features = |key: i64| {
            serde_json::json!({"acousticness": 0.1, "danceability": 0.2, "energy": 0.3,
                "instrumentalness": 0.0, "key": key, "liveness": 0.4, "loudness": -5.5,
                "mode": 1, "speechiness": 0.05, "tempo": 120.5, "valence": 0.6})
        };
        let stored = || {
            sqlx::query_as::<_, (Option<f64>, Option<f64>, Option<i64>)>(
                "SELECT tempo, loudness, pitch_class_key FROM tracks WHERE uri = 'spotify:track:t'",
            )
            .fetch_one(db.connection.as_ref().unwrap())
        };

        db.save_audio_features("spotify:track:t", &features(9))
            .await
            .unwrap();
        assert_eq!(stored().await.unwrap(), (Some(120.5), Some(-5.5), Some(9)));
        let read = db
            .get_audio_features("spotify:track:t")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (read["tempo"].clone(), read["key"].clone()),
            (120.5.into(), 9.into())
        );
        assert_eq!(
            db.get_audio_features("spotify:track:x").await.unwrap(),
            None
        );

        // re-caching the track updates metadata only, keep features
        db.cache_item_from_api("spotify:track:t", &track)
            .await
            .unwrap();
        assert_eq!(stored().await.unwrap(), (Some(120.5), Some(-5.5), Some(9)));

        // -1 is "no key detected"
        db.save_audio_features("spotify:track:t", &features(-1))
            .await
            .unwrap();
        assert_eq!(stored().await.unwrap(), (Some(120.5), Some(-5.5), None));

        db.connection.as_ref().unwrap().close().await;
        let _ = std::fs::remove_file(&path);
    }
}
