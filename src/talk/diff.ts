// What was changed, in a panel at the side of the page: in this turn, in the session, or not committed yet. The
// person looks file by file, marks what they have seen, and writes to lines of it. Their words go into the box
// as one message, and only they send it. All of it is foreign text and stands there as text.
import { api } from "../api";
import { h } from "../dom";
import { asMessage, editsOf, gitOf, linesOf, markOf, noted, sameLine, type Changes, type File, type From, type Line, type Note } from "./changes";
import type { Row } from "./pure";
import { seen } from "./text";

/** What stays while another tab is in front. */
export interface Reviewed { from: From; notes: Note[]; /** by path, as it was when the person had seen it */ looked: Map<string, string> }
export const newReview = (): Reviewed => ({ from: "git", notes: [], looked: new Map() });

export interface DiffHands {
  pty: string;
  kept: Reviewed;
  rows(): readonly Row[];
  /** older messages are not on the page yet */
  earlier(): boolean;
  cwd(): string | null;
  /** False: something else stands in the box. */
  draft(text: string): boolean;
  terminal(line?: string): void;
  focus(): void;
  moved(): void;
}

const FROM: [From, string, string][] = [
  ["turn", "This turn", "Claude's own edits since your last message. What a command or an agent changed is not here; Not committed has that."],
  ["session", "Session", "Claude's own edits in this session, one after the other. What a command or an agent changed is not here; Not committed has that."],
  ["git", "Not committed", "All that is not committed in this project, whoever changed it."],
];
const HOW: Record<File["how"], string> = { changed: "", new: "new", deleted: "deleted", conflict: "conflict" };
/** Longer ones are folded at first, and so are all once so many lines are open. */
const OPEN = 300;
const OPEN_ALL = 1500;

const errText = (e: unknown): string => (e instanceof Error ? e.message : String(e));
const countOf = (f: File): number => f.parts.reduce((n, p) => n + p.lines.length, 0);

export class Diff {
  readonly el = h("section", { class: "tk-side tk-changes", tabIndex: -1, "aria-label": "Changes", "data-agent": "never", hidden: true });
  private readonly pick = h("div", { class: "tk-from", role: "group", "aria-label": "Which changes" });
  private readonly note = h("p", { class: "tk-warn", role: "status" });
  private readonly inside = h("div", { class: "tk-side-in selectable" });
  private readonly foot = h("div", { class: "tk-side-foot", hidden: true });
  private round = 0;
  private now: Changes | null = null;
  /** What the person has folded or unfolded themselves, by path. */
  private readonly folds = new Map<string, boolean>();

  constructor(private readonly hands: DiffHands) {
    const shut = this.button("×", () => this.shut(), "tk-quiet", { title: "Close (Esc)", "aria-label": "Close" });
    const again = this.button("Look again", () => void this.look(), "tk-quiet");
    this.el.append(h("div", { class: "tk-sheet-head" }, h("h2", null, "Changes"), again, shut), this.pick, this.note, this.inside, this.foot);
    this.el.addEventListener("keydown", (e) => this.key(e));
  }

  get isOpen(): boolean {
    return !this.el.hidden;
  }

  show(): void {
    if (!this.isOpen) {
      this.el.hidden = false;
      this.hands.moved();
      void this.look();
    }
    this.el.focus({ preventScroll: true });
  }

  shut(): void {
    if (!this.isOpen) return;
    const had = this.el.contains(document.activeElement);
    this.round++;
    this.el.hidden = true;
    this.now = null;
    this.inside.replaceChildren();
    this.hands.moved();
    if (had) this.hands.focus();
  }

  /** Out of a comment first. What was begun is not thrown away by it. */
  escape(): void {
    const at = document.activeElement;
    const line = at instanceof HTMLTextAreaElement && this.inside.contains(at) ? at.closest(".tk-note")?.previousElementSibling : null;
    if (line instanceof HTMLElement) line.focus({ preventScroll: true });
    else this.shut();
  }

  // -------------------------------------------------------------- looking

  private async look(): Promise<void> {
    const mine = ++this.round;
    const { from } = this.hands.kept;
    this.note.textContent = "";
    this.drawPick();
    if (from !== "git") {
      this.now = { git: true, files: editsOf(this.hands.rows(), from === "turn", this.hands.cwd()), more: 0 };
      return this.draw();
    }
    if (!this.now) this.inside.replaceChildren(h("p", null, "One moment."));
    try {
      const got = gitOf(await api.talkList(this.hands.pty, "diff"));
      if (mine !== this.round) return;
      if (!got) throw new Error("Tether cannot read what git says.");
      this.now = got;
      this.draw();
    } catch (e) {
      if (mine !== this.round) return;
      this.now = null;
      this.foot.hidden = !this.hands.kept.notes.length;
      this.inside.replaceChildren(h("p", null, seen(errText(e))), this.toTerminal());
    }
  }

