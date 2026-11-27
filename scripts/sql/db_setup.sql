-- user_id is the spotify account_id for signed-in users, or the spotify user id for
-- playlist owners that never signed in. spotify_id is only set for signed-in users.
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
    local_uri TEXT, -- spt:playlist:<n> this playlist was pushed from, or NULL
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

CREATE TABLE IF NOT EXISTS playlist_items (
    playlist_uri TEXT NOT NULL,
    position INTEGER NOT NULL,
    item_uri TEXT NOT NULL,
    added_at TEXT, -- spotify timestamp, e.g. 2026-11-22T08:00:00Z
    PRIMARY KEY (playlist_uri, position), -- same item can be in playlist multiple times
    FOREIGN KEY (playlist_uri) REFERENCES playlists (uri)
);

CREATE TABLE IF NOT EXISTS playlist_transactions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    playlist_uri TEXT NOT NULL,
    op TEXT NOT NULL,
    payload TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL, -- unix seconds
    pushed_at INTEGER -- unix seconds
);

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

-- only keeps the last seen item for playback resume
CREATE TABLE IF NOT EXISTS play_history (
    user_id TEXT PRIMARY KEY,
    item_uri TEXT NOT NULL,
    updated_at TIMESTAMP NOT NULL,
    position INTEGER NOT NULL, -- position in ms
    FOREIGN KEY (user_id) REFERENCES users (user_id)
);

CREATE TABLE IF NOT EXISTS plays (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id TEXT NOT NULL,
    item_uri TEXT NOT NULL,
    kind TEXT NOT NULL, -- play, skip or replay
    played_at INTEGER NOT NULL, -- unix seconds
    FOREIGN KEY (user_id) REFERENCES users (user_id)
);

CREATE INDEX IF NOT EXISTS plays_user_item ON plays (user_id, item_uri);

CREATE TABLE IF NOT EXISTS cached_auth_tokens (
    spotify_client_id TEXT PRIMARY KEY,
    access_token TEXT,
    access_token_expiry INTEGER, -- unix timestamp (seconds), null if unknown/expired
    refresh_token TEXT NOT NULL,
    updated_at INTEGER NOT NULL -- unix timestamp (seconds)
);
