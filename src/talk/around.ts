// The strip around the box: Claude's own lines from its terminal, which is written also while the page is in front.
// A choice in a note goes there as the person's own digit, once it is sure that it is still what they saw.
import type { Terminal } from "@xterm/xterm";
import { api } from "../api";
import { h } from "../dom";
import type { Facts, Outcome } from "./pure";
import { cut, screenOf, textOf, type Line, type Strip } from "./strip";

/** Claude redraws many times a second while it works. */
const DRAW_MS = 250;

export interface AroundHands {
  pty: string;
  term: Terminal;
  /** The page is in front, and somebody can see it. */
  front(): boolean;
  /** A card of this session is open. */
  asked(): boolean;
  /** The person speaks, and a button says how that goes. */
  speaks(): boolean;
  terminal(): void;
  /** Says it at the box, with a way to the terminal. */
  say(text: string): void;
  moved(): void;
}

/** What the button says too. A line that comes would move it away from under the finger. */
const SPEAKS = /^\W*(listening|transcribing|processing|keep holding)\W*$/i;

const WHY: Partial<Record<Outcome, string>> = {
  works: "Claude or one of its agents works and could ask you something at any moment, so that digit goes only from the terminal.",
  typed: "Something stands in Claude's own box, so the digit would be a part of it.",
  asks: "Claude asks something. Answer that first.",
  nokey: "Tether cannot see whether Claude's own box is empty, so no key goes there from here.",
  version: "Tether cannot do that with this version of Claude Code.",
  busy: "That took too long, so nothing was sent.",
  ended: "This session has ended.",
};

export class Around {
  readonly above = h("div", { class: "tk-strip", role: "note", "aria-label": "A note of Claude Code", hidden: true, "data-agent": "never" });
  readonly below = h("div", { class: "tk-strip is-below", role: "note", "aria-label": "Lines of Claude Code under its prompt", hidden: true, "data-agent": "never" });
  private timer = 0;
  private drawn = "";
  private going = false;
  private facts: Facts | null = null;
  private readonly off: { dispose(): void };

  constructor(private readonly hands: AroundHands) {
    this.off = hands.term.onWriteParsed(() => this.soon());
  }

  see(facts: Facts): void {
    this.facts = facts;
    this.soon();
  }

  /** Only while somebody looks. The next look of the page starts it again. */
  soon(): void {
    if (this.timer || !this.hands.front()) return;
    this.timer = window.setTimeout(() => ((this.timer = 0), this.draw()), DRAW_MS);
  }

  /** At once: a card has come or gone, and its buttons should not move once more for these lines. */
  now(): void {
    this.draw();
  }

  end(): void {
    this.off.dispose();
    window.clearTimeout(this.timer);
    this.timer = -1;
  }

  /** What stands under Claude's prompt now, for whoever waits for a word there. */
  footer(): string | null {
    return this.read()?.foot ?? null;
  }

  private read(): Strip | null {
    const { term } = this.hands;
    const f = this.facts;
    // What stands there then is a question, or left over from what was.
    if (!f || f.away || f.state === "asks" || f.state === "ended" || f.state === "starting") return null;
    return cut(screenOf(term.buffer.active, term.rows, getComputedStyle(this.below).getPropertyValue("--bg")));
  }

  private draw(): void {
    if (!this.hands.front()) return;
    const s = this.read();
    // The card needs the room, and it is there before the state says that Claude asks.
    const below = (this.hands.asked() ? [] : (s?.below ?? [])).filter((l) => !this.hands.speaks() || !SPEAKS.test(textOf(l)));
    const free = !this.going && !this.hands.asked();
    const f = this.facts;
    // As `send::resting` has it, which decides.
    const shut = (n: number) => f?.state === "answers" || (!!f?.agents && n !== 0);
    const as = JSON.stringify([s, below.length, free, s?.choices.map((c) => shut(c.digit))]);
    if (as === this.drawn) return;
    this.drawn = as;
    const had = this.above.contains(document.activeElement) ? (document.activeElement as HTMLElement).dataset.digit : undefined;
    const choices = s?.choices ?? [];
    const lines = (s?.above ?? []).filter((l) => !choices.length || !choices.some((c) => textOf(l).includes(`${c.digit}: ${c.says}`)));
    const away = choices.filter((c) => shut(c.digit));
    const go = h("button", { class: "btn", type: "button", "data-agent": "never" }, "Go to the terminal");
    go.addEventListener("click", (e) => e.isTrusted && this.hands.terminal());
    this.above.replaceChildren(
      ...lines.map(drawLine),
      ...(away.length ? [h("p", { class: "tk-strip-why" }, `${away.map((c) => `${c.digit}: ${c.says}`).join(", ")} ${away.length > 1 ? "go" : "goes"} only from the terminal now. ${f?.state === "answers" ? "Claude works" : "An agent may still work beside it"} and could ask you something just as you press.`)] : []),
      ...(s && choices.length ? [h("div", { class: "tk-strip-acts" }, ...choices.filter((c) => !shut(c.digit)).map((c) => {
        const b = h("button", { class: "btn", type: "button", disabled: !free, "data-agent": "never" }, `${c.digit}: ${c.says}`);
        b.dataset.digit = String(c.digit);
        b.addEventListener("click", (e) => e.isTrusted && void this.press(c.digit, s.as));
        return b;
      }), ...(away.length ? [go] : []))] : []),
    );
    this.below.replaceChildren(...below.map(drawLine));
    const was = [this.above.hidden, this.below.hidden, this.above.childElementCount, this.below.childElementCount].join();
    this.above.hidden = !this.above.childElementCount;
    this.below.hidden = !this.below.childElementCount;
    if (had !== undefined) this.above.querySelector<HTMLElement>(`[data-digit="${had}"]`)?.focus();
    if (was !== [this.above.hidden, this.below.hidden, this.above.childElementCount, this.below.childElementCount].join() || s) this.hands.moved();
  }

  private async press(digit: number, saw: string): Promise<void> {
    if (this.going) return;
    this.going = true;
    this.draw();
    try {
      const may = await api.talkDigit(this.hands.pty, digit);
      if (may.out !== "stands") return this.hands.say(WHY[may.out] ?? "Nothing was sent.");
      const now = this.read();
      if (this.hands.asked() || !now || now.as !== saw || !now.choices.some((c) => c.digit === digit)) return this.hands.say("The note has changed, so nothing was sent.");
      const { out } = await api.talkDigit(this.hands.pty, digit, may.at);
      if (out !== "sent") this.hands.say(WHY[out] ?? "Nothing says that it arrived. Look in the terminal.");
    } catch (e) {
      this.hands.say("Not sent: " + (typeof e === "string" ? e : String((e as Error)?.message ?? e)));
    } finally {
      this.going = false;
      this.draw();
    }
  }
}

/** Only text, and only colours of our own making. A wide gap is for the width of the terminal. */
function drawLine(l: Line): HTMLElement {
  return h("div", null, ...l.map((s) => {
    const el = h("span", { class: [s.bold && "is-bold", s.dim && "is-dim", s.italic && "is-italic", s.under && "is-under", s.bg && "is-turned"].filter(Boolean).join(" ") || undefined }, s.text.replace(/ {4,}/g, "   "));
    if (s.fg) el.style.color = s.fg;
    return el;
  }));
}
