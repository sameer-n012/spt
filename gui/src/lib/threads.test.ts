import { describe, expect, it } from "vitest";
import {
  fanLine,
  fanStart,
  layOut,
  matchItems,
  MAX_SINGLE,
  ROW,
  shapeOf,
  wayOf,
  type Link,
} from "./threads";

const range = (length: number): number[] => Array.from({ length }, (_, i) => i);
const inStep = (links: Link[], step: number): Link[] => links.filter((l) => l.step === step);
const itemsOf = (links: Link[]): number[] => links.flatMap((l) => l.items).sort((a, b) => a - b);

describe("matchItems", () => {
  it("matches repeats by their n-th place", () => {
    const { steps, trackOf } = matchItems([
      [7, 8, 7],
      [7, 7, 9],
    ]);
    expect(steps).toEqual([
      [0, 1, 2],
      [0, 2, 3],
    ]);
    expect(trackOf).toEqual([7, 8, 7, 9]);
  });
});

describe("single threads", () => {
  it("end at the middle of their rows, crossed if the order changed", () => {
    const { links, height, bundled } = layOut([range(3), [2, 0, 1]], 400);
    expect(bundled).toBe(false);
    expect(height).toBe(400);
    const ends = inStep(links, 1).map((l) => [l.items[0], l.to.y]);
    expect(ends).toEqual([
      [2, ROW / 2],
      [0, ROW * 1.5],
      [1, ROW * 2.5],
    ]);
    // each one starts where it was in the step before
    for (const link of inStep(links, 1)) {
      const before = inStep(links, 0).find((l) => l.items[0] === link.items[0]);
      expect(link.from).toEqual(before?.to);
    }
  });

  it("stop before the step that drops them", () => {
    const { links } = layOut([range(3), [1]], 400);
    expect(inStep(links, 0).map((l) => [l.items[0], l.stops])).toEqual([
      [0, true],
      [1, false],
      [2, true],
    ]);
    expect(itemsOf(inStep(links, 1))).toEqual([1]);
    const shapes = inStep(links, 0).map((l) => shapeOf(l, [0, 100, 200]).d);
    expect(shapes[0]).toMatch(/H92$/);
    expect(shapes[1]).toMatch(/H100$/);
  });

  it("start in the step that added them", () => {
    const { links } = layOut([[0], [0, 1]], 400);
    const added = links.find((l) => l.items[0] === 1);
    expect(added).toMatchObject({ step: 1, from: null });
  });

  it("make the view higher if there are many rows", () => {
    expect(layOut([range(MAX_SINGLE)], 400).height).toBe(MAX_SINGLE * ROW);
  });

  it("stay inside the view", () => {
    for (const { to } of inStep(layOut([range(MAX_SINGLE), [3]], 400).links, 0)) {
      expect(to.y - to.width / 2).toBeGreaterThanOrEqual(0);
      expect(to.y + to.width / 2).toBeLessThanOrEqual(400);
    }
  });
});

describe("empty lists", () => {
  it("have no links", () => {
    expect(layOut([], 400).links).toEqual([]);
    expect(layOut([[], []], 400).links).toEqual([]);
    const { links } = layOut([range(2), []], 400);
    expect(links.map((l) => l.stops)).toEqual([true, true]);
  });
});

describe("bundles", () => {
  const long = range(1000);
  const kept = long.filter((i) => i % 3 === 0);
  const sorted = [...kept].reverse();
  const { links, height, bundled } = layOut([long, kept, sorted, sorted.slice(0, 5)], 400);

  it("have every item exactly once per step", () => {
    [long, kept, sorted, sorted.slice(0, 5)].forEach((list, step) => {
      expect(itemsOf(inStep(links, step))).toEqual([...list].sort((a, b) => a - b));
    });
  });

  it("have a width that shows the number of items", () => {
    const width = (step: number): number =>
      inStep(links, step).reduce((sum, l) => sum + l.to.width, 0);
    expect(width(1) / width(0)).toBeCloseTo(kept.length / long.length);
    expect(width(2)).toBeCloseTo(width(1));
  });

  it("are few, and stay inside the view", () => {
    expect(links.length).toBeLessThan(400);
    expect([height, bundled]).toEqual([400, false]);
    for (const { from, to } of links) {
      for (const end of [from, to]) {
        if (!end) continue;
        expect(end.y - end.width / 2).toBeGreaterThanOrEqual(0);
        expect(end.y + end.width / 2).toBeLessThanOrEqual(400);
      }
    }
  });

  it("do not overlap", () => {
    for (const step of [0, 1, 2]) {
      const bands = inStep(links, step).map((l) => l.to);
      bands.sort((a, b) => a.y - b.y);
      bands.slice(1).forEach((band, i) => {
        const above = bands[i];
        if (!above) return;
        const space = band.y - band.width / 2 - (above.y + above.width / 2);
        expect(space).toBeGreaterThan(-0.001);
      });
    }
  });

  it("become single threads when the list is short", () => {
    const ends = inStep(links, 3);
    expect(ends.map((l) => l.items.length)).toEqual([1, 1, 1, 1, 1]);
    expect(ends[0]?.to.width).toBeGreaterThan(ends[0]?.from?.width ?? 0);
  });

  it("keep the view height if the result is long", () => {
    expect(layOut([long], 400)).toMatchObject({ height: 400, bundled: true });
  });
});

describe("wayOf", () => {
  it("goes through every step of one item without gaps", () => {
    const { links } = layOut([range(100), [5, 3]], 400);
    const way = wayOf(5, links, [0, 100, 200]);
    const parts = way.split("M").slice(1);
    expect(parts).toHaveLength(2);
    const first = links.find((l) => l.step === 0 && l.items.includes(5));
    expect(parts[1]).toMatch(new RegExp(`^100 ${Math.round((first?.to.y ?? 0) * 100) / 100}H`));
    expect(wayOf(999, links, [0, 100, 200])).toBe("");
  });
});

describe("the fan", () => {
  it("starts inside the bands, in the order of the list", () => {
    const { links, middleOf } = layOut([range(100)], 400);
    const ys = range(100).map(middleOf);
    expect(ys).toEqual([...ys].sort((a, b) => a - b));
    for (const { items, to } of links) {
      for (const item of items) {
        expect(Math.abs(middleOf(item) - to.y)).toBeLessThan(to.width / 2);
      }
    }
  });

  it("continues the way of an item", () => {
    const { links, middleOf } = layOut([range(100)], 400);
    const edges = [0, 1000];
    const bands = [0, fanStart(edges)];
    expect(bands[1]).toBe(780);
    expect(wayOf(7, links, bands, middleOf(7))).toMatch(/ 36.08H780$/);
    expect(fanLine(780, 20, 1000, ROW / 2)).toBe("M780 20C890 20 890 22 1000 22");
  });
});
