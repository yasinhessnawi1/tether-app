// Which face of a session is in front: its page, or its terminal where the page cannot answer.
// No page in here and no clock, so that each case can be tested.
import type { Facts } from "./pure";

/** So long a card may take to come after Claude has begun to ask: a program has to start first. */
export const CARD_MS = 2000;

export type FaceName = "view" | "terminal";

/** What the cards of this session say. */
export interface Cards {
  /** they wait for the person, or an answer is on its way */
  here: boolean;
  /** Claude still asks after an answer */
  ignored: boolean;
}

export interface Face {
  face: FaceName;
  /** the terminal came up by itself, and this is why */
  why: string | null;
  /** the person is to know that a click or the key gives the terminal the keyboard */
  asks: boolean;
}

/** For the count: short, and never a word of the conversation. */
export type Reason = "starting" | "broken" | "card ignored" | "no card" | string;

export const LINES = {
  starting: "Claude is starting. Its page comes when it is ready.",
  asks: "Claude asks something here that the page cannot show.",
  ignored: "Claude still asks. Your answer was not taken.",
};

export class Faces {
  /** What the person wants to see. */
  private chosen: FaceName;
  private auto: { reason: Reason; line: string; asks: boolean } | null = null;
  private asking: number | null = null;
  /** The person went back to the page although Claude asks there: once is enough. */
  private passed: Reason | null = null;
  /** Something the page did has not worked out. It stays until the person has been in the terminal. */
  private failure: Faces["auto"] = null;
  /** The person has the keyboard in a terminal that came up by itself. */
  private hands = false;

  constructor(chosen: FaceName, private readonly counted: (why: Reason) => void = () => {}) {
    this.chosen = chosen;
  }

  get choice(): FaceName {
    return this.chosen;
  }

  /** What is true now. Called with each look, and again when `next` is over. */
  see(f: Facts, cards: Cards, now: number): void {
    if (f.state !== "asks") this.asking = null;
    else this.asking ??= now;
    const want = this.wants(f, cards, now);
    if (!want) {
      this.auto = null;
      this.passed = null;
      this.hands = false;
      return;
    }
    if (this.passed === want.reason) return;
    if (this.auto?.reason === want.reason) return;
    this.auto = want;
    this.passed = null;
    if (this.chosen === "view") this.counted(want.reason);
  }

  private wants(f: Facts, cards: Cards, now: number): Faces["auto"] {
    if (f.broken) return { reason: "broken", line: f.broken, asks: false };
    if (this.failure) return this.failure;
    if (f.state === "starting") return { reason: "starting", line: LINES.starting, asks: false };
    if (f.state !== "asks") return null;
    if (cards.ignored) return { reason: "card ignored", line: LINES.ignored, asks: true };
    if (f.card === false) return { reason: f.waitsFor ?? "no card", line: LINES.asks, asks: true };
    if (cards.here) return null;
    if (now - this.asking! >= CARD_MS) return { reason: "no card", line: LINES.asks, asks: true };
    // Not yet: what is in front stays there.
    return this.auto;
  }

  /** When to look again although nothing has happened, in ms. */
  next(now: number): number | null {
    const left = this.asking === null || this.auto || this.passed ? 0 : this.asking + CARD_MS - now;
    return left > 0 ? left : null;
  }

  now(): Face {
    if (this.chosen === "terminal") return { face: "terminal", why: null, asks: false };
    return this.auto ? { face: "terminal", why: this.auto.line, asks: this.auto.asks && !this.hands } : { face: "view", why: null, asks: false };
  }

  /** The key, or the button. Returns whether the terminal gets the keyboard. */
  toggle(): boolean {
    if (this.now().face === "view") {
      this.chosen = "terminal";
      return true;
    }
    // It came up by itself: the first press gives it the keyboard, the next one goes back.
    if (this.chosen === "view" && this.auto && !this.hands) {
      this.hands = true;
      return true;
    }
    this.chosen = "view";
    this.passed = this.failure ? null : (this.auto?.reason ?? null);
    this.failure = null;
    this.auto = null;
    this.hands = false;
    return false;
  }

  /** The person types in the terminal: it does not go away under their hands. What Claude asks at its start is over for good. */
  typed(): void {
    if (this.auto && this.auto.reason !== "starting") this.chosen = "terminal";
  }

  /** Only the terminal can say what became of something. */
  failed(reason: Reason, line: string): void {
    this.failure = { reason, line, asks: true };
    this.auto = this.failure;
    this.hands = false;
    if (this.chosen === "view") this.counted(reason);
  }

  /** The person asks for the page. */
  page(): void {
    this.chosen = "view";
  }

  /** Something needs the terminal now, and the person asked for that. */
  terminal(): void {
    this.chosen = "terminal";
  }
}
