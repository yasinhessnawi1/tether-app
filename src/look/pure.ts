// The size of text, as rules: the steps, the keys, and one press that arrives twice. Import-free, so it can be table-tested.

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
