// The steps of a pipeline. Rust (src-tauri/src/steps.rs) parses the command text into these,
// printControl is the way back.

export interface Condition {
  key: string;
  value: string;
}

export type Control =
  | { kind: "list"; item: string }
  | { kind: "search"; text: string }
  | { kind: "filter"; conditions: Condition[] }
  | { kind: "sort"; by: string; desc: boolean }
  | { kind: "shuffle"; by: string }
  | { kind: "closest"; to: string; skipMissing: boolean }
  | { kind: "head"; n: number }
  | { kind: "tail"; n: number }
  | { kind: "unique" };

export interface Step {
  text: string;
  /** "other" is a command that only its text can show. */
  control: Control | { kind: "other" };
  /** Saves or plays something, so the preview skips it. */
  skipped: boolean;
}

/** Tracks per search. Spotify gives 10 per request. */
const SEARCH_RESULTS = 30;
const OPERATORS = ["then", "or", "cat", "and", "minus"];

/** The command syntax has no way to write a double quote inside a text. */
export function withoutQuotes(text: string): string {
  return text.replaceAll('"', "");
}

function quote(text: string): string {
  const plain = /^[A-Za-z0-9_:.]+$/.test(text) && !OPERATORS.includes(text);
  return plain ? text : `"${withoutQuotes(text)}"`;
}

function printValue({ key, value }: Condition): string {
  // ranges can start with a minus sign, which needs no quotes before a digit
  return `--${key} ${/^-?[\d.]+$/.test(value) || /^-?[\d.]*\.\.-?[\d.]*$/.test(value) ? value : quote(value)}`;
}

export function printControl(control: Control): string {
  switch (control.kind) {
    case "list":
      return `list ${quote(control.item)}`;
    case "search":
      return `search ${quote(control.text)} --type track -n ${SEARCH_RESULTS}`;
    case "filter":
      return `filter ${control.conditions.map(printValue).join(" ")}`;
    case "sort":
      return `sort --by ${control.by}${control.desc ? " --desc" : ""}`;
    case "shuffle":
      return `shuffle --by ${control.by}`;
    case "closest":
      return `closest ${quote(control.to)}${control.skipMissing ? " --skip-missing" : ""}`;
    case "head":
    case "tail":
      return `${control.kind} -n ${control.n}`;
    case "unique":
      return "unique";
  }
}

export function stepOf(control: Control): Step {
  return { text: printControl(control), control, skipped: false };
}

export function printSteps(steps: readonly Step[]): string {
  return steps.map((s) => s.text).join(" > ");
}

/** The list with the step at `from` moved to `to`. */
export function moved(steps: readonly Step[], from: number, to: number): Step[] {
  const result = [...steps];
  result.splice(to, 0, ...result.splice(from, 1));
  return result;
}
