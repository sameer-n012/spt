// What is playing. It is asked for in intervals, the progress in between is computed here.
import {
  getDevices,
  getPlayer,
  getRecent,
  getUpNext,
  playerAction,
  toCommandError,
  type Device,
  type Player,
  type PlayerAction,
  type Repeat,
  type Row,
} from "./api";
import { features } from "./features.svelte";

const PLAYING_MS = 5_000;
const IDLE_MS = 15_000;
/** Spotify needs a moment until its answer shows a change. */
const AFTER_ACTION_MS = [600, 2_000];
const TICK_MS = 250;
/** Keys move a slider in many small steps: only the last one is sent. */
const REST_MS = 250;

const NEXT_REPEAT: Record<Repeat, Repeat> = { off: "all", all: "one", one: "off" };

export type Tab = "next" | "recent";
type Timer = ReturnType<typeof setTimeout>;

class PlayerState {
  /** Null if there is no active device. */
  now = $state.raw<Player | null>(null);
  /** False until the first answer. */
  known = $state(false);
  devices = $state.raw<Device[]>([]);
  tab = $state<Tab>("next");
  /** The tracks of each tab. Null until they are loaded, only the open tab loads. */
  lists = $state.raw<Record<Tab, Row[] | null>>({ next: null, recent: null });
  /** Why the open tab could not load. */
  listError = $state("");
  error = $state("");
  /** Where the sliders are while the user moves them, null if they rest. */
  seekTo = $state<number | null>(null);
  volumeTo = $state<number | null>(null);

  #visible = false;
  #clock = $state(0);
  #askedAt = $state(0);
  #timers: Timer[] = [];
  #ticker: ReturnType<typeof setInterval> | undefined;
  #seekTimer: Timer | undefined;
  #volumeTimer: Timer | undefined;
  /** Answers to requests from before the newest one or the newest action are old. */
  #newest = 0;
  /** The tab and the track that the list was loaded for, "" to load it again, and how often. */
  #listOf = "";
  #loads = 0;

