// Where the threads of the thread view go. Each step has one column. In its column, a thread
// bends from its place in the step before to its place in this step, then runs straight to the
// next step. If that step drops it, it stops just before.
// Long lists are drawn as bundles: threads that go the same way are one band, and the band's
// width shows how many there are. At the end, the bands of a long list fan out: each row in view
// gets its own thread.

/** Height of a row in the list of tracks. A single thread ends at the middle of its row. */
export const ROW = 44;
/** Lists longer than this are drawn as bundles. */
export const MAX_SINGLE = 50;

const THREAD = 6; // width of a single thread
const GAP = 25; // most space between single threads
const PAD = 12; // space above and below the threads
const BUNDLES = 12; // most bundles in a list
const BUNDLE_GAP = 5;
const STOP = 8; // space between a stopped thread and the step that dropped it

/**
 * One item of a list. A track that is in a list twice is two items, so an item is a track and
 * its n-th place in the list.
 */
export interface Items {
  /** Item numbers per step. An item has the same number in every step. */
  steps: number[][];
  /** Item number to track. */
  trackOf: number[];
}

export function matchItems(steps: readonly (readonly number[])[]): Items {
  const numbers = new Map<string, number>();
  const trackOf: number[] = [];
  const matched = steps.map((list) => {
    const seen = new Map<number, number>();
    return list.map((track) => {
      const nth = seen.get(track) ?? 0;
      seen.set(track, nth + 1);
      const key = `${track} ${nth}`;
      let item = numbers.get(key);
      if (item === undefined) {
        item = trackOf.push(track) - 1;
        numbers.set(key, item);
      }
      return item;
    });
  });
  return { steps: matched, trackOf };
}

/** A thread or a band in one column. The y values are middles. */
export interface Link {
  step: number;
  items: number[];
  /** True if the next step drops these items. */
  stops: boolean;
  /** Null for items that this step added. */
  from: { y: number; width: number } | null;
  to: { y: number; width: number };
}

export interface Layout {
  links: Link[];
  height: number;
  /** True if the last list is drawn as bundles, which need a fan to reach the rows. */
  bundled: boolean;
  /** The y of a place in the last list, for the start of its thread in the fan. */
  middleOf: (position: number) => number;
}

/** The places of one list: a node is one item, or one bundle of items next to each other. */
interface Places {
  nodeOf: (position: number) => number;
  topOf: (node: number) => number;
  middleOf: (position: number) => number;
  /** Width of one item. */
  unit: number;
}

const isLong = (list: readonly number[]): boolean => list.length > MAX_SINGLE;

function bundlesIn(length: number): number {
  return Math.min(BUNDLES, Math.ceil(length / 8));
}

function singlePlaces(gap: number, first: number): Places {
  const unit = Math.min(THREAD, gap * 0.7);
  const middleOf = (i: number): number => first + i * gap;
  return { nodeOf: (i) => i, topOf: (node) => middleOf(node) - unit / 2, middleOf, unit };
}

function bundlePlaces(length: number, unit: number): Places {
  const count = bundlesIn(length);
  const start = (node: number): number => Math.ceil((node * length) / count);
  const nodeOf = (i: number): number => Math.floor((i * count) / length);
  return {
    nodeOf,
    topOf: (node) => PAD + start(node) * unit + node * BUNDLE_GAP,
    middleOf: (i) => PAD + (i + 0.5) * unit + nodeOf(i) * BUNDLE_GAP,
    unit,
  };
}

/** view: the height that is visible without scrolling. */
export function layOut(steps: readonly (readonly number[])[], view: number): Layout {
  const last = steps.at(-1) ?? [];
  const bundled = isLong(last);
  const height = Math.max(view, bundled ? 0 : last.length * ROW);

  // one width per item for all bundled lists, so that they can be compared
  const units = steps
    .filter(isLong)
    .map((l) => (view - 2 * PAD - (bundlesIn(l.length) - 1) * BUNDLE_GAP) / l.length);
  const unit = Math.max(0.05, Math.min(THREAD, ...units));

  const places = steps.map((list, step) => {
    if (isLong(list)) return bundlePlaces(list.length, unit);
    if (step === steps.length - 1) return singlePlaces(ROW, ROW / 2);
    const gap = Math.min(GAP, (height - 2 * PAD) / Math.max(1, list.length));
    return singlePlaces(gap, PAD + gap / 2);
  });

  const nodes = steps.map((list, step) => {
    const nodeOf = places[step]?.nodeOf;
    return new Map(list.map((item, i) => [item, nodeOf ? nodeOf(i) : 0]));
  });

  const links: Link[] = [];
  places.forEach((place, step) => {
    const before = nodes[step - 1];
    const after = nodes[step + 1];
    // items with the same way: from the same node, to the same node, and both stop or go on
    const groups = new Map<string, { a: number; b: number; stops: boolean; items: number[] }>();
    for (const [item, b] of nodes[step] ?? []) {
      const a = before?.get(item) ?? -1;
      const stops = after !== undefined && !after.has(item);
      const key = `${a} ${b} ${stops}`;
      const group = groups.get(key);
      if (group) group.items.push(item);
      else groups.set(key, { a, b, stops, items: [item] });
    }
    // in each node, the items that stop are below the others. so the ones that go on start
    // from the top of the node in the next column
    const inOrder = [...groups.values()].sort(
      (x, y) => x.b - y.b || Number(x.stops) - Number(y.stops) || x.a - y.a,
    );
    const usedFrom = new Map<number, number>();
    const usedTo = new Map<number, number>();
    const stack = (p: Places, used: Map<number, number>, node: number, count: number) => {
      const width = count * p.unit;
      const top = p.topOf(node) + (used.get(node) ?? 0);
      used.set(node, (used.get(node) ?? 0) + width);
      return { y: top + width / 2, width };
    };
    const source = places[step - 1];
    for (const { a, b, stops, items } of inOrder) {
      const to = stack(place, usedTo, b, items.length);
      const from = source && a >= 0 ? stack(source, usedFrom, a, items.length) : null;
      links.push({ step, items, stops, from: step === 0 ? to : from, to });
    }
  });
  return { links, height, bundled, middleOf: places.at(-1)?.middleOf ?? (() => 0) };
}

