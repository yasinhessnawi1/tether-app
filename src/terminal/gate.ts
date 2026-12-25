// What the terminal takes in the moment after another session came to the front. A key that was meant
// for the last one must not answer this one. No page in here, so that it can be tested as a table.

export const CAREFUL_MS = 600;

/** Where the program in front stands. */
export type At = "question" | "unknown" | "rest";

/** `state`: what it says of itself (OSC 7501); null when it says nothing. */
export function standsAt(kind: "claude" | "shell", running: boolean, state: string | null): At {
  // A shell asks nothing by itself, and what has ended takes only Enter.
  if (kind === "shell" || !running) return "rest";
  if (state === "blocked" || state === "error") return "question";
  return state === null || state === "clear" ? "unknown" : "rest";
}

export interface Press {
  what: "key" | "text" | "compose" | "paste";
  /** The key's place on the keyboard. */
  code: string;
  /** It sends or answers: Enter, and what a terminal takes for it. */
  enter: boolean;
  /** The key is held down, and this is one more of it. */
  repeat: boolean;
  /** Only Shift, Cmd, Ctrl or Option: nothing is typed by it. */
  bare: boolean;
}

const BARE = new Set(["Shift", "Meta", "Control", "Alt", "CapsLock", "Fn"]);
export const keyPress = (e: { key: string; code: string; ctrlKey: boolean; repeat: boolean }): Press => ({
  what: "key",
  code: e.code || e.key,
  enter: e.key === "Enter" || (e.ctrlKey && ["j", "m"].includes(e.key.toLowerCase())),
  repeat: e.repeat,
  bare: BARE.has(e.key),
});
export const inputPress = (what: "text" | "compose" | "paste", type = ""): Press => ({ what, code: "", enter: type === "insertLineBreak" || type === "insertParagraph", repeat: false, bare: false });

export class Gate {
  private since = -Infinity;
  /** Pressed after the change: what these repeat was meant for this session. */
  private fresh = new Set<string>();

  /** Another session is in front now. */
  changed(now: number): void {
    this.since = now;
    this.fresh.clear();
  }

  careful(at: At, now: number): boolean {
    return at !== "rest" && now - this.since < CAREFUL_MS;
  }

  /** Whether this goes to the program. What does not is dropped, not kept for later. */
  lets(p: Press, at: At, now: number): boolean {
    if (p.bare) return true;
    if (p.what === "key") {
      if (!p.repeat) this.fresh.add(p.code);
      else if (!this.fresh.has(p.code)) return false;
    }
    if (now - this.since >= CAREFUL_MS) return true;
    if (at === "rest" && !p.enter) return true;
    // Held on, it is still the key that did not count.
    this.fresh.delete(p.code);
    return false;
  }
}
