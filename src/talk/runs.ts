// What runs now, under the box: this conversation first, then each agent, command, watcher and workflow with
// what it does. It only looks. Opening one is the matter of the Work panel. All words in it are foreign.
import { api } from "../api";
import { h } from "../dom";
import { farOf, ranFor, tasksOf, type Task } from "./lists";
import type { Facts } from "./pure";

const LOOK_MS = 4000;
/** More of them are behind one line. */
const MOST = 6;

/** Which of them stand there in so many lines, the one of the conversation and the one for the rest included. */
export function shownOf<T extends { id: string }>(all: readonly T[], lines: number, open: string | null): T[] {
  const most = all.length <= MOST && all.length < lines ? all.length : Math.min(MOST, Math.max(1, lines - 2));
  const shown = all.slice(0, most);
  const is = all.find((t) => t.id === open);
  return is && !shown.includes(is) ? [...shown.slice(0, -1), is] : shown;
}

/** What Claude calls a page that it only listens to. */
const LIVE = /^live updates for artifact\s+/i;

/** Pages that a session listens to do nothing by themselves, and there can be many: from two on they are one line. */
export function apart<T extends { name: string }>(all: readonly T[]): { work: T[]; live: T[] } {
  const live = all.filter((t) => LIVE.test(t.name));
  return live.length < 2 ? { work: [...all], live: [] } : { work: all.filter((t) => !LIVE.test(t.name)), live };
}

/** What tells them from each other: the end of the address. */
export const liveName = (name: string): string => name.replace(LIVE, "").replace(/^https?:\/\/[^/]+\/(?:\S*\/)?(?=[^/\s])/, "").trim() || name;

export interface RunsHands {
  pty: string;
  /** The page is in front, and somebody can see it. */
  front(): boolean;
  /** Null: the conversation itself. Empty: the list of all. */
  open(id: string | null): void;
  /** The one that is open in the panel. */
  current(): string | null;
  focus(): void;
  /** How high it may be, in pixels. */
  room(): number;
  /** It has come, gone or grown. */
  moved(): void;
}

export class Runs {
  readonly el = h("div", { class: "tk-runs", role: "group", "aria-label": "What runs now", hidden: true, "data-agent": "never" });
  private all: Task[] = [];
  private drawn = "";
  private timer = 0;
  private round = 0;
  private was = "";
  private facts: Facts | null = null;
  /** The pages it listens to are open to read. */
  private unfolded = false;

  constructor(private readonly hands: RunsHands) {
    this.el.addEventListener("keydown", (e) => {
      const rows = this.rows();
      const at = rows.indexOf(document.activeElement as HTMLButtonElement);
      if (at < 0 || e.metaKey || e.ctrlKey || e.altKey || !["ArrowUp", "ArrowDown"].includes(e.key)) return;
      e.preventDefault();
      const to = at + (e.key === "ArrowUp" ? -1 : 1);
      if (to < 0) hands.focus();
      else rows[Math.min(to, rows.length - 1)].focus();
    });
  }

  see(facts: Facts): void {
    this.facts = facts;
    // By the clock only while something may run. Otherwise when something has changed.
    const is = JSON.stringify([facts.state, facts.background, facts.live, facts.session]);
    if (is === this.was) return;
    this.was = is;
    this.soon(300);
  }

  /** The panel has looked by itself. */
  take(all: readonly Task[]): void {
    this.all = all.filter((t) => t.runs);
    this.draw();
    this.soon(LOOK_MS);
  }

  of(id: string): Task | null {
    return this.all.find((t) => t.id === id) ?? null;
  }

  end(): void {
    this.round++;
    window.clearTimeout(this.timer);
    this.timer = 0;
  }

  /** The keyboard goes in, to the one that is open. False: nothing is there. */
  enter(): boolean {
    if (this.el.hidden) return false;
    const rows = this.rows();
    (rows.find((b) => b.getAttribute("aria-current") === "true") ?? rows[0]).focus();
    return true;
  }

  private rows(): HTMLButtonElement[] {
    return [...this.el.querySelectorAll("button")];
  }

