// Tempo and energy of tracks. They load after the tracks, because most commands don't need them.
import { SvelteMap } from "svelte/reactivity";
import { getFeatures, toCommandError, type Features, type Row } from "./api";

const BATCH = 100;
const NONE: Features = { tempo: null, energy: null };

class FeatureStore {
  /** By uri, for tracks whose row has none. */
  #found = new SvelteMap<string, Features>();

  /** Undefined while they load. */
  of(row: Row): Features | undefined {
    return row.tempo !== null || row.energy !== null ? row : this.#found.get(row.uri);
  }

  /** Loads what is missing, in this order, until `wanted` is false. */
  async load(rows: readonly Row[], wanted: () => boolean = () => true): Promise<void> {
    const missing = rows
      .filter((r) => r.uri.startsWith("spotify:track:") && !this.of(r))
      .map((r) => r.uri);
    const uris = [...new Set(missing)];
    for (let i = 0; i < uris.length && wanted(); i += BATCH) {
      const batch = uris.slice(i, i + BATCH);
      try {
        const found = await getFeatures(batch);
        for (const uri of batch) this.#found.set(uri, found[uri] ?? NONE);
      } catch (e) {
        // the window works without them, and the next load asks again
        console.warn("Can't load audio features:", toCommandError(e).message);
        return;
      }
    }
  }
}

export const features = new FeatureStore();
