// Buttons that decide do not take a click that was meant for what stood there a moment ago.
// Each counts only once it has stood at the same place for a while, whatever moved it.
import "./still.css";

export const STILL_MS = 600;
const LOOK_MS = 100;

export interface Spot { x: number; y: number; w: number; h: number }

const same = (a: Spot, b: Spot): boolean => Math.abs(a.x - b.x) < 1 && Math.abs(a.y - b.y) < 1 && Math.abs(a.w - b.w) < 1 && Math.abs(a.h - b.h) < 1;

/** Where each button was seen, and since when. No page in here, so that it can be tested as a table. */
export class Places<K> {
  private readonly at = new Map<K, { spot: Spot; since: number }>();

  /** Where they are now. One that is not among them is gone, and begins anew when it comes back. */
  see(now: number, all: ReadonlyMap<K, Spot>): void {
    for (const k of this.at.keys()) if (!all.has(k)) this.at.delete(k);
    for (const [k, spot] of all) {
      const had = this.at.get(k);
      if (!had || !same(had.spot, spot)) this.at.set(k, { spot, since: now });
    }
  }

  counts(now: number, k: K): boolean {
    const had = this.at.get(k);
    return !!had && now - had.since >= STILL_MS;
  }
}

/**
 * Watches the buttons in `root` that fit `sel`: a click on one that does not stand yet does nothing, by
 * pointer and by key, and it is dimmed. So does Enter in a field there. `name` tells a button that is
 * drawn anew from another one; without it each element is its own. Returns what to call when something
 * has been drawn.
 */
export function onlyStill(root: HTMLElement, sel: string, name?: (el: HTMLElement) => string): () => void {
  const places = new Places<HTMLElement | string>();
  const FIELD = "input, textarea";
  const keyOf = (el: HTMLElement) => (el.matches(FIELD) ? el : (name?.(el) ?? el));
  let timer = 0;

  const look = (): void => {
    const all = [...root.querySelectorAll<HTMLElement>(sel)];
    const fields = [...root.querySelectorAll<HTMLElement>(FIELD)];
    const spots = new Map<HTMLElement | string, Spot>();
    // Nobody sees them: they begin anew when the window comes back.
    if (!document.hidden) {
      for (const el of [...all, ...fields]) {
        const r = el.getBoundingClientRect();
        // a field grows with what is typed into it, and is still the same
        if (r.width) spots.set(keyOf(el), el.matches(FIELD) ? { x: r.left, y: r.top, w: 0, h: 0 } : { x: r.left, y: r.top, w: r.width, h: r.height });
      }
    }
    const now = performance.now();
    places.see(now, spots);
    for (const el of all) el.classList.toggle("is-moving", !places.counts(now, keyOf(el)));
    if (all.length && !timer) timer = window.setInterval(look, LOOK_MS);
    if (!all.length && timer) {
      window.clearInterval(timer);
      timer = 0;
    }
  };

  /** Enter sends from a line, and Enter with Cmd or Ctrl from a larger field. */
  const sends = (e: KeyboardEvent): boolean => e.key === "Enter" && !e.isComposing && (e.target as HTMLElement).matches(e.metaKey || e.ctrlKey ? FIELD : "input");
  const guard = (e: Event): void => {
    const at = e.target as HTMLElement;
    const el = e instanceof KeyboardEvent ? (sends(e) ? at : null) : at.closest<HTMLElement>(sel);
    if (!el || !root.contains(el)) return;
    // it may have moved since the last look
    look();
    if (places.counts(performance.now(), keyOf(el))) return;
    e.preventDefault();
    e.stopImmediatePropagation();
  };
  root.addEventListener("click", guard, true);
  root.addEventListener("keydown", guard, true);
  look();
  return look;
}
