// The size of text, as rules: the steps, the keys, and one press that arrives twice; and what of the look is kept. Import-free, so it can be table-tested.

/** In percent. */
export const SIZES = [90, 100, 110, 125, 150, 175, 200] as const;
/** What terminal and editor take for each: whole pixels, or the letters blur. */
const PIXELS = [12, 13, 14, 16, 20, 23, 26];
/** Terminal and files can be this many steps away from the rest. */
export const MOST_APART = 2;

export type Step = 1 | -1 | 0;

/** One that can be kept; anything else is the usual size. */
export const asSize = (v: unknown): number => (SIZES.some((s) => s === Number(v)) ? Number(v) : 100);

/** The next size, or the usual one for 0. It stops at both ends. */
export function nextSize(now: number, step: Step): number {
  if (step === 0) return 100;
  return SIZES[within(SIZES.indexOf(asSize(now) as (typeof SIZES)[number]) + step, 0, SIZES.length - 1)];
}

/** The pixels of terminal and editor; `apart`: steps larger or smaller than the rest. */
export const pixels = (size: number, apart: number): number =>
  PIXELS[within(SIZES.indexOf(asSize(size) as (typeof SIZES)[number]) + within(apart, -MOST_APART, MOST_APART), 0, PIXELS.length - 1)];

function within(n: number, least: number, most: number): number {
  return Math.min(most, Math.max(least, n));
}

interface Key { key: string; code: string; metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean }

/**
 * Larger, smaller, or the usual size. Plus and minus count by what they type, because they lie elsewhere on
 * other keyboards: a Norwegian "+" is on the key an American "-" is on. The American "=" counts as plus on its
 * own key only. Elsewhere than on a Mac there is no Shift: Ctrl+Shift+- is Claude's undo.
 */
export function sizeKey(e: Key, mac: boolean): Step | null {
  if (e.altKey || (mac ? !e.metaKey || e.ctrlKey : !e.ctrlKey || e.metaKey || e.shiftKey)) return null;
  if (e.key === "+" || (e.key === "=" && e.code === "Equal")) return 1;
  if (e.key === "-") return -1;
  return !e.shiftKey && (e.code === "Digit0" || e.code === "Numpad0") ? 0 : null;
}

/** On a Mac one press can come both as a key and from the menu, within this time. */
const TWICE_MS = 200;

/** Lets a press through once. Two quick presses come the same way, and both count. */
export class Once {
  private last: { way: string; what: unknown; at: number } | null = null;

  first(way: "key" | "menu", what: unknown, now: number): boolean {
    const l = this.last;
    if (l && l.way !== way && l.what === what && now - l.at < TWICE_MS) return false;
    this.last = { way, what, at: now };
    return true;
  }
}

/** The web pages whose size was changed, by the name of their site. */
export function readSites(raw: string | null): Record<string, number> {
  try {
    const v: unknown = JSON.parse(raw ?? "{}");
    if (!v || typeof v !== "object") return {};
    return Object.fromEntries(Object.entries(v).filter(([, n]) => SIZES.some((s) => s === n))) as Record<string, number>;
  } catch {
    return {};
  }
}

/** The site of an address, as its size is kept; "" for one that cannot be read. */
export function siteName(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return "";
  }
}

/** What is chosen on this device alone, by the keys of settings/table.json. */
export interface Here {
  contrast: boolean;
  "terminal-dark": boolean;
  /** The colours of before the new design. */
  "colours-before": boolean;
  /** The cursor of a terminal blinks. */
  "cursor-blinks": boolean;
  /** Nothing fades or drops into place. */
  calm: boolean;
  /** Text of terminal, files and web pages, in percent. */
  size: number;
  /** Terminal and files are this many steps larger or smaller than that. */
  apart: number;
  /** The tabs with sessions, and those with terminals, put the most used first by themselves. */
  "sorted-claude": boolean;
  "sorted-shell": boolean;
  /** Tether changes to a new version by itself. */
  updates: boolean;
  /** The service without a window starts with the computer. The backend changes this one, see settingsSet. */
  starts: boolean;
}

export const USUAL: Here = { contrast: false, "terminal-dark": false, "colours-before": false, "cursor-blinks": false, calm: false, size: 100, apart: 0, "sorted-claude": false, "sorted-shell": false, updates: true, starts: true };

/** One that can be so, else as usual. */
export function asHere<K extends keyof Here>(key: K, v: unknown): Here[K] {
  const ok = key === "size" ? SIZES.some((s) => s === v) : key === "apart" ? Number.isInteger(v) && Math.abs(v as number) <= MOST_APART : typeof v === "boolean";
  return ok ? (v as Here[K]) : USUAL[key];
}

/** Where each was kept up to version 0.23, and what stood there for one that is on. Only read now. */
const OLD: Partial<Record<keyof Here, [key: string, on?: string]>> = {
  contrast: ["tether.look.contrast", "more"],
  "terminal-dark": ["tether.look.terminal", "dark"],
  "colours-before": ["tether.look.colours", "before"],
  "cursor-blinks": ["tether.look.cursor", "blink"],
  calm: ["tether.look.motion", "none"],
  size: ["tether.look.size"],
  apart: ["tether.look.apart"],
  "sorted-claude": ["tether.tabs.claude.sorted", "1"],
  "sorted-shell": ["tether.tabs.shell.sorted", "1"],
};
export const HERE = Object.keys(USUAL) as (keyof Here)[];

/** What was kept there; null for what never was. */
export const hereBefore = (get: (key: string) => string | null): Record<keyof Here, unknown> =>
  Object.fromEntries(
    HERE.map((k) => {
      const [key, on] = OLD[k] ?? [];
      const v = key === undefined ? null : get(key);
      return [k, v === null ? null : asHere(k, on === undefined ? Number(v) : v === on)];
    }),
  ) as Record<keyof Here, unknown>;

/** The copy of them in the page, for the moment before their file is read. */
export const LS_HERE = "tether.own.here";
export function hereCopy(get: (key: string) => string | null): Partial<Record<keyof Here, unknown>> {
  try {
    const v: unknown = JSON.parse(get(LS_HERE) ?? "null");
    if (v && typeof v === "object" && !Array.isArray(v)) return v;
  } catch {
    /* from before there was one */
  }
  return hereBefore(get);
}
export const readHere = (of: Partial<Record<keyof Here, unknown>>): Here => Object.fromEntries(HERE.map((k) => [k, asHere(k, of[k])])) as unknown as Here;
