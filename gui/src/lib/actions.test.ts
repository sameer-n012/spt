import { beforeEach, describe, expect, it, vi } from "vitest";
import { actions, MAX_QUEUE, problemWith } from "./actions.svelte";
import * as api from "./api";
import type { Pending, Pushed, Row } from "./api";
import { changes, pushText } from "./changes.svelte";
import { pipeline } from "./pipeline.svelte";

vi.mock("./api", async (original) => ({
  ...(await original<typeof api>()),
  playTracks: vi.fn(),
  queueTracks: vi.fn(),
  savePlaylist: vi.fn(),
  addToPlaylist: vi.fn(() => Promise.resolve()),
  getPlaylists: vi.fn(() => Promise.resolve([])),
  getPending: vi.fn(() => Promise.resolve([])),
  pushChanges: vi.fn(),
  discardChanges: vi.fn(),
  preview: vi.fn(() => Promise.resolve(null)),
}));

const row = (uri: string, name = uri): Row => ({
  uri,
  name,
  by: null,
  durationMs: null,
  tempo: null,
  energy: null,
});
const rows = [row("spotify:track:a", "A"), row("spotify:episode:b", "B")];
const local: Pending = { uri: "spt:playlist:1", name: "Mix", changes: [] };
const pushed: Pushed = {
  uri: "spotify:playlist:x",
  deleted: false,
  merged: false,
  conflict: null,
  pushed: 2,
  total: 2,
};
const source = (): unknown => {
  const control = pipeline.steps[0]?.control;
  return control?.kind === "list" ? control.item : null;
};

beforeEach(() => {
  vi.mocked(api.playTracks).mockReset();
  vi.mocked(api.queueTracks).mockReset();
});

describe("actions", () => {
  it("use the shown tracks in their order", async () => {
    expect(await actions.play(rows, 1)).toBe(true);
    expect(api.playTracks).toHaveBeenCalledWith(["spotify:track:a", "spotify:episode:b"], 1);
    expect(actions.message).toBe("Playing B");
    await actions.save(rows, "Mix", false, true);
    expect(api.savePlaylist).toHaveBeenCalledWith(
      "Mix",
      rows.map((r) => r.uri),
      false,
      true,
    );
    expect(actions.message).toBe("Saved 2 tracks as Mix, only in spt for now");
  });

  it("send nothing if a row can't be played", async () => {
    expect(problemWith(rows)).toBe("");
    expect(await actions.play([...rows, row("spotify:album:c")])).toBe(false);
    expect(await actions.queue([])).toBe(false);
    expect(await actions.queue(Array(MAX_QUEUE + 1).fill(rows[0]))).toBe(false);
    expect(actions.error).toContain("up to 100");
    expect(api.playTracks).not.toHaveBeenCalled();
    expect(api.queueTracks).not.toHaveBeenCalled();
  });

  it("show why they failed", async () => {
    vi.mocked(api.queueTracks).mockRejectedValue({ kind: "request", message: "no device" });
    expect(await actions.queue(rows)).toBe(false);
    expect([actions.error, actions.message, actions.busy]).toEqual(["no device", "", false]);
  });
});

describe("changes", () => {
  it("open the new playlist after a push", async () => {
    pipeline.open({ kind: "list", item: local.uri });
    vi.mocked(api.pushChanges).mockResolvedValue(pushed);
    await changes.push(local);
    expect(source()).toBe("spotify:playlist:x");
    expect(changes.message).toBe("Mix is up to date on Spotify");
  });

  it("close a playlist that a discard deletes, and no other", async () => {
    pipeline.open({ kind: "list", item: "spotify:playlist:other" });
    await changes.discard(local);
    expect(source()).toBe("spotify:playlist:other");
    pipeline.open({ kind: "list", item: local.uri });
    await changes.discard(local);
    expect(pipeline.steps).toEqual([]);
  });

  it("keep the reason of a conflict", async () => {
    const stopped = { ...pushed, uri: local.uri, conflict: "it was deleted", pushed: 1, total: 3 };
    vi.mocked(api.pushChanges).mockResolvedValue(stopped);
    await changes.push(local);
    expect(changes.error).toContain("it was deleted. 1 of 3 changes arrived.");
    expect([changes.message, changes.busy]).toEqual(["", false]);
  });

  it("add a track where the playlist's other changes are", async () => {
    const own = { uri: "spotify:playlist:x", name: "Own", kind: "own", count: 1 } as const;
    expect(await changes.add(own, row("spotify:track:a", "A"))).toBe("Added A to Own");
    expect(api.addToPlaylist).toHaveBeenLastCalledWith(own.uri, ["spotify:track:a"], false);
    changes.list = [{ ...local, uri: own.uri }];
    expect(await changes.add(own, row("spotify:track:a", "A"))).toContain("only in spt for now");
    expect(api.addToPlaylist).toHaveBeenLastCalledWith(own.uri, ["spotify:track:a"], true);
  });

  it("say what a push did", () => {
    expect(pushText("Mix", { ...pushed, merged: true })).toContain("both changes");
    expect(pushText("Mix", { ...pushed, deleted: true })).toBe("Mix is deleted on Spotify");
  });
});
