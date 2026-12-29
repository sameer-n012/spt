// The progress of a track as a thread that winds up into a coil, from the middle out.

/** The coil fits in a square with this side, its middle is at (0, 0). */
export const COIL_SIZE = 200;

const INNER = 38; // radius of the hole, the time is in it
const MAX_WIDTH = 10;
const MAX_TURNS = 8;
const STEP = Math.PI / 30; // angle between two points of the path
/** One turn is this many minutes: the first one that gives few enough turns. */
const TURN_MINUTES = [1, 5, 10, 30, 60];

export interface Coil {
  /** Width of the thread. */
  width: number;
  /** The coil at a part (0 to 1) of the track, as an SVG path. */
  path: (part: number) => string;
  turns: number;
}

export function coilOf(durationMs: number): Coil {
  const minutes = Math.max(durationMs, 1) / 60_000;
  const perTurn = TURN_MINUTES.find((m) => minutes / m <= MAX_TURNS) ?? minutes / MAX_TURNS;
  const turns = minutes / perTurn;
  // half of the thread is outside of its middle line
  const room = COIL_SIZE / 2 - INNER - MAX_WIDTH / 2;
  const pitch = Math.min(MAX_WIDTH * 1.7, room / turns);
  const whole = turns * 2 * Math.PI;

  const point = (angle: number): string => {
    const radius = INNER + (pitch * angle) / (2 * Math.PI);
    // starts at the top and goes clockwise
    return `${(radius * Math.sin(angle)).toFixed(1)} ${(-radius * Math.cos(angle)).toFixed(1)}`;
  };
  return {
    turns,
    width: Math.min(MAX_WIDTH, pitch * 0.6),
    path: (part) => {
      const end = whole * Math.min(1, Math.max(0, part));
      let path = `M${point(0)}`;
      for (let angle = STEP; angle < end; angle += STEP) path += `L${point(angle)}`;
      return `${path}L${point(end)}`;
    },
  };
}
