-- user_id is the spotify account_id for signed-in users, or the spotify user id for
-- playlist owners that never signed in. spotify_id is only set for signed-in users.
-- (db_manager.rs setup() adds spotify_id + its unique index to older DB files)
CREATE TABLE IF NOT EXISTS users (
    user_id TEXT PRIMARY KEY,
    spotify_id TEXT,
    display_name TEXT NOT NULL,
    refresh_token TEXT,
    refresh_token_expiry TIMESTAMP,
    password_hash TEXT, -- hashed password, can be null
    salt TEXT
);

CREATE TABLE IF NOT EXISTS albums (
    uri TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    type TEXT NOT NULL,
    release_date TEXT NOT NULL -- date in YYYY-MM-DD format
);

CREATE TABLE IF NOT EXISTS shows (
    uri TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    publisher TEXT NOT NULL,
    description TEXT
);

CREATE TABLE IF NOT EXISTS artists (uri TEXT PRIMARY KEY, name TEXT NOT NULL);

CREATE TABLE IF NOT EXISTS playlists (
    uri TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    name TEXT NOT NULL,
    description TEXT,
    public BOOLEAN NOT NULL DEFAULT TRUE,
    collaborative BOOLEAN NOT NULL DEFAULT FALSE,
    snapshot_id TEXT NOT NULL,
    items_snapshot_id TEXT, -- snapshot of the rows in playlist_items, NULL = no copy
    local_uri TEXT, -- spt:playlist:<n> this playlist was pushed from (an alias), or NULL
    FOREIGN KEY (user_id) REFERENCES users (user_id)
);

CREATE TABLE IF NOT EXISTS tracks (
    uri TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    album_uri TEXT NOT NULL,
    track_number INTEGER NOT NULL,
    disc_number INTEGER NOT NULL,
    duration_ms INTEGER NOT NULL,
    explicit BOOLEAN NOT NULL DEFAULT FALSE,
    popularity INTEGER, -- score from 0 to 1000
    acousticness REAL,
    danceability REAL,
    energy REAL,
    instrumentalness REAL,
    liveness REAL,
    loudness REAL,
    speechiness REAL,
    tempo REAL,
    valence REAL,
    time_signature INTEGER, -- ranges from 3 to 7?
    pitch_class_key INTEGER, -- 0-11
    FOREIGN KEY (album_uri) REFERENCES albums (uri)
);

CREATE TABLE IF NOT EXISTS track_artists (
    track_uri TEXT NOT NULL,
    artist_uri TEXT NOT NULL,
    PRIMARY KEY (track_uri, artist_uri),
    FOREIGN KEY (track_uri) REFERENCES tracks (uri),
    FOREIGN KEY (artist_uri) REFERENCES artists (uri)
);

CREATE TABLE IF NOT EXISTS episodes (
    uri TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    show_uri TEXT NOT NULL,
    episode_number INTEGER NOT NULL,
    release_date DATE NOT NULL, -- date in YYYY-MM-DD format
    description TEXT,
    duration_ms INTEGER NOT NULL,
    explicit BOOLEAN NOT NULL DEFAULT FALSE,
    FOREIGN KEY (show_uri) REFERENCES shows (uri)
);

-- DB copy of a playlist's items, in order (position 0..n-1). The same item can be in a
-- playlist more than once, so the key is the position, not the item.
-- item_uri is a track or episode uri (no foreign key: either table).
-- playlists.items_snapshot_id tells which spotify snapshot these rows show.
CREATE TABLE IF NOT EXISTS playlist_items (
    playlist_uri TEXT NOT NULL,
    position INTEGER NOT NULL,
    item_uri TEXT NOT NULL,
    added_at TEXT, -- spotify timestamp, e.g. 2026-11-22T08:00:00Z
    PRIMARY KEY (playlist_uri, position),
    FOREIGN KEY (playlist_uri) REFERENCES playlists (uri)
);

-- Playlist changes made with --local, in order. pushed_at is NULL until the change is pushed
-- to spotify. op is create/add/remove/dedupe/delete, payload is JSON.
CREATE TABLE IF NOT EXISTS playlist_transactions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    playlist_uri TEXT NOT NULL,
    op TEXT NOT NULL,
    payload TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL, -- unix seconds
    pushed_at INTEGER -- unix seconds
);

-- Per-user play/skip/replay counters for tracks. Table name matches what
-- db_manager.rs's increment_play_count/increment_skip_count/increment_replay_count/
-- update_now_playing actually query at runtime.
CREATE TABLE IF NOT EXISTS user_track_analytics (
    user_id TEXT NOT NULL,
    track_uri TEXT NOT NULL,
    play_count INTEGER DEFAULT 0,
    skip_count INTEGER DEFAULT 0,
    replay_count INTEGER DEFAULT 0,
    last_played TIMESTAMP,
    PRIMARY KEY (user_id, track_uri),
    FOREIGN KEY (user_id) REFERENCES users (user_id),
    FOREIGN KEY (track_uri) REFERENCES tracks (uri)
);

-- Same as user_track_analytics, but for episodes. Kept as a separate table
-- (rather than nullable track_uri/episode_uri columns on one table) so the
-- primary key can stay a simple (user_id, episode_uri) pair.
CREATE TABLE IF NOT EXISTS user_track_episode_analytics (
    user_id TEXT NOT NULL,
    episode_uri TEXT NOT NULL,
    play_count INTEGER DEFAULT 0,
    skip_count INTEGER DEFAULT 0,
    replay_count INTEGER DEFAULT 0,
    last_played TIMESTAMP,
    PRIMARY KEY (user_id, episode_uri),
    FOREIGN KEY (user_id) REFERENCES users (user_id),
    FOREIGN KEY (episode_uri) REFERENCES episodes (uri)
);

-- Tracks only the current/last-known playback position per user. db_manager.rs's
-- update_now_playing does `INSERT ... ON CONFLICT(user_id) DO UPDATE`, which requires
-- a unique constraint on user_id alone, so this is a single latest-position row per
-- user rather than a full history log.
CREATE TABLE IF NOT EXISTS play_history (
    user_id TEXT PRIMARY KEY,
    item_uri TEXT NOT NULL,
    updated_at TIMESTAMP NOT NULL,
    position INTEGER NOT NULL, -- position in ms
    FOREIGN KEY (user_id) REFERENCES users (user_id)
);

-- Caches the Spotify OAuth tokens obtained for a given Spotify app (client_id) so a
-- local dev/test server restart can resume from the stored refresh_token instead of
-- re-running the browser-based authorization flow. Keyed by the Spotify application's
-- client_id (from SPT_SPOTIFY_API_CLIENT_ID), not by a Spotify user id, since this proxy
-- never fetches /me and only handles one authorized account per app registration.
CREATE TABLE IF NOT EXISTS cached_auth_tokens (
    spotify_client_id TEXT PRIMARY KEY,
    access_token TEXT,
    access_token_expiry INTEGER, -- unix timestamp (seconds), null if unknown/expired
    refresh_token TEXT NOT NULL,
    updated_at INTEGER NOT NULL -- unix timestamp (seconds)
);