  duration = $derived(this.now?.item?.durationMs ?? 0);
  progress = $derived.by(() => {
    if (this.seekTo !== null) return this.seekTo;
    if (!this.now) return 0;
    const passed = this.now.isPlaying ? Math.max(0, this.#clock - this.#askedAt) : 0;
    return Math.min(this.now.progressMs + passed, this.duration || Infinity);
  });
  volume = $derived(this.volumeTo ?? this.now?.device?.volume ?? null);

  /** Nothing is asked for while the window is hidden. */
  show(visible: boolean): void {
    if (visible === this.#visible) return;
    this.#visible = visible;
    this.#stopTimers();
    if (visible) void this.refresh();
    else this.#newest++;
  }

  async refresh(): Promise<void> {
    const request = ++this.#newest;
    this.#stopTimers();
    try {
      const now = await getPlayer();
      if (request !== this.#newest) return;
      this.#set(now);
      this.error = "";
      if (!now) void this.loadDevices();
      void this.#loadList();
    } catch (e) {
      if (request !== this.#newest) return;
      this.error = toCommandError(e).message;
    }
    this.#schedule();
  }

  async loadDevices(): Promise<void> {
    try {
      this.devices = await getDevices();
    } catch (e) {
      this.error = toCommandError(e).message;
    }
  }

  toggle(): Promise<void> {
    const play = !this.now?.isPlaying;
    return this.#act({ kind: play ? "play" : "pause" }, (now) => ({ ...now, isPlaying: play }));
  }

  skip(kind: "next" | "previous"): Promise<void> {
    return this.#act({ kind });
  }

  toggleShuffle(): Promise<void> {
    const on = !this.now?.shuffle;
    return this.#act({ kind: "shuffle", on }, (now) => ({ ...now, shuffle: on }));
  }

  /** Off, all, one, and off again. */
  cycleRepeat(): Promise<void> {
    const mode = NEXT_REPEAT[this.now?.repeat ?? "off"];
    return this.#act({ kind: "repeat", mode }, (now) => ({ ...now, repeat: mode }));
  }

  open(tab: Tab): void {
    this.tab = tab;
    this.listError = "";
    void this.#loadList();
  }

  /** The user moves the slider. Nothing is sent until seek(). */
  dragSeek(ms: number): void {
    clearTimeout(this.#seekTimer);
    this.seekTo = ms;
  }

  seek(ms: number): void {
    this.dragSeek(ms);
    this.#seekTimer = setTimeout(() => {
      void this.#act({ kind: "seek", ms }, (now) => ({ ...now, progressMs: ms }));
      this.seekTo = null;
    }, REST_MS);
  }

  dragVolume(level: number): void {
    clearTimeout(this.#volumeTimer);
    this.volumeTo = level;
  }

  setVolume(level: number): void {
    this.dragVolume(level);
    this.#volumeTimer = setTimeout(() => {
      void this.#act({ kind: "volume", level }, (now) =>
        now.device ? { ...now, device: { ...now.device, volume: level } } : now,
      );
      this.volumeTo = null;
    }, REST_MS);
  }

  /** Something else changed what is playing or the queue. */
  changed(): void {
    this.#newest++;
    this.#checkSoon();
  }

  async pick(device: Device): Promise<void> {
    if (device.id) {
      await this.#act({ kind: "device", id: device.id }, (now) => ({ ...now, device }));
    }
  }

  /** `change` shows the result before Spotify confirms it. */
  async #act(action: PlayerAction, change?: (now: Player) => Player): Promise<void> {
    const request = ++this.#newest;
    this.#stopTimers();
    if (this.now) this.#set(change ? change(this.#nowWithProgress(this.now)) : this.now, !change);
    let error = "";
    try {
      await playerAction(action);
    } catch (e) {
      error = toCommandError(e).message;
    }
    if (request !== this.#newest || !this.#visible) return;
    if (error) {
      // what was shown was wrong. ask now, and keep the reason on the screen
      await this.refresh();
      this.error = error;
      return;
    }
    this.error = "";
    this.#checkSoon();
  }

  #checkSoon(): void {
    this.#stopTimers();
    if (!this.#visible) return;
    this.#timers = AFTER_ACTION_MS.map((ms) => setTimeout(() => void this.#check(), ms));
    this.#tick();
  }

  /** Like refresh(), but does not stop the checks that are still planned. */
  async #check(): Promise<void> {
    this.#listOf = ""; // the queue can be another one, also with the same track
    const planned = this.#timers;
    const last = planned.length <= 1;
    if (last) return this.refresh();
    const request = this.#newest;
    this.#timers = planned.slice(1);
    try {
      const now = await getPlayer();
      if (request !== this.#newest) return;
      this.#set(now);
      void this.#loadList();
    } catch {
      // the last check shows the error
    }
  }

  #nowWithProgress(now: Player): Player {
    return { ...now, progressMs: this.progress };
  }

  #set(now: Player | null, keepClock = false): void {
    this.now = now;
    this.known = true;
    if (!keepClock) this.#askedAt = this.#clock = Date.now();
    if (now?.item) void features.load([now.item]);
  }

  /** Loads the open list when the track changes, and once more, because Spotify is late. */
  async #loadList(): Promise<void> {
    const tab = this.tab;
    const uri = this.now?.item?.uri ?? "";
    const key = `${tab} ${uri}`;
    if (key !== this.#listOf) {
      this.#listOf = key;
      this.#loads = 2;
    }
    if (this.#loads === 0) return;
    this.#loads--;
    try {
      const load = tab === "next" ? getUpNext : getRecent;
      // without a track there is no queue, but there are played tracks
      const rows = tab === "next" && !uri ? [] : await load();
      if (key !== this.#listOf) return;
      this.lists = { ...this.lists, [tab]: rows };
      this.listError = "";
    } catch (e) {
      // the next answer about the player asks again
      if (key !== this.#listOf) return;
      this.#listOf = "";
      this.listError = toCommandError(e).message;
    }
  }

  #schedule(): void {
    if (!this.#visible) return;
    let wait = this.now?.isPlaying ? PLAYING_MS : IDLE_MS;
    // the next track starts before the next question
    if (this.now?.isPlaying && this.duration > 0) {
      wait = Math.min(wait, Math.max(500, this.duration - this.progress + 500));
    }
    this.#timers = [setTimeout(() => void this.refresh(), wait)];
    this.#tick();
  }

  #tick(): void {
    clearInterval(this.#ticker);
    if (!this.now?.isPlaying) return;
    this.#ticker = setInterval(() => (this.#clock = Date.now()), TICK_MS);
  }

  #stopTimers(): void {
    this.#timers.forEach(clearTimeout);
    this.#timers = [];
    clearInterval(this.#ticker);
  }
}

export { PlayerState };
export const player = new PlayerState();
