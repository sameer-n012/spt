import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import * as api from "./api";
import type { Player, Row } from "./api";
import { coilOf, COIL_SIZE } from "./coil";
import { contrast, onPlayerColor, type Theme } from "./colors";
import { PlayerState } from "./player.svelte";
import { playingIn } from "./playing";
import builtin from "../../src-tauri/src/builtin_themes.json";

vi.mock("./api", async (original) => ({
  ...(await original<typeof api>()),
  getPlayer: vi.fn(),
  getDevices: vi.fn(),
  getUpNext: vi.fn(),
  getRecent: vi.fn(),
  getFeatures: vi.fn(),
  playerAction: vi.fn(),
}));

const row = (uri: string, name = "A", by = "X"): Row => ({
  uri,
  name,
  by,
  durationMs: 200_000,
  tempo: null,
  energy: null,
});
const playing: Player = {
  item: row("spotify:track:a"),
  isPlaying: true,
  shuffle: false,
  repeat: "off",
  progressMs: 10_000,
  device: { id: "d", name: "Phone", volume: 40 },
};
const asked = vi.mocked(api.getPlayer);
const sent = vi.mocked(api.playerAction);
const wait = (ms: number): Promise<unknown> => vi.advanceTimersByTimeAsync(ms);

beforeEach(() => {
  vi.useFakeTimers();
  asked.mockResolvedValue(playing);
  sent.mockResolvedValue();
  vi.mocked(api.getDevices).mockResolvedValue([{ id: "d", name: "Phone", volume: 40 }]);
  vi.mocked(api.getUpNext).mockResolvedValue([row("spotify:track:b")]);
  vi.mocked(api.getRecent).mockResolvedValue([row("spotify:track:old")]);
  vi.mocked(api.getFeatures).mockResolvedValue({});
});
afterEach(() => {
  vi.useRealTimers();
  vi.resetAllMocks();
});

describe("asking for the player", () => {
  it("is every 5 s while playing, and not while hidden", async () => {
    const player = new PlayerState();
    player.show(true);
    await wait(0);
    expect(asked).toHaveBeenCalledTimes(1);
    await wait(10_000);
    expect(asked).toHaveBeenCalledTimes(3);
    player.show(false);
    await wait(60_000);
    expect(asked).toHaveBeenCalledTimes(3);
    player.show(true);
    await wait(0);
    expect(asked).toHaveBeenCalledTimes(4);
    player.show(false);
  });

  it("is every 15 s while paused", async () => {
    asked.mockResolvedValue({ ...playing, isPlaying: false });
    const player = new PlayerState();
    player.show(true);
    await wait(14_900);
    expect(asked).toHaveBeenCalledTimes(1);
    await wait(200);
    expect(asked).toHaveBeenCalledTimes(2);
    player.show(false);
  });

  it("is soon after the end of the track", async () => {
    asked.mockResolvedValue({ ...playing, progressMs: 199_000 });
    const player = new PlayerState();
    player.show(true);
    await wait(1_600);
    expect(asked).toHaveBeenCalledTimes(2);
    player.show(false);
  });

  it("goes on after an error", async () => {
    asked.mockRejectedValueOnce({ kind: "request", message: "down" });
    const player = new PlayerState();
    player.show(true);
    await wait(0);
    expect(player.error).toBe("down");
    await wait(15_000);
    expect([player.error, player.now?.isPlaying]).toEqual(["", true]);
    player.show(false);
  });

  it("asks for the queue twice per track, because Spotify is late", async () => {
    const player = new PlayerState();
    player.show(true);
    await wait(15_000);
    expect(api.getUpNext).toHaveBeenCalledTimes(2);
    asked.mockResolvedValue({ ...playing, item: row("spotify:track:b") });
    await wait(15_000);
    expect(api.getUpNext).toHaveBeenCalledTimes(4);
    player.show(false);
  });

  it("asks only for the list of the open tab", async () => {
    asked.mockResolvedValue(null); // the played tracks are there without a player too
    const player = new PlayerState();
    player.show(true);
    await wait(0);
    expect([player.lists.next, player.lists.recent]).toEqual([[], null]);
    expect(api.getRecent).not.toHaveBeenCalled();
    vi.mocked(api.getRecent).mockRejectedValueOnce({ kind: "request", message: "down" });
    player.open("recent");
    await wait(0);
    expect(player.listError).toBe("down");
    await wait(15_000);
    expect([player.listError, player.lists.recent?.length]).toEqual(["", 1]);
    expect(api.getUpNext).not.toHaveBeenCalled();
    player.show(false);
  });

  it("asks for the devices if none is active", async () => {
    asked.mockResolvedValue(null);
    const player = new PlayerState();
    player.show(true);
    await wait(0);
    expect(player.known).toBe(true);
    expect(player.devices).toHaveLength(1);
    player.show(false);
  });
});

