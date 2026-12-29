// The commands in src-tauri/src/commands.rs.
import { invoke } from "@tauri-apps/api/core";
import type { Theme } from "./colors";
import type { Step } from "./steps";

export interface Settings {
  serverUrl: string;
  theme: string;
  threads: boolean;
}

export interface CommandError {
  kind: "serverDown" | "settings" | "theme" | "request";
  message: string;
}

export interface StoredTheme {
  /** File name in themes/, null for a built-in theme. */
  file: string | null;
  theme: Theme;
}

export interface ThemeList {
  themes: StoredTheme[];
  errors: { file: string; message: string }[];
}

export interface Playlist {
  uri: string;
  name: string;
  kind: "own" | "followed" | "local";
  count: number | null;
}

export interface Row {
  uri: string;
  name: string;
  by: string | null;
  durationMs: number | null;
  /** Null also if no step needed the audio features, see getFeatures. */
  tempo: number | null;
  energy: number | null;
}

/** Each track once, and the tracks of each step as positions in that list. */
export interface PipelineResult {
  tracks: Row[];
  steps: number[][];
  /** Why the step after the last one in `steps` failed. */
  error: string | null;
}

export interface Features {
  tempo: number | null;
  energy: number | null;
}

export interface Device {
  /** Null if it can't be picked from here. */
  id: string | null;
  name: string;
  /** Null if it can't be set from here. */
  volume: number | null;
}

/** All: the playlist, album or list that plays. One: the current track. */
export type Repeat = "off" | "all" | "one";

export interface Player {
  /** Null for ads. */
  item: Row | null;
  isPlaying: boolean;
  /** Spotify's own shuffle. It changes the order of what plays. */
  shuffle: boolean;
  repeat: Repeat;
  progressMs: number;
  device: Device | null;
}

export type PlayerAction =
  | { kind: "play" | "pause" | "next" | "previous" }
  | { kind: "seek"; ms: number }
  | { kind: "volume"; level: number }
  | { kind: "shuffle"; on: boolean }
  | { kind: "repeat"; mode: Repeat }
  | { kind: "device"; id: string };

/** A playlist with changes that are only in spt. */
export interface Pending {
  uri: string;
  name: string;
  /** Oldest first, such as "Add 3 tracks". */
  changes: string[];
}

export interface Pushed {
  /** The playlist's uri now. A playlist that was only in spt gets a new one. */
  uri: string;
  deleted: boolean;
  /** The playlist had also changed on Spotify. */
  merged: boolean;
  /** Why it stopped, null if everything is sent. */
  conflict: string | null;
  pushed: number;
  total: number;
}

/** Everything that is known about one item. */
export interface Info {
  /** Such as "track" or "playlist". */
  kind: string;
  /** With a uri, a part is the name of another item. */
  fields: { label: string; parts: { text: string; uri: string | null }[] }[];
}

export function getSettings(): Promise<Settings> {
  return invoke("get_settings");
}

/** Connects and, if the server answers, saves the address. */
export function connect(serverUrl: string): Promise<Settings> {
  return invoke("connect", { serverUrl });
}

export function listThemes(): Promise<ThemeList> {
  return invoke("list_themes");
}

/** Saves the choice for the next start. */
export function chooseTheme(name: string): Promise<void> {
  return invoke("choose_theme", { name });
}

/** Saves for the next start whether the thread view is shown. */
export function showThreads(shown: boolean): Promise<void> {
  return invoke("show_threads", { shown });
}

/** Replaces the user theme in `file`, or makes a new one if it is null. */
export function saveTheme(file: string | null, theme: Theme): Promise<StoredTheme> {
  return invoke("save_theme", { file, theme });
}

export function deleteTheme(file: string): Promise<void> {
  return invoke("delete_theme", { file });
}

export function getPlaylists(): Promise<Playlist[]> {
  return invoke("playlists");
}

/** The steps of a command. Runs nothing. */
export function parseCommand(command: string): Promise<Step[]> {
  return invoke("parse_command", { command });
}

/**
 * The tracks after each step. Never changes anything on Spotify.
 * Null if a newer request came in.
 */
export function preview(command: string): Promise<PipelineResult | null> {
  return invoke("preview", { command });
}

/** By uri. Tracks without audio features are left out. */
export function getFeatures(uris: string[]): Promise<Record<string, Features>> {
  return invoke("audio_features", { uris });
}

export function getInfo(uri: string): Promise<Info> {
  return invoke("item_info", { uri });
}

/** Null if there is no active device. */
export function getPlayer(): Promise<Player | null> {
  return invoke("player");
}

export function getDevices(): Promise<Device[]> {
  return invoke("player_devices");
}

export function getUpNext(): Promise<Row[]> {
  return invoke("up_next");
}

/** The last played one first. */
export function getRecent(): Promise<Row[]> {
  return invoke("recently_played");
}

export function playerAction(action: PlayerAction): Promise<void> {
  return invoke("player_action", { action });
}

/** Plays these tracks from uris[first] on. */
export function playTracks(uris: string[], first: number): Promise<void> {
  return invoke("play_tracks", { uris, first });
}

export function queueTracks(uris: string[]): Promise<void> {
  return invoke("queue_tracks", { uris });
}

/** With `local`, the playlist is only in spt until its changes are pushed. */
export function savePlaylist(
  name: string,
  uris: string[],
  isPublic: boolean,
  local: boolean,
): Promise<void> {
  return invoke("save_playlist", { name, uris, public: isPublic, local });
}

/** With `local`, the change is only in spt until it is pushed. */
export function addToPlaylist(playlist: string, uris: string[], local: boolean): Promise<void> {
  return invoke("add_to_playlist", { playlist, uris, local });
}

/** The next preview asks for everything again. */
export function forgetTracks(): Promise<void> {
  return invoke("forget_tracks");
}

export function getPending(): Promise<Pending[]> {
  return invoke("pending_changes");
}

export function pushChanges(uri: string): Promise<Pushed> {
  return invoke("push_changes", { uri });
}

export function discardChanges(uri: string): Promise<void> {
  return invoke("discard_changes", { uri });
}

/** A rejected command gives a CommandError. Anything else is a bug: show its text. */
export function toCommandError(error: unknown): CommandError {
  if (typeof error === "object" && error !== null && "kind" in error && "message" in error) {
    return error as CommandError;
  }
  return { kind: "request", message: String(error) };
}
