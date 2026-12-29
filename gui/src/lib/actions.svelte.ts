// The buttons that do something with the tracks: play, queue, save. They use the tracks that are
// shown and never run the command again, so a shuffled list keeps its order.
import { playTracks, queueTracks, savePlaylist, toCommandError, type Row } from "./api";
import { changes } from "./changes.svelte";
import { player } from "./player.svelte";
import { playlists } from "./playlists.svelte";

/** The queue takes one request per track, and Spotify can't take tracks out of it again. */
export const MAX_QUEUE = 100;
const MESSAGE_MS = 8_000;

/** Why these rows can't be played or saved, "" if they can. */
export function problemWith(rows: readonly Row[]): string {
  if (rows.length === 0) return "There are no tracks";
  return rows.every((r) => /^spotify:(track|episode):/.test(r.uri))
    ? ""
    : "Only tracks and episodes work here. Add “> list” to the command to open playlists and albums";
}

export function tracks(count: number): string {
  return `${count} ${count === 1 ? "track" : "tracks"}`;
}

class Actions {
  busy = $state(false);
  message = $state("");
  error = $state("");
  #timer: ReturnType<typeof setTimeout> | undefined;

  /** Plays the rows from this one on. */
  play(rows: readonly Row[], first = 0): Promise<boolean> {
    return this.#do(rows, async (uris) => {
      await playTracks(uris, first);
      player.changed();
      return `Playing ${rows[first]?.name ?? tracks(uris.length)}`;
    });
  }

  queue(rows: readonly Row[]): Promise<boolean> {
    return this.#do(rows, async (uris) => {
      if (uris.length > MAX_QUEUE) {
        throw new Error(`The queue takes up to ${MAX_QUEUE} tracks at a time. Play them instead`);
      }
      try {
        await queueTracks(uris);
      } finally {
        player.changed(); // some can be in the queue even after an error
      }
      return `Added ${tracks(uris.length)} to the queue`;
    });
  }

  save(rows: readonly Row[], name: string, isPublic: boolean, local: boolean): Promise<boolean> {
    return this.#do(rows, async (uris) => {
      await savePlaylist(name, uris, isPublic, local);
      void playlists.load();
      if (local) void changes.load();
      return `Saved ${tracks(uris.length)} as ${name}${local ? ", only in spt for now" : ""}`;
    });
  }

  /** Shown for a while next to the buttons. */
  say(message: string): void {
    clearTimeout(this.#timer);
    this.error = "";
    this.message = message;
    this.#timer = setTimeout(() => (this.message = ""), MESSAGE_MS);
  }

  /** False if it failed. The error stays until the next action. */
  async #do(rows: readonly Row[], action: (uris: string[]) => Promise<string>): Promise<boolean> {
    if (this.busy) return false;
    this.busy = true;
    this.message = this.error = "";
    try {
      const problem = problemWith(rows);
      if (problem) throw new Error(problem);
      this.say(await action(rows.map((r) => r.uri)));
      return true;
    } catch (e) {
      this.error = e instanceof Error ? e.message : toCommandError(e).message;
      return false;
    } finally {
      this.busy = false;
    }
  }
}

export const actions = new Actions();
