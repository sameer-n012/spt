// What the window calls a step.
import { playlists } from "./playlists.svelte";
import type { Step } from "./steps";

const TITLES = {
  filter: "Filter",
  sort: "Sort",
  shuffle: "Shuffle",
  closest: "Similar to",
  head: "Keep first",
  tail: "Keep last",
  unique: "Remove repeats",
  other: "Command",
} as const;

export function titleOf({ control }: Step): string {
  if (control.kind === "list") return playlists.nameOf(control.item);
  if (control.kind === "search") return `Search: ${control.text}`;
  return TITLES[control.kind];
}

export function capitalized(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}
