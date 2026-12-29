// Playlist changes that are only in spt so far.
import {
  addToPlaylist,
  discardChanges,
  getPending,
  pushChanges,
  toCommandError,
  type Pending,
  type Playlist,
  type Pushed,
  type Row,
} from "./api";
import { pipeline } from "./pipeline.svelte";
import { playlists } from "./playlists.svelte";

export function pushText(name: string, result: Pushed): string {
  if (result.conflict) {
    const done = result.pushed > 0 ? ` ${result.pushed} of ${result.total} changes arrived.` : "";
    return `${name} was not sent completely: ${result.conflict}.${done} The rest is still here`;
  }
  if (result.deleted) return `${name} is deleted on Spotify`;
  return `${name} is up to date on Spotify${
    result.merged ? ". It had also changed there, and both changes are in it now" : ""
  }`;
}

class Changes {
  list = $state.raw<Pending[]>([]);
  busy = $state(false);
  message = $state("");
  error = $state("");

  async load(): Promise<void> {
    try {
      this.list = await getPending();
    } catch (e) {
      this.error = toCommandError(e).message;
    }
  }

  push({ uri, name }: Pending): Promise<void> {
    return this.#do(uri, async () => {
      const result = await pushChanges(uri);
      const text = pushText(name, result);
      if (result.conflict) this.error = text;
      else this.message = text;
      return result.deleted ? null : result.uri;
    });
  }

  discard({ uri, name }: Pending): Promise<void> {
    return this.#do(uri, async () => {
      await discardChanges(uri);
      this.message = `The changes to ${name} are discarded`;
      return uri.startsWith("spt:") ? null : uri;
    });
  }

  /**
   * Adds a track to the end of a playlist. A playlist that has changes only in spt gets this one
   * there too, because Spotify's list can't change before they are sent. Gives what happened.
   */
  async add(playlist: Playlist, row: Row): Promise<string> {
    const local = playlist.kind === "local" || this.list.some((p) => p.uri === playlist.uri);
    await addToPlaylist(playlist.uri, [row.uri], local);
    void playlists.load();
    if (local) void this.load();
    this.#update(playlist.uri, playlist.uri);
    return `Added ${row.name} to ${playlist.name}${local ? ", only in spt for now" : ""}`;
  }

  /** `action` gives the uri of the playlist afterwards, null if it is gone. */
  async #do(uri: string, action: () => Promise<string | null>): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    this.message = this.error = "";
    try {
      const after = await action();
      this.#update(uri, after);
    } catch (e) {
      this.error = toCommandError(e).message;
    }
    // also after an error: a part of the changes can be done
    const error = this.error;
    await Promise.all([this.load(), playlists.load()]);
    this.error ||= error;
    this.busy = false;
  }

  /** If the playlist is open, shows it as it is now. */
  #update(uri: string, after: string | null): void {
    const source = pipeline.steps[0]?.control;
    if (source?.kind !== "list" || source.item !== uri) return;
    if (after === uri) void pipeline.run();
    else if (after) pipeline.open({ kind: "list", item: after });
    else pipeline.close();
  }
}

export const changes = new Changes();
