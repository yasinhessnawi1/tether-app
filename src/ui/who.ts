// Who does this? Only the person's own click or key moves the keyboard; whatever else brings a
// terminal to the front (a session, one that comes back, a timer) leaves the keyboard alone.
//
// Inside the handler of a click or key the browser knows it. After an `await` it does not any more:
// take `asNow()` before it, and do the rest inside what that returns. What says nothing is somebody else.

export interface Who {
  person: boolean;
  /** The session that does it. */
  name?: string;
}

export const PERSON: Who = { person: true };
export const OTHER: Who = { person: false };

/** What a hand does. A focus, a timer or a message is trusted by the browser too, and nobody did it. */
const BY_HAND = new Set(["click", "auxclick", "dblclick", "contextmenu", "pointerdown", "pointerup", "mousedown", "mouseup", "keydown", "keyup", "submit", "change", "paste", "drop"]);

/** `told`: said by whoever began it, and it wins: a press by a session is a click as well. */
export const whoIs = (told: Who | null, event: { type: string; isTrusted: boolean } | null | undefined): Who => told ?? (event?.isTrusted && BY_HAND.has(event.type) ? PERSON : OTHER);

/** For this long a click still explains what comes of it. */
export const CLAIM_MS = 10_000;

/** A moment, and how many keys and presses the person had made by then. */
export interface Mark { at: number; acts: number }

/**
 * Whether what the person began is still theirs: it did not take long, and they have done nothing else
 * since. An answer in a dialog begins it anew.
 */
export function stillTheirs(began: Mark, answered: Mark, now: Mark): boolean {
  const from = answered.acts > began.acts || answered.at > began.at ? answered : began;
  return now.at - from.at <= CLAIM_MS && now.acts <= from.acts;
}

let told: Who | null = null;
let acts = 0;
let answer: Mark = { at: -Infinity, acts: -1 };
const now = (): Mark => ({ at: performance.now(), acts });

export const who = (): Who => whoIs(told, typeof window === "undefined" ? null : window.event);

/** Does this in the name of `by`. */
export function as<T>(by: Who, run: () => T): T {
  const was = told;
  told = by;
  try {
    return run();
  } finally {
    told = was;
  }
}

/** For what comes after a wait: does it in the name of who acts now. */
export function asNow(): <T>(run: () => T) => T {
  const by = who();
  const began = now();
  return (run) => as(by.person && !stillTheirs(began, answer, now()) ? OTHER : by, run);
}

/** The person has answered a dialog that something waited for. */
export function answered(): void {
  answer = now();
}

/** Counts what the person does in this window. */
export function watchHands(): void {
  for (const kind of ["pointerdown", "keydown"]) window.addEventListener(kind, (e) => e.isTrusted && acts++, true);
}
