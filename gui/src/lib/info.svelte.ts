// The item in the info panel. From there, the user can go on to its artists or its album, and back.
import { getInfo, toCommandError, type Info } from "./api";

interface Item {
  uri: string;
  name: string;
}

class InfoPanel {
  /** The last one is shown. Empty if the panel is closed. */
  #items = $state.raw<Item[]>([]);
  /** Null while it loads, or after an error. */
  facts = $state.raw<Info | null>(null);
  error = $state("");

  item = $derived(this.#items.at(-1) ?? null);
  hasBack = $derived(this.#items.length > 1);

  open(uri: string, name: string): void {
    this.#show([{ uri, name }]);
  }

  /** Opens an item that is named in the shown one. */
  follow(uri: string, name: string): void {
    this.#show([...this.#items, { uri, name }]);
  }

  back(): void {
    this.#show(this.#items.slice(0, -1));
  }

  close(): void {
    this.#show([]);
  }

  retry(): void {
    this.#show(this.#items);
  }

  #show(items: Item[]): void {
    this.#items = [...items];
    this.facts = null;
    this.error = "";
    void this.#load(this.#items);
  }

  async #load(items: Item[]): Promise<void> {
    const item = items.at(-1);
    if (!item) return;
    // an answer is only for the list that it was asked for
    try {
      const facts = await getInfo(item.uri);
      if (items === this.#items) this.facts = facts;
    } catch (e) {
      if (items === this.#items) this.error = toCommandError(e).message;
    }
  }
}

export const info = new InfoPanel();
