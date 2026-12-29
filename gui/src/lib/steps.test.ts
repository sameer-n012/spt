import { describe, expect, it } from "vitest";
import cases from "../../src-tauri/src/step_cases.json";
import { anyValue, clock, describeRange, findKey, KEYS, parseRange, printRange } from "./keys";
import { moved, printControl, printSteps, stepOf, type Control } from "./steps";

const tempo = findKey("tempo");
if (tempo?.type !== "number") throw new Error("tempo is a number key");

describe("steps", () => {
  it.each(cases.printed)("prints $text", ({ control, text }) => {
    expect(printControl(control as Control)).toBe(text);
  });

  it("never prints a double quote inside a text", () => {
    expect(printControl({ kind: "search", text: '7" single' })).toContain('search "7 single"');
  });

  it("joins and moves steps", () => {
    const steps = [
      stepOf({ kind: "list", item: "a" }),
      stepOf({ kind: "unique" }),
      stepOf({ kind: "head", n: 3 }),
    ];
    expect(printSteps(steps)).toBe("list a > unique > head -n 3");
    expect(printSteps(moved(steps, 2, 1))).toBe("list a > head -n 3 > unique");
    expect(printSteps(moved(steps, 1, 2))).toBe("list a > head -n 3 > unique");
  });
});

describe("keys", () => {
  it("has the keys of the command line", () => {
    expect(KEYS.map((k) => k.name)).toEqual(cases.keys);
  });

  it("reads and writes ranges", () => {
    expect(parseRange("90..120.5")).toEqual([90, 120.5]);
    expect(parseRange("-10..-3")).toEqual([-10, -3]);
    expect(parseRange("..120")).toEqual([null, 120]);
    expect(parseRange("120")).toEqual([120, 120]);
    expect(printRange(tempo, 90, 124)).toBe("90..124");
    expect(printRange(tempo, 124, 90)).toBe("90..124");
    expect(printRange(tempo, tempo.min, 124)).toBe("..124");
    expect(printRange(tempo, 90, tempo.max)).toBe("90..");
    expect(printRange(tempo, tempo.min, tempo.max)).toBe(anyValue(tempo));
  });

  it("describes ranges", () => {
    expect(describeRange(tempo, "90..124")).toBe("90 to 124 bpm");
    expect(describeRange(tempo, "..124")).toBe("Up to 124 bpm");
    expect(describeRange(tempo, "90..")).toBe("90 bpm or more");
    expect(describeRange(tempo, anyValue(tempo))).toBe("Any");
  });

  it("shows lengths", () => {
    expect([0, 185_000, 3_725_000].map(clock)).toEqual(["0:00", "3:05", "1:02:05"]);
  });
});
