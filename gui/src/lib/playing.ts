// Which rows of a list are the playing track.
import type { Row } from "./api";

type Track = Pick<Row, "uri" | "name" | "by">;

const firstArtist = (row: Track): string => row.by?.split(", ")[0] ?? "";

/**
 * Spotify can play another release of a track, which has another uri. So if no row has the uri,
 * the rows with the same name and first artist are the playing ones.
 */
export function playingIn(rows: readonly Track[], playing: Track | null): (row: Track) => boolean {
  if (!playing) return () => false;
  if (rows.some((r) => r.uri === playing.uri)) return (row) => row.uri === playing.uri;
  return (row) => row.name === playing.name && firstArtist(row) === firstArtist(playing);
}
