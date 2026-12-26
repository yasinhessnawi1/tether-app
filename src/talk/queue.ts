// What the person has written and not sent yet: the draft, and the messages that wait until Claude has
// finished. Tether has the only list of these that can be changed; what Claude has is gone.
import type { Facts } from "./pure";

export interface Waiting { id: number; text: string }

export interface Written {
  draft: string;
  waiting: Waiting[];
  /** Nothing goes by itself until the person says so: after Stop, or when one did not arrive. */
  held: boolean;
}

export const nothing = (): Written => ({ draft: "", waiting: [], held: false });

/** From what was saved. Broken, or of another version: nothing. After a start of the app nothing goes by
 *  itself, because nobody knows what has happened meanwhile. */
export function restored(raw: unknown): Written {
  const k = (raw && typeof raw === "object" ? raw : {}) as Partial<Written>;
  const waiting = (Array.isArray(k.waiting) ? k.waiting : []).filter((w) => typeof w?.text === "string" && w.text.trim()).map((w, i) => ({ id: i + 1, text: w.text }));
  return { draft: typeof k.draft === "string" ? k.draft : "", waiting, held: waiting.length > 0 };
}

export class Queue {
  /** One of them is on its way. Whoever sends sets it, because the page may be another one by its end. */
  going = false;
  /** The box that shows the draft now. */
  box: ((text: string) => void) | null = null;

  constructor(readonly kept: Written, private readonly changed: () => void) {}

  write(draft: string): void {
    this.kept.draft = draft;
    this.changed();
  }
  /** What was sent goes from the box, and not what the person has written meanwhile. */
  sent(text: string): void {
    if (this.kept.draft !== text) return;
    this.write("");
    this.box?.("");
  }

  get all(): readonly Waiting[] {
    return this.kept.waiting;
  }
  get held(): boolean {
    return this.kept.held;
  }
  add(text: string): void {
    this.kept.waiting.push({ id: Math.max(0, ...this.kept.waiting.map((w) => w.id)) + 1, text });
    this.changed();
  }
  /** Takes it out, to change it, when it has gone, or for good. */
  take(id: number): string | null {
    const at = this.kept.waiting.findIndex((w) => w.id === id);
    if (at < 0) return null;
    const [w] = this.kept.waiting.splice(at, 1);
    if (!this.kept.waiting.length) this.kept.held = false;
    this.changed();
    return w.text;
  }
  /** One place up. */
  up(id: number): void {
    const all = this.kept.waiting;
    const at = all.findIndex((w) => w.id === id);
    if (at > 0) [all[at - 1], all[at]] = [all[at], all[at - 1]];
    this.changed();
  }
  hold(on: boolean): void {
    this.kept.held = on && this.kept.waiting.length > 0;
    this.changed();
  }
  /** What goes now by itself. */
  next(f: Pick<Facts, "state" | "broken" | "away"> | null): Waiting | null {
    return !this.going && !this.kept.held && f?.state === "prompt" && !f.broken && !f.away ? (this.kept.waiting[0] ?? null) : null;
  }
}
