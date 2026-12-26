// Where the person writes to a session: the box, what waits until Claude has finished, and Stop.
import { h } from "../dom";
import { IS_MAC, mainKey } from "../platform";
import type { Facts } from "./pure";
import type { Queue } from "./queue";

export interface BoxHands {
  send(text: string): void;
  stop(): void;
}

const LATER = IS_MAC ? "⌘⏎" : "Ctrl+Shift+⏎";
/** A box of more lines scrolls. */
const MOST_PX = 240;

export class Box {
  readonly el: HTMLElement;
  private readonly field = h("textarea", { class: "tk-write", placeholder: "Message Claude", "aria-label": "Message Claude" });
  private readonly note = h("div", { class: "tk-note-line", role: "status", hidden: true });
  private readonly list = h("div", { class: "tk-waiting", hidden: true });
  private readonly hint = h("span", { class: "tk-faint" });
  private readonly go = h("button", { class: "btn btn-primary", type: "button", "data-agent": "never" }, "Send");
  private readonly stopIt = h("button", { class: "btn", type: "button", "data-agent": "never", hidden: true, title: "Stop this answer (Esc)" }, "Stop");
  private busy = false;
  private facts: Facts | null = null;
  private shown = "";

  constructor(private readonly queue: Queue, private readonly hands: BoxHands, private readonly changed: () => void) {
    this.field.rows = 1;
    this.field.value = queue.kept.draft;
    this.field.addEventListener("input", () => this.keep());
    this.field.addEventListener("keydown", (e) => this.key(e));
    // A button that goes away with its press leaves the keyboard here.
    this.go.addEventListener("click", () => (this.focus(), this.send(false)));
    this.stopIt.addEventListener("click", () => (this.focus(), hands.stop()));
    this.el = h("div", { class: "tk-box", "data-agent": "never" }, this.list, this.note, h("div", { class: "tk-field-box" }, this.field, h("div", { class: "tk-box-foot" }, this.hint, this.stopIt, this.go)));
    queue.box = (text) => {
      this.field.value = text;
      this.fit();
      this.changed();
    };
    this.draw();
  }

  focus(): void {
    this.field.focus({ preventScroll: true });
  }

  /** Puts words into the box, where the mark stands. They are not sent. */
  put(text: string): void {
    this.field.setRangeText(text, this.field.selectionStart, this.field.selectionEnd, "end");
    this.keep();
  }

  private keep(): void {
    this.queue.write(this.field.value);
    this.fit();
    this.changed();
  }

  /** A line above the box, with what can be done about it. */
  say(text: string, ...acts: [string, () => void][]): void {
    this.note.hidden = !text;
    this.note.replaceChildren(text, ...acts.map(([label, run]) => this.small(label, "", () => {
      this.say("");
      run();
    })));
  }

  see(facts: Facts | null): void {
    this.facts = facts;
    this.busy = this.queue.going;
    this.draw();
  }

  private small(label: string, title: string, run: () => void): HTMLElement {
    const b = h("button", { class: "tk-quiet", type: "button", title, "data-agent": "never" }, label);
    b.addEventListener("click", () => (this.focus(), run()));
    return b;
  }

  private key(e: KeyboardEvent): void {
    if (e.isComposing) return;
    if (e.key === "j" && e.ctrlKey && !e.metaKey && !e.shiftKey && !e.altKey) {
      e.preventDefault();
      this.put("\n");
    } else if (e.key === "Enter") {
      const later = IS_MAC ? e.metaKey : e.ctrlKey && e.shiftKey;
      // A new line, and the key of "at once", which there is not yet.
      if (!later && (e.shiftKey || e.altKey || mainKey(e) || e.ctrlKey)) return;
      e.preventDefault();
      if (!e.repeat) this.send(later);
    }
  }

  private send(later: boolean): void {
    const text = this.field.value;
    if (!text.trim() || this.busy || this.off) return;
    this.say("");
    if (later && this.facts?.state !== "prompt") {
      this.queue.add(text);
      this.queue.sent(text);
      this.draw();
    } else this.hands.send(text);
  }

  /** Its height is that of its text. */
  fit(): void {
    this.field.style.height = "auto";
    this.field.style.height = Math.min(MOST_PX, this.field.scrollHeight) + "px";
    this.go.disabled = this.busy || !this.field.value.trim() || this.off;
  }

  /** Nothing can be sent now. What is written stays. */
  private get off(): boolean {
    return this.facts?.state === "ended" || !!this.facts?.away;
  }

  private draw(): void {
    const s = this.facts?.state;
    const { all, held } = this.queue;
    const as = JSON.stringify([s, this.facts?.live, this.facts?.away, this.busy, held, all]);
    if (as === this.shown) return;
    this.shown = as;
    this.stopIt.hidden = s !== "answers" || !!this.facts?.away;
    const next = s === "answers" && this.facts?.live;
    this.go.textContent = this.busy ? "Sending" : (s === "answers" && !next) || s === "asks" ? "When finished" : "Send";
    this.hint.textContent = this.facts?.away ? "No line to the other computer. What you write stays here." : next ? `⏎ Claude reads it next · ${LATER} when finished` : s === "answers" ? `⏎ or ${LATER}: sent when Claude has finished` : s === "asks" ? "Sent after your answer" : s === "ended" ? "This session has ended" : "⇧⏎ for a new line";
    this.list.hidden = !all.length;
    const act = (label: string, title: string, run: () => void) => this.small(label, title, () => {
      run();
      this.draw();
    });
    this.list.replaceChildren(
      h("div", { class: "tk-waiting-head" }, held ? "Not sent" : s === "asks" ? "Sent after your answer" : "Sent when Claude has finished", held && act("Send now", "One after the other, each time Claude has finished", () => this.queue.hold(false))),
      ...all.map((w, i) =>
        h("div", { class: "tk-wait" }, h("span", null, w.text), i > 0 && act("↑", "Before the one above", () => this.queue.up(w.id)), act("Change", "Back into the box", () => {
          const text = this.queue.take(w.id);
          if (text === null) return;
          this.put((this.field.value.trim() ? "\n" : "") + text);
          this.focus();
        }), act("Remove", "It is not sent", () => void this.queue.take(w.id))),
      ),
    );
    this.fit();
  }
}