  private drawPick(): void {
    const { kept } = this.hands;
    this.pick.replaceChildren(...FROM.map(([id, label]) => this.button(label, () => {
      if (kept.from === id) return;
      kept.from = id;
      this.now = null;
      this.folds.clear();
      void this.look();
      this.pick.querySelector<HTMLElement>('[aria-pressed="true"]')?.focus({ preventScroll: true });
    }, "tk-choice", { "aria-pressed": String(kept.from === id) })));
  }

  private draw(): void {
    const { kept } = this.hands;
    const { git, files, more } = this.now!;
    const top = this.inside.scrollTop;
    const about = FROM.find(([id]) => id === kept.from)![2];
    const none = !git ? "This folder is no git project, so nobody can say what is not committed. This turn and Session show Claude's own edits." : kept.from === "git" ? "Everything is committed." : "Claude has edited no file " + (kept.from === "turn" ? "since your last message." : "in what this page shows.");
    let open = 0;
    this.inside.replaceChildren(
      ...(files.length ? [h("p", null, about), h("p", { class: "tk-faint" }, "J and K go from line to line, C writes to one, Space marks a file as looked at.")] : [h("p", null, none)]),
      ...(kept.from === "session" && this.hands.earlier() ? [h("p", null, "Older messages are not loaded yet, so their edits are missing here. Scroll up in the page, then look again.")] : []),
      ...files.map((f) => {
        const n = countOf(f);
        const wide = n <= OPEN && open + n <= OPEN_ALL && !this.isLooked(f);
        if (wide) open += n;
        return this.file(f, this.folds.get(f.path) ?? wide);
      }),
      ...this.lost(files),
      ...(more ? [h("p", null, `${more} more ${more === 1 ? "file is" : "files are"} not named here.`)] : []),
      this.toTerminal(),
    );
    this.inside.scrollTop = top;
    this.drawFoot();
  }

  private isLooked(f: File): boolean {
    return this.hands.kept.looked.get(this.hands.kept.from + " " + f.path) === markOf(f);
  }

  // -------------------------------------------------------------- one file

  private file(f: File, open: boolean): HTMLElement {
    const lines = h("div", { class: "tk-diff" });
    const el = h("div", { class: "tk-file" });
    const fold = this.button("", () => unfold(!isOpen, true), "tk-file-name", { "data-go": "", title: seen(f.path) });
    fold.append(h("span", null, seen(f.path)), h("em", null, [HOW[f.how], f.plus || f.minus ? `+${f.plus} −${f.minus}` : ""].filter(Boolean).join(" · ")));
    const mark = h("input", { type: "checkbox", checked: this.isLooked(f) });
    let isOpen = false;
    let made = false;
    const unfold = (on: boolean, own = false) => {
      isOpen = on;
      if (own) this.folds.set(f.path, on);
      // A long list is made only once somebody wants to see it.
      if (on && !made) {
        made = true;
        lines.append(...this.lines(f));
      }
      lines.hidden = !on;
      fold.setAttribute("aria-expanded", String(on));
    };
    const look = (on: boolean) => {
      const { looked, from } = this.hands.kept;
      if (on) looked.set(from + " " + f.path, markOf(f));
      else looked.delete(from + " " + f.path);
      mark.checked = on;
      el.classList.toggle("is-looked", on);
      if (on && lines.contains(document.activeElement)) fold.focus();
      unfold(!on, true);
    };
    mark.addEventListener("change", () => look(mark.checked));
    el.addEventListener("tk-look", () => look(!mark.checked));
    el.classList.toggle("is-looked", mark.checked);
    el.append(h("div", { class: "tk-file-head" }, fold, h("label", null, mark, "Looked at")), lines);
    unfold(open);
    return el;
  }

  private lines(f: File): Node[] {
    const out: Node[] = [];
    f.parts.forEach((p, i) => {
      if (i) out.push(h("div", { class: "tk-gap", "aria-hidden": "true" }, "⋯"));
      for (const l of linesOf(p)) out.push(...this.line(f, l));
    });
    if (f.why) out.push(h("p", { class: "tk-faint" }, seen(f.why)));
    return out;
  }

  private line(f: File, l: Line): Node[] {
    const says = l.sign === "+" ? "new" : l.sign === "-" ? "gone" : "";
    const el = h("div", { class: "tk-line" + (says && " is-" + says), tabIndex: -1 }, h("i", { "aria-hidden": "true" }, l.at || ""), h("b", null, l.sign === " " ? " " : l.sign), h("span", null, seen(l.text) || " "));
    if (l.sign === "\\") return [el];
    el.dataset.go = "";
    const at = { path: f.path, at: l.at, sign: l.sign, line: l.text };
    const write = () => {
      if (el.nextElementSibling?.classList.contains("tk-note")) return el.nextElementSibling.querySelector("textarea")?.focus();
      const form = this.form(el, at);
      el.after(form);
      form.querySelector("textarea")!.focus();
    };
    el.addEventListener("tk-write", write);
    // A press on the number. One on the words may be the beginning of a copy.
    el.firstElementChild!.addEventListener("click", (e) => e.isTrusted && write());
    (el.firstElementChild as HTMLElement).title = "Write to this line (C)";
    return this.hands.kept.notes.some((n) => sameLine(n, at)) ? [el, this.form(el, at)] : [el];
  }

