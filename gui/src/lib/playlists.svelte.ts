// The user's playlists.
import { getPlaylists, toCommandError, type Playlist } from "./api";

class Playlists {
  list = $state.raw<Playlist[]>([]);
  loading = $state(true);
  error = $state("");

  /** After an error, the playlists that were already there stay. */
  async load(): Promise<void> {
    this.loading = true;
    this.error = "";
    try {
      this.list = await getPlaylists();
    } catch (e) {
      this.error = toCommandError(e).message;
    } finally {
      this.loading = false;
    }
  }

  /** The ones that the user can add tracks to. */
  editable = $derived(this.list.filter((p) => p.kind !== "followed"));

  /** The name for a uri. Anything else is already a name. */
  nameOf(item: string): string {
    return this.list.find((p) => p.uri === item)?.name ?? item;
  }
}

export const playlists = new Playlists();
