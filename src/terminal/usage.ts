// How much each tab is used, and the order of the tabs. Import-free, so it can be table-tested.

/** After this much time spent in Tether, an older second counts half. */
const HALF_S = 60 * 60;

/** Counts only time in which somebody was there; a night changes nothing. */
export class Usage {
  private rows = new Map<string, number>();

  constructor(raw: string | null = null) {
    try {
      const v = JSON.parse(raw ?? "null") as { rows?: unknown } | null;
      if (!v || !Array.isArray(v.rows)) return;
      for (const r of v.rows as unknown[]) if (Array.isArray(r) && typeof r[0] === "string" && r[1] >= 0) this.rows.set(r[0], Number(r[1]));
    } catch {
      /* starts from nothing */
    }
  }

  text(): string {
    return JSON.stringify({ rows: [...this.rows].map(([k, s]) => [k, Math.round(s)]) });
  }

  /** Forgets every tab that is not in `keys`. */
  keep(keys: readonly string[]): void {
    for (const k of [...this.rows.keys()]) if (!keys.includes(k)) this.rows.delete(k);
  }

  spend(key: string, seconds: number): void {
    const fade = 0.5 ** (seconds / HALF_S);
    for (const [k, s] of this.rows) this.rows.set(k, s * fade);
    this.rows.set(key, (this.rows.get(key) ?? 0) + seconds);
  }

  /** The tab's part of the time spent in these tabs, 0 to 1. */
  share(key: string, keys: readonly string[]): number {
    const sum = keys.reduce((n, k) => n + (this.rows.get(k) ?? 0), 0);
    return sum ? (this.rows.get(key) ?? 0) / sum : 0;
  }

  /** Most used first; equal ones stay as they are. */
  sorted(keys: readonly string[]): string[] {
    return [...keys].sort((a, b) => this.share(b, keys) - this.share(a, keys));
  }
}

/** `keys` in the remembered order; those it does not know stay behind the one they follow now. */
export function inOrder(keys: readonly string[], saved: readonly string[]): string[] {
  const out = saved.filter((k) => keys.includes(k));
  keys.forEach((k, i) => {
    if (!out.includes(k)) out.splice(i === 0 ? 0 : out.indexOf(keys[i - 1]) + 1, 0, k);
  });
  return out;
}

/** Where a key leads along the strip; null for one that leads nowhere. */
export function along(count: number, at: number, key: string): number | null {
  if (!count) return null;
  if (key === "ArrowRight") return Math.min(at + 1, count - 1);
  if (key === "ArrowLeft") return Math.max(at - 1, 0);
  if (key === "Home") return 0;
  return key === "End" ? count - 1 : null;
}

/** `keys` with this one a place further to the left or to the right. */
export function shifted(keys: readonly string[], key: string, by: 1 | -1): string[] {
  const out = [...keys];
  const at = out.indexOf(key);
  if (at < 0 || out[at + by] === undefined) return out;
  [out[at], out[at + by]] = [out[at + by], out[at]];
  return out;
}
