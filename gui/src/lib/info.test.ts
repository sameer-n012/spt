import { expect, it, vi } from "vitest";
import * as api from "./api";
import { info } from "./info.svelte";

vi.mock("./api", async (original) => ({
  ...(await original<typeof api>()),
  getInfo: vi.fn((uri: string) => Promise.resolve({ kind: uri, fields: [] })),
}));
const answers = (): Promise<void> => new Promise((done) => setTimeout(done));

it("goes to another item and back", async () => {
  info.open("track", "Song");
  await answers();
  expect([info.item?.name, info.facts?.kind, info.hasBack]).toEqual(["Song", "track", false]);
  info.follow("artist", "Band");
  expect([info.item?.name, info.facts, info.hasBack]).toEqual(["Band", null, true]);
  info.back(); // before the answer about the artist
  await answers();
  expect([info.item?.name, info.facts?.kind]).toEqual(["Song", "track"]);
  info.close();
  expect(info.item).toBeNull();
});

it("shows why it failed", async () => {
  vi.mocked(api.getInfo).mockRejectedValueOnce({ kind: "request", message: "gone" });
  info.open("track", "Song");
  await answers();
  expect([info.error, info.facts]).toEqual(["gone", null]);
});