describe("actions", () => {
  it("compute the progress between two answers", async () => {
    const player = new PlayerState();
    player.show(true);
    await wait(2_000);
    expect(player.progress).toBe(12_000);
    player.show(false);
  });

  it("send a slider once, when it rests", async () => {
    const player = new PlayerState();
    player.show(true);
    await wait(0);
    for (const ms of [20_000, 30_000, 40_000]) player.dragSeek(ms);
    await wait(1_000);
    expect(sent).not.toHaveBeenCalled();
    expect(player.progress).toBe(40_000);
    for (const ms of [41_000, 42_000]) player.seek(ms);
    await wait(300);
    expect(sent.mock.calls).toEqual([[{ kind: "seek", ms: 42_000 }]]);
    for (const level of [50, 60]) player.setVolume(level);
    expect(player.volume).toBe(60);
    await wait(300);
    expect(sent).toHaveBeenLastCalledWith({ kind: "volume", level: 60 });
    expect(sent).toHaveBeenCalledTimes(2);
    player.show(false);
  });

  it("turn shuffle on and off", async () => {
    const player = new PlayerState();
    player.show(true);
    await wait(0);
    await player.toggleShuffle();
    expect(player.now?.shuffle).toBe(true);
    await player.toggleShuffle();
    expect(sent.mock.calls.map(([action]) => action)).toEqual([
      { kind: "shuffle", on: true },
      { kind: "shuffle", on: false },
    ]);
    player.show(false);
  });

  it("go through the repeat modes", async () => {
    const player = new PlayerState();
    player.show(true);
    await wait(0);
    for (const mode of ["all", "one", "off"]) {
      await player.cycleRepeat();
      expect(player.now?.repeat).toBe(mode);
      expect(sent).toHaveBeenLastCalledWith({ kind: "repeat", mode });
    }
    player.show(false);
  });

  it("show a pause at once, and ignore an older answer", async () => {
    const player = new PlayerState();
    player.show(true);
    await wait(1_000);
    let answer: (now: Player) => void = () => {};
    asked.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)));
    void player.refresh();
    void player.toggle();
    expect([player.now?.isPlaying, player.progress]).toEqual([false, 11_000]);
    answer(playing);
    await wait(100);
    expect(player.now?.isPlaying).toBe(false);
    expect(sent.mock.calls).toEqual([[{ kind: "pause" }]]);
    player.show(false);
  });

  it("ask for the queue again until Spotify shows a change", async () => {
    const player = new PlayerState();
    player.show(true);
    await wait(0);
    player.changed();
    await wait(700);
    vi.mocked(api.getUpNext).mockResolvedValue([row("spotify:track:queued")]);
    await wait(1_500);
    expect(player.lists.next?.map((r) => r.uri)).toEqual(["spotify:track:queued"]);
    player.show(false);
  });

  it("keep the reason of a failure and show the real state", async () => {
    sent.mockRejectedValue({ kind: "request", message: "no device" });
    const player = new PlayerState();
    player.show(true);
    await wait(0);
    await player.toggle();
    expect([player.error, player.now?.isPlaying]).toEqual(["no device", true]);
    player.show(false);
  });
});

describe("coilOf", () => {
  it("has one turn per minute, and stays in its square", () => {
    expect(coilOf(210_000).turns).toBe(3.5);
    for (const minutes of [0, 0.5, 3, 8, 45, 200, 2000]) {
      const { path, turns, width } = coilOf(minutes * 60_000);
      expect(turns).toBeLessThanOrEqual(8);
      const numbers = path(1).match(/-?[\d.]+/g) ?? [];
      const most = Math.max(...numbers.map((n) => Math.abs(Number(n))));
      expect(most + width / 2).toBeLessThanOrEqual(COIL_SIZE / 2);
    }
  });

  it("grows with the progress", () => {
    const { path } = coilOf(180_000);
    expect(path(1).startsWith(path(0.5).slice(0, -12))).toBe(true);
    expect(path(2)).toBe(path(1));
  });
});

describe("playingIn", () => {
  const [a, b, other] = [row("t:a", "A", "X, Y"), row("t:b", "B"), row("t:c", "A", "Z")];

  it("matches by uri, else by name and first artist", () => {
    const exact = [a, row("t:d", "A", "X")];
    expect(exact.map(playingIn(exact, a))).toEqual([true, false]);
    const rows = [a, b, other];
    expect(rows.map(playingIn(rows, row("t:z", "A", "X")))).toEqual([true, false, false]);
    expect(rows.map(playingIn(rows, null))).toEqual([false, false, false]);
  });
});

describe("onPlayerColor", () => {
  it("can be seen on the player of every built-in theme", () => {
    for (const theme of builtin as Theme[]) {
      for (const energy of [0, 0.3, 0.5, 0.7, 1]) {
        expect(contrast(onPlayerColor(theme, energy), theme.player)).toBeGreaterThanOrEqual(3);
      }
    }
  });
});
