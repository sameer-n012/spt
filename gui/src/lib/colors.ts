// A theme is eight colors (#rrggbb). Every other color is computed here.

export const COLOR_FIELDS = [
  ["library", "Library"],
  ["background", "Background"],
  ["player", "Player"],
  ["text", "Text and lines"],
  ["calmest", "Calmest"],
  ["calm", "Calm"],
  ["lively", "Lively"],
  ["energetic", "Energetic"],
] as const;

export type ColorField = (typeof COLOR_FIELDS)[number][0];
export type Theme = { name: string } & Record<ColorField, string>;

/** The least contrast at which normal text is easy to read (WCAG AA). */
export const MIN_CONTRAST = 4.5;

const ON_PLAYER = ["#ffffff", "#101418"] as const;

export function isColor(text: string): boolean {
  return /^#[0-9a-f]{6}$/i.test(text);
}

function channels(color: string): [number, number, number] {
  const n = parseInt(color.slice(1), 16);
  return [n >> 16, (n >> 8) & 255, n & 255];
}

/** `share` of `b` mixed into `a`. */
export function mix(a: string, b: string, share: number): string {
  const [from, to] = [channels(a), channels(b)];
  const mixed = from.map((c, i) => Math.round(c + ((to[i] ?? c) - c) * share));
  return `#${mixed.map((c) => c.toString(16).padStart(2, "0")).join("")}`;
}

function luminance(color: string): number {
  const linear = (c: number): number => {
    const s = c / 255;
    return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  const [r, g, b] = channels(color);
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

/** WCAG contrast, 1 (same color) to 21 (black on white). */
export function contrast(a: string, b: string): number {
  const [x, y] = [luminance(a), luminance(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

/** The color of a track with this energy (0 to 1). */
export function energyColor(theme: Theme, energy: number): string {
  const { calmest, calm, lively, energetic } = theme;
  const at = Math.min(1, Math.max(0, energy)) * 3;
  if (at < 1) return mix(calmest, calm, at);
  if (at < 2) return mix(calm, lively, at - 1);
  return mix(lively, energetic, at - 2);
}

/** The energy color, lighter or darker if it is hard to see on the player. */
export function onPlayerColor(theme: Theme, energy: number): string {
  const color = energyColor(theme, energy);
  const target = textOnPlayer(theme);
  let share = 0;
  while (share < 1 && contrast(mix(color, target, share), theme.player) < 3) share += 0.1;
  return mix(color, target, Math.min(1, share));
}

/** The color of a track without audio features. It must not look like a calm track. */
export function neutralColor(theme: Theme): string {
  return mix(theme.background, theme.text, 0.35);
}

/** The areas where the theme's text is hard to read. */
export function hardToRead(theme: Theme): string[] {
  const areas = [
    ["library", theme.library],
    ["background", theme.background],
  ] as const;
  return areas.filter(([, c]) => contrast(theme.text, c) < MIN_CONTRAST).map(([name]) => name);
}

function textOnPlayer(theme: Theme): string {
  const [white, black] = ON_PLAYER;
  return contrast(white, theme.player) >= contrast(black, theme.player) ? white : black;
}

/** The CSS variables of a theme, see app.css. */
export function cssVariables(theme: Theme): Record<string, string> {
  return {
    "--library": theme.library,
    "--background": theme.background,
    "--player": theme.player,
    "--text": theme.text,
    "--calmest": theme.calmest,
    "--calm": theme.calm,
    "--lively": theme.lively,
    "--energetic": theme.energetic,
    "--on-player": textOnPlayer(theme),
    "--player-scheme": textOnPlayer(theme) === ON_PLAYER[0] ? "dark" : "light",
    "--neutral": neutralColor(theme),
    "--soft": mix(theme.background, theme.library, 0.45),
    "--picked": mix(theme.library, theme.background, 0.7),
    "color-scheme": luminance(theme.background) < 0.2 ? "dark" : "light",
  };
}
