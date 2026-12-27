// What runs beside a session, in a panel at the side of its page: what each has given so far, a word to an
// agent, and Stop for one of them. It only looks until the person presses something, and says that one was
// stopped only once Claude has said so. All words in it are foreign and stand there as text.
import { api } from "../api";
import { h } from "../dom";
import { onlyStill } from "../ui/still";
import { gaveOf, saysOf, tasksOf, type Gave, type Task } from "./lists";
import { blocks, type Block } from "./pure";
import { seen } from "./text";

/** So often it is looked at again while it is open. */
const LIST_MS = 3000;

export interface WorkHands {
  pty: string;
  draw(b: Block): HTMLElement;
  terminal(line?: string): void;
  focus(): void;
  /** It has come, or gone: the page beside it has another width. */
  moved(): void;
  /** The page is in front, and somebody can see it. */
  front(): boolean;
  /** What there is, as it was seen just now, and the one that is read. */
  seen(all: readonly Task[]): void;
}

const errText = (e: unknown): string => (e instanceof Error ? e.message : String(e));

export class Work {
  readonly el = h("section", { class: "tk-side", tabIndex: -1, "aria-label": "Work", "data-agent": "never", hidden: true });
  private readonly title = h("h2", null, "Work");
  private readonly back = this.button("‹ All", () => this.toList(), "tk-quiet", { title: "All that runs (Esc)" });
  private readonly note = h("p", { class: "tk-warn", role: "status" });
  private readonly inside = h("div", { class: "tk-side-in selectable" });
  private readonly write = h("textarea", { class: "tk-field", rows: 2, "aria-label": "A message to this agent", placeholder: "Write to this agent" });
  private readonly send = this.button("Send", () => void this.tell(), "btn");
  private readonly foot = h("div", { class: "tk-side-foot", hidden: true }, this.write, h("div", { class: "tk-acts" }, this.send, h("span", { class: "tk-faint" }, "The agent reads this as a message from the session that leads it, not from you.")));
  private readonly settle: () => void;
  private all: Task[] = [];
  private can = false;
  /** The one that is read, and an agent of it when it is a workflow. */
  private at: { id: string; agent: string | null; name: string } | null = null;
  private drawn = "";
  private timer = 0;
  private round = 0;
  /** A message is on its way. */
  private telling = false;
  /** What was just told to stop. */
  private readonly stopping = new Set<string>();
  /** The ones that have ended are unfolded. */
  private ended = false;

