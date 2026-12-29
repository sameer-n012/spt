// The pipeline: its text, its steps, and the tracks it gives. The text is the source of truth:
// a control changes its step's text, and typed text is parsed into steps.
import {
  forgetTracks,
  parseCommand,
  preview,
  toCommandError,
  type PipelineResult,
  type Row,
} from "./api";
import { features } from "./features.svelte";
import { moved, printSteps, stepOf, type Control, type Step } from "./steps";

/** Wait for a slider to rest before the pipeline runs. */
const PAUSE_MS = 150;

class Pipeline {
  text = $state("");
  steps = $state.raw<Step[]>([]);
  /** Why the text can't be parsed. The steps are then those of the last good text. */
  textError = $state("");
  result = $state.raw<PipelineResult | null>(null);
  loading = $state(false);
  /** Why the whole pipeline failed. If one step failed, result.error is set. */
  error = $state("");

  #ranText = $state("");
  #timer: ReturnType<typeof setTimeout> | undefined;
  #newestRun = 0;
  #newestParse = 0;

  /** True if the result is that of the text. */
  current = $derived(this.text === this.#ranText && !this.loading);
  /** The tracks after the last step that worked. */
  rows = $derived.by<Row[]>(() => {
    const { tracks = [], steps = [] } = this.result ?? {};
    return (steps.at(-1) ?? []).flatMap((i) => tracks[i] ?? []);
  });

  /** Changes the source and keeps the other steps. */
  open(source: Control): void {
    this.#change([stepOf(source), ...this.steps.slice(1)], 0);
  }

  /** Back to the empty window. */
  close(): void {
    this.#change([], 0);
  }

  /** Gets the tracks from Spotify again. */
  async reload(): Promise<void> {
    await forgetTracks();
    if (this.steps.length > 0 && !this.textError) await this.run();
  }

  set(index: number, control: Control): void {
    this.#change(
      this.steps.map((s, i) => (i === index ? stepOf(control) : s)),
      PAUSE_MS,
    );
  }

  add(control: Control): void {
    this.#change([...this.steps, stepOf(control)], 0);
  }

  remove(index: number): void {
    this.#change(
      this.steps.filter((_, i) => i !== index),
      0,
    );
  }

  move(from: number, to: number): void {
    this.#change(moved(this.steps, from, to), 0);
  }

  /** Shows the steps of the typed text. run() then runs it. */
  async type(text: string): Promise<void> {
    clearTimeout(this.#timer);
    this.text = text;
    const request = ++this.#newestParse;
    try {
      const steps = text.trim() ? await parseCommand(text) : [];
      if (request !== this.#newestParse) return;
      this.steps = steps;
      this.textError = "";
    } catch (e) {
      if (request === this.#newestParse) this.textError = toCommandError(e).message;
    }
  }

  async run(): Promise<void> {
    clearTimeout(this.#timer);
    const text = this.text;
    const request = ++this.#newestRun;
    if (!text.trim()) {
      this.result = null;
      this.error = "";
      this.loading = false;
      this.#ranText = text;
      return;
    }
    this.loading = true;
    this.error = "";
    try {
      const result = await preview(text);
      if (request !== this.#newestRun || !result) return;
      this.result = result;
      // the tracks that are left first, then the dropped ones for the thread view
      void features.load([...this.rows, ...result.tracks], () => request === this.#newestRun);
    } catch (e) {
      if (request !== this.#newestRun) return;
      this.result = null;
      this.error = toCommandError(e).message;
    } finally {
      if (request === this.#newestRun) {
        this.loading = false;
        this.#ranText = text;
      }
    }
  }

  #change(steps: Step[], pause: number): void {
    this.#newestParse++; // an older parse must not undo this
    this.steps = steps;
    this.text = printSteps(steps);
    this.textError = "";
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => void this.run(), pause);
  }
}

export const pipeline = new Pipeline();
