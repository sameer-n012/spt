import { describe, expect, it } from "vitest";
import builtin from "../../src-tauri/src/builtin_themes.json";
import {
  contrast,
  cssVariables,
  energyColor,
  hardToRead,
  isColor,
  mix,
  type Theme,
} from "./colors";

const fjord = builtin[0] as Theme;

describe("colors", () => {
  it("accepts only #rrggbb", () => {
    expect(["#0e3a5c", "#ABCDEF"].every(isColor)).toBe(true);
    expect(["0e3a5c", "#fff", "navy", "#0e3a5g", ""].some(isColor)).toBe(false);
  });

  it("mixes", () => {
    expect(mix("#000000", "#ffffff", 0)).toBe("#000000");
    expect(mix("#000000", "#ff8000", 0.5)).toBe("#804000");
  });

  it("measures contrast", () => {
    expect(contrast("#000000", "#ffffff")).toBeCloseTo(21);
    expect(contrast("#767676", "#ffffff")).toBeGreaterThan(4.5);
    expect(contrast("#777777", "#ffffff")).toBeLessThan(4.5);
  });
});

describe("themes", () => {
  it.each(builtin as Theme[])("$name is easy to read", (theme) => {
    expect(hardToRead(theme)).toEqual([]);
    const css = cssVariables(theme);
    expect(contrast(css["--on-player"] ?? "", theme.player)).toBeGreaterThan(4.5);
    expect(contrast(theme.text, css["--picked"] ?? "")).toBeGreaterThan(4.5);
  });

  it("names the areas that are hard to read", () => {
    expect(hardToRead({ ...fjord, text: "#8899aa" })).toEqual(["library", "background"]);
    expect(hardToRead({ ...fjord, library: "#0e3a5c" })).toEqual(["library"]);
  });

  it("colors energy from calmest to energetic", () => {
    expect(energyColor(fjord, 0)).toBe(fjord.calmest);
    expect(energyColor(fjord, 1 / 3)).toBe(fjord.calm);
    expect(energyColor(fjord, 2 / 3)).toBe(fjord.lively);
    expect(energyColor(fjord, 1.2)).toBe(fjord.energetic);
  });

  it("knows dark themes and dark text on a light player", () => {
    expect(cssVariables(fjord)["color-scheme"]).toBe("light");
    const schemes = builtin.map((theme) => cssVariables(theme as Theme)["color-scheme"]);
    expect(schemes).toEqual(["light", "light", "light", "dark", "dark", "dark"]);
    expect(cssVariables({ ...fjord, player: "#ffe58f" })["--on-player"]).toBe("#101418");
  });
});