  constructor(private readonly hands: WorkHands) {
    const shut = this.button("×", () => this.shut(), "tk-quiet", { title: "Close (Esc)", "aria-label": "Close" });
    this.el.append(h("div", { class: "tk-sheet-head" }, this.back, this.title, shut), this.note, this.inside, this.foot);
    this.settle = onlyStill(this.inside, "button");
    this.write.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" || e.shiftKey || e.isComposing || !e.isTrusted) return;
      e.preventDefault();
      void this.tell();
    });
  }

  get isOpen(): boolean {
    return !this.el.hidden;
  }

  toggle(): void {
    if (this.isOpen) this.shut();
    else this.show();
  }

  show(): void {
    if (!this.isOpen) {
      this.el.hidden = false;
      this.toList();
      this.hands.moved();
    }
    this.el.focus({ preventScroll: true });
  }

  /** The one that is read; null when the panel is shut or shows them all. */
  get current(): string | null {
    return this.at?.id ?? null;
  }

  /** Straight to one of them. */
  open(t: Task): void {
    if (!t.reads) return this.show();
    if (!this.isOpen) {
      this.el.hidden = false;
      this.hands.moved();
    }
    this.go({ id: t.id, agent: null, name: t.name });
    this.el.focus({ preventScroll: true });
  }

  shut(): void {
    if (!this.isOpen) return;
    const had = this.el.contains(document.activeElement);
    this.round++;
    window.clearTimeout(this.timer);
    this.el.hidden = true;
    this.at = null;
    this.write.value = "";
    this.hands.moved();
    if (had) this.hands.focus();
  }

  /** One step back, and out of it at last. */
  escape(): void {
    if (this.at) this.toList();
    else this.shut();
  }

  // -------------------------------------------------------------- looking

  private toList(): void {
    const from = this.at;
    // From an agent of a workflow back to the workflow.
    this.go(from?.agent ? { id: from.id, agent: null, name: this.nameOf(from.id) } : null);
    this.el.focus({ preventScroll: true });
  }

  private go(at: Work["at"]): void {
    this.at = at;
    this.drawn = "";
    this.write.value = "";
    this.note.textContent = "";
    this.back.hidden = !at;
    this.title.textContent = at ? at.name : "Work";
    this.foot.hidden = true;
    // The button that was pressed goes with it, and a key after that is still one for this panel.
    if (this.el.contains(document.activeElement)) this.el.focus({ preventScroll: true });
    this.inside.replaceChildren(h("p", null, "One moment."));
    // Which one is open stands under the box too.
    this.hands.moved();
    void this.look();
  }

  private nameOf(id: string): string {
    const t = this.all.find((x) => x.id === id);
    return t ? t.name : "";
  }

  private async look(): Promise<void> {
    const mine = ++this.round;
    window.clearTimeout(this.timer);
    if (this.hands.front()) {
      try {
        const now = tasksOf(await api.talkList(this.hands.pty, "work"));
        if (mine !== this.round) return;
        [this.all, this.can] = [now.tasks, now.can];
        this.hands.seen(this.all);
        const at = this.at;
        if (at) {
          const gave = gaveOf(await api.talkTask(this.hands.pty, at.id, { act: "read", ...(at.agent ? { agent: at.agent } : {}) }));
          if (mine !== this.round) return;
          this.drawOne(gave);
        } else this.drawList();
      } catch (e) {
        if (mine !== this.round) return;
        this.put(errText(e), () => [h("p", null, seen(errText(e))), this.toTerminal()]);
        this.drawFoot();
      }
    }
    if (this.isOpen) this.timer = window.setTimeout(() => void this.look(), LIST_MS);
  }

  /** Draws only what is new, and leaves the keyboard and the place where they were. */
  private put(as: string, make: () => (Node | string | false | null)[]): void {
    if (as === this.drawn) return;
    const first = !this.drawn;
    this.drawn = as;
    const el = this.inside;
    const key = (document.activeElement as HTMLElement | null)?.dataset?.key;
    const had = el.contains(document.activeElement);
    const end = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
    const at = el.scrollTop;
    el.replaceChildren(...make().filter((x): x is Node | string => !!x));
    this.settle();
    el.scrollTop = this.at && (first || end) ? el.scrollHeight : first ? 0 : at;
    if (had) (([...el.querySelectorAll<HTMLElement>("[data-key]")].find((b) => b.dataset.key === key && !(b as HTMLButtonElement).disabled) ?? this.el).focus({ preventScroll: true }));
  }

  // -------------------------------------------------------------- the list

  private drawList(): void {
    const now = Date.now();
    const runs = this.all.filter((t) => t.runs);
    const over = this.all.filter((t) => !t.runs);
    const as = JSON.stringify([this.all.map((t) => [t, saysOf(t, now)]), this.can, [...this.stopping]]);
    this.put(as, () => {
      const fold = h("details", { open: this.ended }, h("summary", null, `Ended (${over.length})`), ...over.map((t) => this.row(t, now)));
      fold.addEventListener("toggle", () => (this.ended = fold.open));
      return [
        !runs.length && h("p", null, "Nothing runs beside this session now."),
        ...runs.map((t) => this.row(t, now)),
        runs.length > 0 && !this.can && h("p", null, "The live link to this session is not there now, so one can only be stopped in the terminal."),
        over.length > 0 && fold,
        this.toTerminal(),
      ];
    });
  }

  private row(t: Task, now: number): HTMLElement {
    const open = t.reads && this.button({ command: "Output", watcher: "What it has said", agent: "Conversation", workflow: "Its agents", other: "Look" }[t.what], () => this.go({ id: t.id, agent: null, name: t.name }), "tk-quiet", { "data-key": "open " + t.id, "aria-label": "Open: " + t.name });
    const goes = this.stopping.has(t.id);
    const stop = t.runs && !t.inside && this.can && this.button(goes ? "Stopping" : "Stop", () => void this.stop(t), "btn", { "data-key": "stop " + t.id, "aria-label": "Stop: " + t.name, disabled: goes });
    return h(
      "div",
      { class: "tk-task" },
      h("div", null, h("i", { class: "tk-dot" + (t.runs ? " is-open" : t.how === "failed" ? " is-failed" : " is-none"), "aria-hidden": "true" }), h("b", null, t.name)),
      h("small", null, saysOf(t, now)),
      t.runs && t.does && h("small", null, "Now: " + t.does),
      t.command && t.command !== t.name && h("code", null, t.command),
      h("div", { class: "tk-acts" }, stop, open, stop && t.what === "agent" && h("span", { class: "tk-faint" }, "Claude will answer to this.")),
    );
  }

  private async stop(t: Task): Promise<void> {
    if (this.stopping.has(t.id)) return;
    this.stopping.add(t.id);
    this.note.textContent = "";
    this.drawList();
    const says = await api.talkTask(this.hands.pty, t.id, { act: "stop" }).then((v) => (v === "stopped" ? `Stopped: ${t.name}` : `${t.name}: Claude did not confirm that it was stopped.`), (e: unknown) => `${t.name}: ${seen(errText(e))}`);
    this.stopping.delete(t.id);
    if (!this.isOpen) return;
    this.note.textContent = says;
    void this.look();
  }

  // -------------------------------------------------------------- one of them

  private drawOne(gave: Gave): void {
    const at = this.at!;
    const t = this.all.find((x) => x.id === at.id);
    this.put(JSON.stringify(gave), () => {
      if (gave.agents) {
        return [
          !gave.agents.length && h("p", null, "None of its agents has begun yet."),
          ...gave.agents.map((a) => h("div", { class: "tk-task" }, h("b", null, a.name), h("div", { class: "tk-acts" }, this.button("Conversation", () => this.go({ id: at.id, agent: a.id, name: a.name }), "tk-quiet", { "data-key": "agent " + a.id, "aria-label": "Conversation: " + a.name })))),
          gave.cut && h("p", null, "Only the newest are here."),
        ];
      }
      if (gave.rows) {
        const all = blocks(gave.rows);
        return [gave.cut && h("p", null, "This is the end of it."), !all.length && h("p", null, "It has said nothing yet."), ...all.map((b) => this.hands.draw(b))];
      }
      const watches = t?.what === "watcher";
      const about = watches ? "A watcher has no output file. This is what it has told Claude" + (gave.cut ? " lately." : ".") : gave.cut ? "The end of what it has printed:" : "";
      return [about && h("p", null, about), gave.text ? h("pre", { class: "tk-pre" }, seen(gave.text)) : h("p", null, watches ? "Nothing yet." : "It has printed nothing yet.")];
    });
    this.drawFoot();
  }

  private drawFoot(): void {
    const t = this.at && !this.at.agent ? this.all.find((x) => x.id === this.at!.id) : null;
    // What was begun stays, also when the agent has just ended.
    this.foot.hidden = t?.what !== "agent" || t.inside || !this.can || (!t.runs && !this.write.value);
    this.send.disabled = !t?.runs || this.telling;
  }

  private async tell(): Promise<void> {
    const at = this.at;
    const text = this.write.value.trim();
    if (!at || at.agent || !text || this.send.disabled) return;
    this.telling = this.send.disabled = this.write.readOnly = true;
    this.note.textContent = "";
    const why = await api.talkTask(this.hands.pty, at.id, { act: "tell", text }).then((v) => (v === "told" ? "" : "Claude did not take the message."), (e: unknown) => seen(errText(e)));
    this.telling = this.write.readOnly = false;
    if (this.at !== at) return this.drawFoot();
    this.note.textContent = why || "Sent. The agent reads it after its next step.";
    if (!why) this.write.value = "";
    void this.look();
  }

  // -------------------------------------------------------------- pieces

  /** Only a press of the person's own does something. */
  private button(label: string, run: () => void, cls: string, more: Record<string, unknown> = {}): HTMLButtonElement {
    const b = h("button", { class: cls, type: "button", ...more }, label);
    b.addEventListener("click", (e) => e.isTrusted && run());
    return b;
  }

  private toTerminal(): HTMLElement {
    return h("div", { class: "tk-acts" }, this.button("Look in the terminal", () => this.hands.terminal("/tasks"), "tk-quiet", { "data-key": "terminal" }));
  }
}