  private soon(ms: number): void {
    window.clearTimeout(this.timer);
    const f = this.facts;
    this.timer = !f || f.state === "ended" ? 0 : window.setTimeout(() => void this.look(), ms);
    if (f?.state === "ended" && this.all.length) (this.all = []), this.draw();
  }

  private async look(): Promise<void> {
    const mine = ++this.round;
    if (this.hands.front()) {
      try {
        const { tasks } = tasksOf(await api.talkList(this.hands.pty, "work"));
        if (mine !== this.round) return;
        this.all = tasks.filter((t) => t.runs);
      } catch {
        // An older Tether there, or no line. The panel says why, for whoever opens it.
        if (mine !== this.round) return;
        this.all = [];
      }
      this.draw();
    }
    if (this.all.length || this.facts?.background || this.facts?.state === "answers") this.soon(LOOK_MS);
  }

  draw(): void {
    const now = Date.now();
    const open = this.hands.current();
    const scale = Number(getComputedStyle(this.el).getPropertyValue("--text-scale")) || 1;
    const { work, live } = apart(this.all);
    const shown = shownOf(work, Math.floor(this.hands.room() / (20 * scale + 4)) - (live.length ? 1 : 0), open);
    const more = work.length - shown.length;
    const unfolded = this.unfolded || live.some((t) => t.id === open);
    const works = this.facts?.state === "answers";
    const rows = shown.map((t) => ({ t, far: farOf(t), says: [t.waits && "waits", ranFor(t.at, now), t.tokens && tokensOf(t.tokens)].filter(Boolean).join(" · ") }));
    const as = JSON.stringify([rows, more, open, works, unfolded, live.map((t) => [t.id, t.name])]);
    if (as === this.drawn) return;
    this.drawn = as;
    const had = this.el.contains(document.activeElement) ? (document.activeElement as HTMLElement).dataset.id : undefined;
    const was = this.el.childElementCount;
    const top = this.el.querySelector(".tk-run-live")?.scrollTop ?? 0;
    this.el.hidden = !this.all.length;
    this.el.replaceChildren(
      ...(this.all.length ? [this.row("", null, "This conversation", works ? "works" : "", "", open === null, works)] : []),
      ...rows.map(({ t, far, says }) => this.row(t.id, t.id, t.name, t.does, [far, says].filter(Boolean).join(" · "), open === t.id, !t.waits)),
      ...(more > 0 ? [this.row("more", "", `${more} more`, "", "", false, false)] : []),
      ...(live.length ? [this.fold(live.length, unfolded)] : []),
      ...(live.length && unfolded ? [h("div", { class: "tk-run-live", role: "group", "aria-label": "Live artifacts" }, live.map((t) => this.row(t.id, t.id, liveName(t.name), "", "", open === t.id, true)))] : []),
    );
    const list = this.el.querySelector(".tk-run-live");
    if (list) list.scrollTop = top;
    if (had !== undefined) (this.rows().find((b) => b.dataset.id === had) ?? this.rows()[0] ?? null)?.focus();
    if (had !== undefined && this.el.hidden) this.hands.focus();
    if (was !== this.el.childElementCount) this.hands.moved();
  }

  private fold(n: number, unfolded: boolean): HTMLElement {
    const b = this.row("live:", null, "Live artifacts", String(n), "", false, true);
    b.classList.add("tk-run-fold");
    b.setAttribute("aria-expanded", String(unfolded));
    return b;
  }

  private row(id: string, to: string | null, name: string, does: string, says: string, open: boolean, on: boolean): HTMLElement {
    const b = h(
      "button",
      { class: "tk-run", type: "button", tabIndex: id ? -1 : 0, "aria-current": open ? "true" : undefined, "data-agent": "never" },
      h("i", { class: "tk-dot" + (on ? " is-open" : " is-none"), "aria-hidden": "true" }),
      h("b", null, name),
      h("span", null, does),
      h("small", null, says),
    );
    b.dataset.id = id;
    b.addEventListener("click", (e) => {
      if (!e.isTrusted) return;
      if (id !== "live:") return this.hands.open(to);
      this.unfolded = b.getAttribute("aria-expanded") !== "true";
      this.draw();
    });
    return b;
  }
}

const tokensOf = (n: number): string => (n < 1000 ? n + " tokens" : Math.round(n / 1000) + "k tokens");
