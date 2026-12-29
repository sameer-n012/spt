// The themes, which one is chosen, and the one that is being edited.
import {
  chooseTheme,
  deleteTheme,
  listThemes,
  saveTheme,
  toCommandError,
  type StoredTheme,
  type ThemeList,
} from "./api";
import { cssVariables, type Theme } from "./colors";

const DEFAULT = "Fjord";

class Themes {
  list = $state<StoredTheme[]>([]);
  badFiles = $state<ThemeList["errors"]>([]);
  chosen = $state(DEFAULT);
  /** The theme in the editor. Its file is null for a new theme. */
  draft = $state<StoredTheme | null>(null);
  error = $state("");

  /** Undefined if the chosen theme's file is gone or not valid. */
  current = $derived(this.list.find((t) => t.theme.name === this.chosen));
  /** What the window shows. Undefined only before the first load. */
  shown = $derived<Theme | undefined>(
    this.draft?.theme ?? (this.current ?? this.list.find((t) => t.theme.name === DEFAULT))?.theme,
  );

  /** Reads the theme files again, so that hand-written ones show up. */
  async load(): Promise<void> {
    await this.#try(async () => {
      const { themes, errors } = await listThemes();
      this.list = themes;
      this.badFiles = errors;
    });
  }

  async choose(name: string): Promise<void> {
    this.chosen = name;
    await this.#try(() => chooseTheme(name));
  }

  /** Starts a new theme with the colors of the shown one. */
  copy(): void {
    if (this.shown) {
      this.draft = { file: null, theme: { ...this.shown, name: this.#freeName() } };
    }
  }

  edit(): void {
    if (this.current?.file) {
      this.draft = { file: this.current.file, theme: { ...this.current.theme } };
    }
  }

  cancel(): void {
    this.draft = null;
    this.error = "";
  }

  async save(): Promise<void> {
    const draft = $state.snapshot(this.draft);
    if (!draft) return;
    await this.#try(async () => {
      const saved = await saveTheme(draft.file, draft.theme);
      await this.load();
      await this.choose(saved.theme.name);
      this.draft = null;
    });
  }

  async remove(file: string): Promise<void> {
    await this.#try(async () => {
      await deleteTheme(file);
      await this.choose(DEFAULT);
      await this.load();
    });
  }

  #freeName(): string {
    const taken = new Set(this.list.map((t) => t.theme.name.toLowerCase()));
    let name = "My theme";
    for (let n = 2; taken.has(name.toLowerCase()); n++) name = `My theme ${n}`;
    return name;
  }

  async #try(action: () => Promise<void>): Promise<void> {
    this.error = "";
    try {
      await action();
    } catch (e) {
      this.error = toCommandError(e).message;
    }
  }
}

export const themes = new Themes();

/** Sets the colors of the page. */
export function paint(theme: Theme): void {
  for (const [name, value] of Object.entries(cssVariables(theme))) {
    document.documentElement.style.setProperty(name, value);
  }
}
