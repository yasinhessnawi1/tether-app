// How Claude and a file share the room beside the sidebar. Import-free, so the widths can be table-tested.

export type Side = "file" | "claude";

/** A cell of the terminal is this part of its text size wide. */
const CELL = 0.618;
/** Around the cells: the padding of the pane, and what xterm keeps free for its scroll bar. */
const AROUND = 10 + 14;
/** Columns Claude gets when there is room, and what it keeps when there is not. */
const WANTS = 80;
const NEEDS = 64;
const FILE_WANTS = 480;
const FILE_NEEDS = 400;
/** Down to these goes a width set by hand. */
export const HAND_CLAUDE = 380;
export const HAND_FILE = 160;
/** A window narrower than this shows the sidebar or the work, not both. */
const SMALL = 900;

export interface Room {
  /** They do not fit side by side, or not well. */
  tight: boolean;
  show: "both" | Side;
  /** Claude's width beside a file. */
  claude: number;
}

/**
 * `work`: the width beside the sidebar. `text`: the text size of the terminal, both in px. `hand`: the part of
 * the width that the person gave Claude with the splitter; null when they did not. `both`: side by side all the
 * same. `last`: which of the two was asked for last.
 */
export function room({ work, text, hand, both, last }: { work: number; text: number; hand: number | null; both: boolean; last: Side }): Room {
  if (hand !== null && work >= HAND_CLAUDE + HAND_FILE) return { tight: false, show: "both", claude: Math.min(work - HAND_FILE, Math.max(HAND_CLAUDE, hand * work)) };
  const cells = (n: number) => n * CELL * text + AROUND;
  const claude = Math.min(cells(WANTS), Math.max(cells(NEEDS), work - FILE_WANTS));
  if (work - claude >= FILE_NEEDS) return { tight: false, show: "both", claude };
  return { tight: true, show: both ? "both" : last, claude: Math.max(Math.min(HAND_CLAUDE, work - HAND_FILE), Math.min(cells(NEEDS), work - FILE_NEEDS)) };
}

/** Whether a window this wide is a small one. Large text needs a wider one. */
export const isSmall = (width: number, size: number): boolean => width * 100 < SMALL * size;

/** Below this height of the sidebar its lower part folds by itself. */
const LOW = 600;
export const isLow = (height: number, size: number): boolean => height * 100 < LOW * size;

/** Where the line between two parts stands, from the left or the top, and how far it goes. */
export interface Line { now: number; min: number; max: number }

export const within = ({ min, max }: Line, to: number): number => Math.round(Math.min(Math.max(min, max), Math.max(min, to)));

/** One press of an arrow, in px. */
const PRESS = 16;
/** Where a key moves the line; null for one that does not. `upright`: it stands, and moves to the sides. */
export function moved(line: Line, key: string, upright: boolean): number | null {
  if (key === "Home") return within(line, line.min);
  if (key === "End") return within(line, line.max);
  const by = key === (upright ? "ArrowLeft" : "ArrowUp") ? -PRESS : key === (upright ? "ArrowRight" : "ArrowDown") ? PRESS : 0;
  return by ? within(line, line.now + by) : null;
}
