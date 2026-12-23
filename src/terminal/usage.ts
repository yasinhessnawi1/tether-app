// How much each tab is used, and what that makes of it. Import-free, so it can be table-tested.

/** After this much time spent in Tether, an older second counts half. */
const HALF_S = 60 * 60;
/** Before that much use nothing is said about anybody. */
const ENOUGH_S = 5 * 60;
/** A tab this new, in seconds of use, is not called little used yet. */
const NEW_S = 10 * 60;

export type Weight = "main" | "minor" | "";
interface Row { s: number; /** Reading of `total` when it was opened. */ from: number }

/** Counts only time in which somebody was there; a night changes nothing. */
export class Usage {
  private rows = new Map<string, Row>();
  private total = 0;

  constructor(raw: string | null = null) {
    try {
      const v = JSON.parse(raw ?? "null") as { total?: unknown; rows?: unknown } | null;
      if (!v || typeof v.total !== "number" || !(v.total >= 0) || !Array.isArray(v.rows)) return;
      this.total = v.total;
      for (const r of v.rows as unknown[]) {
        if (!Array.isArray(r) || typeof r[0] !== "string" || !(r[1] >= 0) || !(r[2] >= 0)) continue;
        this.rows.set(r[0], { s: Number(r[1]), from: Math.min(Number(r[2]), v.total) });
      }
    } catch {
      /* starts from nothing */
    }
  }

  text(): string {
    return JSON.stringify({ total: Math.round(this.total), rows: [...this.rows].map(([k, r]) => [k, Math.round(r.s), Math.round(r.from)]) });
  }

  opened(key: string): void {
    if (!this.rows.has(key)) this.rows.set(key, { s: 0, from: this.total });
  }

  /** Forgets every tab that is not in `keys`. */
  keep(keys: readonly string[]): void {
    for (const k of [...this.rows.keys()]) if (!keys.includes(k)) this.rows.delete(k);
  }

  spend(key: string, seconds: number): void {
    this.opened(key);
    const fade = 0.5 ** (seconds / HALF_S);
    for (const r of this.rows.values()) r.s *= fade;
    this.rows.get(key)!.s += seconds;
    this.total += seconds;
  }

  /** The tab's part of the time spent in these tabs, 0 to 1. */
  share(key: string, keys: readonly string[]): number {
    const sum = keys.reduce((n, k) => n + (this.rows.get(k)?.s ?? 0), 0);
    return sum ? (this.rows.get(key)?.s ?? 0) / sum : 0;
  }

  weight(key: string, keys: readonly string[]): Weight {
    if (keys.length < 3 || this.total < ENOUGH_S) return "";
    const even = 1 / keys.length;
    const part = this.share(key, keys);
    if (part >= Math.max(0.25, even * 1.5)) return "main";
    const age = this.total - (this.rows.get(key)?.from ?? this.total);
    return part <= even / 4 && age >= NEW_S ? "minor" : "";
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