/** The x values of a column. */
interface Column {
  start: number;
  bend: number;
  flat: number;
  end: number;
}

/** edges: where each column starts, and where the last one ends. */
function columnOf(link: Link, edges: readonly number[]): Column {
  const start = edges[link.step] ?? 0;
  const end = edges[link.step + 1] ?? start;
  const width = end - start;
  const isLast = link.step === edges.length - 2;
  return {
    start,
    bend: start + width * 0.06,
    flat: start + width * (isLast ? 0.94 : 0.7),
    end: link.stops ? end - STOP : end,
  };
}

const n = (value: number): string => String(Math.round(value * 100) / 100);

function curve(x0: number, y0: number, x1: number, y1: number): string {
  const middle = (x0 + x1) / 2;
  return `C${n(middle)} ${n(y0)} ${n(middle)} ${n(y1)} ${n(x1)} ${n(y1)}`;
}

/** The line through the middle of a link. startY and endY replace where it starts and ends. */
function middleLine(
  link: Link,
  edges: readonly number[],
  startY?: number,
  endY = link.to.y,
): string {
  const { start, bend, flat, end } = columnOf(link, edges);
  if (!link.from) return `M${n(flat)} ${n(endY)}H${n(end)}`;
  const y = startY ?? link.from.y;
  return `M${n(start)} ${n(y)}H${n(bend)}${curve(bend, y, flat, endY)}H${n(end)}`;
}

/** Where the bands end and the fan starts. The fan ends at the last edge. */
export function fanStart(edges: readonly number[]): number {
  const [start = 0, end = 0] = edges.slice(-2);
  return end - Math.min(220, Math.max(64, (end - start) * 0.4));
}

/** The thread in the fan from a band to the middle of a row. */
export function fanLine(x0: number, y0: number, x1: number, y1: number): string {
  return `M${n(x0)} ${n(y0)}${curve(x0, y0, x1, y1)}`;
}

export interface Shape {
  d: string;
  /** Width of the line, or null if d is the outline of a band. */
  line: number | null;
}

/** One item is a line, more items are a band that can change its width. */
export function shapeOf(link: Link, edges: readonly number[]): Shape {
  const { from, to } = link;
  if (link.items.length === 1 && (!from || from.width === to.width)) {
    return { d: middleLine(link, edges), line: Math.max(1, to.width) };
  }
  const { start, bend, flat, end } = columnOf(link, edges);
  const half = (width: number): number => Math.max(1, width) / 2;
  const [t0, t1] = [to.y - half(to.width), to.y + half(to.width)];
  if (!from) return { d: `M${n(flat)} ${n(t0)}H${n(end)}V${n(t1)}H${n(flat)}Z`, line: null };
  const [f0, f1] = [from.y - half(from.width), from.y + half(from.width)];
  const top = `M${n(start)} ${n(f0)}H${n(bend)}${curve(bend, f0, flat, t0)}H${n(end)}`;
  const bottom = `V${n(t1)}H${n(flat)}${curve(flat, t1, bend, f1)}H${n(start)}Z`;
  return { d: top + bottom, line: null };
}

/** The whole way of one item, as a line. endY replaces where it ends in the last step. */
export function wayOf(
  item: number,
  links: readonly Link[],
  edges: readonly number[],
  endY?: number,
): string {
  let y: number | undefined;
  let way = "";
  for (const link of links) {
    if (!link.items.includes(item)) continue;
    const isLast = link.step === edges.length - 2;
    way += middleLine(link, edges, y, isLast ? endY : undefined);
    y = link.to.y;
  }
  return way;
}
