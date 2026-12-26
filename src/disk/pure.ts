// When to say that a disk fills up, and in which words. Without page or backend, so it can be table-tested.
import { size } from "../memory/pure";

/** As the machine says it: `level` 0 there is room, 1 it gets low, 2 it is nearly full. */
export interface Disk { free: number; total: number; level: number }

export interface Warning { level: 1 | 2; text: string; title: string }

export function warning(d: Disk | null, where: string): Warning | null {
  if (!d || (d.level !== 1 && d.level !== 2)) return null;
  // Short, and the number first: the line is as narrow as the sidebar.
  const text = d.level === 2 ? `Disk nearly full: ${size(d.free)} on ${where}` : `Disk low: ${size(d.free)} left on ${where}`;
  const title =
    d.level === 2
      ? "Make room now. On a full disk, what Claude writes down gets damaged, and a session can look at rest that is not. Tether deletes nothing by itself."
      : "Claude and Tether write down your sessions there. Make some room when it suits you. Tether deletes nothing by itself.";
  return { level: d.level, text, title };
}

/** What stands in the line for messages, and what the person has seen, each by machine. */
export class Said {
  private stands = new Map<string, Warning>();
  constructor(readonly seen: Record<string, number> = {}) {}

  /** The warning that stands now; null: none. The words stay as they were for as long as the level does. */
  look(machine: string, d: Disk | null, where: string): Warning | null {
    const had = this.stands.get(machine);
    const now = warning(d, where);
    // With more room than before, what comes back is said again.
    if ((now?.level ?? 0) < (this.seen[machine] ?? 0)) this.set(machine, now?.level ?? 0);
    const says = now && now.level > (this.seen[machine] ?? 0) ? (had?.level === now.level ? had : now) : null;
    if (says) this.stands.set(machine, says);
    else this.stands.delete(machine);
    return says;
  }

  close(machine: string): void {
    this.set(machine, this.stands.get(machine)?.level ?? 0);
    this.stands.delete(machine);
  }

  private set(machine: string, level: number): void {
    if (level) this.seen[machine] = level;
    else delete this.seen[machine];
  }
}

/** What was kept from the last start; anything odd is nothing. */
export function parseSeen(raw: string | null): Record<string, number> {
  try {
    const v: unknown = JSON.parse(raw ?? "{}");
    return Object.fromEntries(Object.entries(v && typeof v === "object" ? v : {}).filter(([, n]) => n === 1 || n === 2));
  } catch {
    return {};
  }
}