  // -------------------------------------------------------------- comments

  private form(line: HTMLElement, at: Omit<Note, "text">): HTMLElement {
    const { kept } = this.hands;
    const field = h("textarea", { class: "tk-field", rows: 2, "aria-label": `Your comment on line ${at.at}`, placeholder: "Your comment on this line" });
    field.value = kept.notes.find((n) => sameLine(n, at))?.text ?? "";
    const el = h("div", { class: "tk-note" }, field);
    // Each word counts as it is written: nothing is lost by a press elsewhere.
    field.addEventListener("input", () => {
      kept.notes = noted(kept.notes, { ...at, text: field.value });
      this.drawFoot();
    });
    field.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" || e.shiftKey || e.isComposing || !e.isTrusted) return;
      e.preventDefault();
      line.focus({ preventScroll: true });
    });
    field.addEventListener("blur", () => !field.value.trim() && el.remove());
    return el;
  }

  /** Their lines are not here: they were changed since, or belong to other changes. */
  private lost(files: readonly File[]): Node[] {
    const { kept } = this.hands;
    const here = (n: Note) => files.some((f) => f.path === n.path && f.parts.some((p) => linesOf(p).some((l) => sameLine(n, { path: f.path, at: l.at, sign: l.sign, line: l.text }))));
    const all = kept.notes.filter((n) => !here(n));
    if (!all.length) return [];
    return [h("p", null, "Your comments on lines that are not shown here:"), ...all.map((n) => {
      const el: HTMLElement = h("div", { class: "tk-task" }, h("b", null, seen(`${n.path}:${n.at}`)), h("code", null, seen(n.line)), h("div", null, n.text), h("div", { class: "tk-acts" }, this.button("Take it away", () => {
        kept.notes = kept.notes.filter((o) => o !== n);
        el.remove();
        this.drawFoot();
        this.el.focus({ preventScroll: true });
      }, "tk-quiet")));
      return el;
    })];
  }

  private drawFoot(): void {
    const { kept } = this.hands;
    const n = kept.notes.length;
    this.foot.hidden = !n;
    if (!n) return this.foot.replaceChildren();
    this.foot.replaceChildren(h("div", { class: "tk-acts" },
      this.button(n === 1 ? "Put 1 comment in the box" : `Put ${n} comments in the box`, () => this.give(), "btn"),
      h("span", { class: "tk-faint" }, n === 1 ? "You send it from there." : "You send them from there."),
    ));
  }

  private give(): void {
    const { kept } = this.hands;
    if (!this.hands.draft(asMessage(kept.notes))) return void (this.note.textContent = "Something stands in the box already. Send it or take it out first; your comments stay here.");
    kept.notes = [];
    this.shut();
    this.hands.focus();
  }

  // -------------------------------------------------------------- keys and pieces

  private key(e: KeyboardEvent): void {
    const at = e.target as HTMLElement;
    if (!e.isTrusted || e.metaKey || e.ctrlKey || e.altKey || at.matches("input, textarea")) return;
    const on = at.closest<HTMLElement>("[data-go]");
    const k = e.key.toLowerCase();
    if (k === "j" || k === "k") {
      const all = [...this.inside.querySelectorAll<HTMLElement>("[data-go]")].filter((x) => x.offsetParent);
      const i = on ? all.indexOf(on) : -1;
      const to = i < 0 ? all[0] : all[i + (k === "j" ? 1 : -1)];
      to?.focus({ preventScroll: true });
      to?.scrollIntoView({ block: "nearest" });
    } else if (k === "c" && on?.classList.contains("tk-line")) on.dispatchEvent(new CustomEvent("tk-write"));
    else if (k === " " && on && !e.repeat) on.closest(".tk-file")!.dispatchEvent(new CustomEvent("tk-look"));
    else return;
    e.preventDefault();
  }

  /** Only a press of the person's own does something. */
  private button(label: string, run: () => void, cls: string, more: Record<string, unknown> = {}): HTMLButtonElement {
    const b = h("button", { class: cls, type: "button", ...more }, label);
    b.addEventListener("click", (e) => e.isTrusted && run());
    return b;
  }

  private toTerminal(): HTMLElement {
    return h("div", { class: "tk-acts" }, this.button("Look in the terminal", () => this.hands.terminal("/diff"), "tk-quiet"));
  }
}
