// The sort and filter keys of the command line (src/client/core/keys.rs), with what the step
// controls need to show them.

interface TextKey {
  name: string;
  label: string;
  type: "text" | "bool";
}

export interface NumberKey {
  name: string;
  label: string;
  type: "number";
  /** Ends of the sliders. At an end, the range is open on that side. */
  min: number;
  max: number;
  step: number;
  show: (value: number) => string;
}

export type Key = TextKey | NumberKey;

/** 3:05, or 1:02:05 from one hour. */
export function clock(ms: number): string {
  const total = Math.round(ms / 1000);
  const [h, m, s] = [Math.floor(total / 3600), Math.floor(total / 60) % 60, total % 60];
  const seconds = String(s).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${seconds}` : `${m}:${seconds}`;
}

function share(name: string, label: string): NumberKey {
  const show = (v: number): string => `${Math.round(v * 100)}%`;
  return { name, label, type: "number", min: 0, max: 1, step: 0.01, show };
}

export const KEYS: readonly Key[] = [
  { name: "name", label: "Name", type: "text" },
  { name: "artist", label: "Artist", type: "text" },
  { name: "album", label: "Album", type: "text" },
  { name: "release_date", label: "Release date", type: "text" },
  { name: "added_at", label: "Date added", type: "text" },
  {
    name: "duration_ms",
    label: "Length",
    type: "number",
    min: 0,
    max: 600_000,
    step: 5000,
    show: clock,
  },
  { name: "explicit", label: "Explicit", type: "bool" },
  {
    name: "tempo",
    label: "Tempo",
    type: "number",
    min: 40,
    max: 220,
    step: 1,
    show: (v) => `${Math.round(v)} bpm`,
  },
  share("energy", "Energy"),
  share("danceability", "Danceability"),
  share("valence", "Happiness"),
  share("acousticness", "Acoustic"),
  share("instrumentalness", "Instrumental"),
  share("liveness", "Live"),
  {
    name: "loudness",
    label: "Loudness",
    type: "number",
    min: -40,
    max: 0,
    step: 1,
    show: (v) => `${Math.round(v)} dB`,
  },
  share("speechiness", "Spoken words"),
  share("similarity", "Similarity"),
];

export function findKey(name: string): Key | undefined {
  return KEYS.find((k) => k.name === name);
}

/** Both ends of a range like 90..120, ..120, 90.. or 120. Null is an open end. */
export function parseRange(value: string): [number | null, number | null] {
  const end = (text: string): number | null =>
    text === "" || Number.isNaN(Number(text)) ? null : Number(text);
  const at = value.indexOf("..");
  if (at < 0) return [end(value), end(value)];
  return [end(value.slice(0, at)), end(value.slice(at + 2))];
}

/** The range for two slider positions. */
export function printRange(key: NumberKey, low: number, high: number): string {
  const [from, to] = [Math.min(low, high), Math.max(low, high)];
  const start = from <= key.min ? "" : String(from);
  const end = to >= key.max ? "" : String(to);
  // a range can't be open on both sides
  return start === "" && end === "" ? `${key.min}..` : `${start}..${end}`;
}

export function describeRange(key: NumberKey, value: string): string {
  const [low, high] = parseRange(value);
  if (low !== null && high !== null) {
    if (low === high) return key.show(low);
    return `${key.show(low).replace(/ bpm$/, "")} to ${key.show(high)}`;
  }
  if (high !== null) return `Up to ${key.show(high)}`;
  if (low === null || low <= key.min) return "Any";
  return `${key.show(low)} or more`;
}

/** The value of a new filter condition: it lets through every track that has the key. */
export function anyValue(key: Key): string {
  if (key.type === "number") return `${key.min}..`;
  return key.type === "bool" ? "false" : "";
}
