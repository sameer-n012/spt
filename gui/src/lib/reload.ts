import { changes } from "./changes.svelte";
import { pipeline } from "./pipeline.svelte";
import { playlists } from "./playlists.svelte";

/** Gets the playlists, their local changes and the shown tracks again. */
export function reload(): void {
  void playlists.load();
  void changes.load();
  void pipeline.reload();
}
