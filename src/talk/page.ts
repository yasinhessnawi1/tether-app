// One session as a page, in the same pane as its terminal. It reads while it is in front, and nothing
// it shows is ever answered, sent or opened without the person's own click.
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api } from "../api";
import type { AppCtx } from "../ctx";
import { clear, h, isAbsolute, joinPath, slashes } from "../dom";
import { Around } from "./around";
import { Voice } from "./voice";
import { folder, isWritten, type Ask } from "../notch/pure";
import { IS_MAC, appKeys, mainKey } from "../platform";
import { machineName } from "../names";
import type { FrontTab } from "../terminal/tabs";
import { hush, marked } from "../say";
import { DROPPED, type Dropped } from "../terminal/term";
import { icon } from "../ui/icons";
import { onlyStill } from "../ui/still";
import { who } from "../ui/who";
import { highlightCode, sanitized } from "../viewer/markdown";
import { goesOn, type Cut } from "./back";
import { Box, type Saying } from "./box";
import { card, count } from "./cards";
import { cardIs, type Values } from "./form";
import type { Who } from "./left";
import { draw, words as asWords, type Hands } from "./draw";
import { Faces } from "./face";
import { asText, atOnce, folderOf, nowOf, ranThere, saidOf, type Now } from "./lists";
import { Panels, type Beside } from "./panels";
import { above, blocks, emptyText, found, grown, isAtEnd, isAway, isLive, liveRows, since, stamp, stateWord, unknowns, unsure, type Block, type Facts, type Live, type Outcome, type Row, type Seen } from "./pure";
import { Queue, type Waiting } from "./queue";
import { isHere, maker, seen, wordsOf, type Goes } from "./text";
import { Runs } from "./runs";
import { Diff, type Reviewed } from "./diff";
import { Work } from "./work";

const KEY = IS_MAC ? "⌘J" : "Ctrl+Shift+J";
/** While Claude works its transcript is read this often. */
const LOOK_MS = 1000;
/** And while it rests. */
const SLOW_MS = 2000;
/** Claude's own file says it a moment after the terminal does. */
const AFTER_MS = [250, 1200];
/** With the mod Claude's words are fetched this often, and once more when it is quiet: a row takes a moment. */
const STIR_MS = 80;
const CALM_MS = 300;
/** Drawn at most ten times a second. */
const DRAW_MS = 100;
/** The paired machine did not answer: it is asked again. */
const LINE_MS = 3000;

const words = (t: string): string => t.replace(/\s+/g, " ").trim();
const says = (r: Row, text: string): boolean => r.kind === "person" && words(r.text ?? "") === words(text);
const errText = (e: unknown): string => (e instanceof Error ? e.message : String(e));
const text = maker(highlightCode);
/** Without the colours of code: for what is only looked through. */
const bare = maker();
const html = (t: string): DocumentFragment => sanitized(text.html(t));

/** What stays of a page while another tab is in front. */
export interface Kept {
  faces: Faces;
  /** the last block when the person left */
  last: string | null;
  unfolded: Set<string>;
  /** what they have written and not sent */
  queue: Queue;
  /** what Claude has and has not read yet */
  handed: string[];
  /** sent while the line broke: it may have arrived. `knew`: the same words that were said before. */
  unsure: { text: string; knew: string[] } | null;
  /** the terminal it was seen in last */
  pty: string;
  /** what the person has put into the cards that are open, by the number of their question */
  forms: Map<number, Values>;
  /** questions beside the talk, with their answers */
  besides: Beside[];
  /** what they have looked at of the changes, and written to them */
  review: Reviewed;
  /** the person went back, and has said nothing since */
  cut: Cut | null;
  who: Who | null;
  /** the session that was asked for words of an earlier tab */
  asked: string | null;
  /** Whose page it is, once that is known. What it says is for the person: something of an earlier tab came back. */
  is(who: Who): string;
  /** The person sees the page, or the terminal in its place. Also after they have gone to another tab. */
  paged(on: boolean): void;
}

export const LOST = "Nothing says that your message arrived. Look whether it stands in Claude's box here.";

export class TalkPage {
  readonly el: HTMLElement;
  private readonly name = h("strong");
  private readonly where = h("span", { class: "tk-where" });
  private readonly state = h("span", { class: "tk-state", role: "status" });
  private readonly col = h("div", { class: "tk-col" });
  private readonly nowLine = h("div", { class: "tk-now-line" });
  /** What Claude has and has not read. */
  private readonly nextUp = h("div");
  private nextIs = "";
  private readonly now = h("div", { class: "tk-now", hidden: true }, this.nowLine, this.nextUp);
  /** Where the talk ends since the person went back. */
  private readonly ends = h("div", { class: "tk-ends", role: "status", "data-agent": "never", hidden: true });
  private readonly room = h("div", { "aria-hidden": "true" });
  private readonly scroller: HTMLElement;
  /** In place of a conversation: why there is none. */
  private readonly none = h("div", { class: "tk-empty", role: "status", hidden: true });
  /** Text comes in blocks: why, and what the person can do about it. */
  private readonly blocky = h("details", { class: "tk-blocks", "data-agent": "never", hidden: true });
  private blockyIs = "";
  /** It was drawn, and was not in front since. */
  private unseen = false;
  private readonly below = h("button", { class: "btn tk-below", type: "button", hidden: true, title: "More below", "aria-label": "More below" }, icon("down"));
  private readonly cards = h("div", { class: "tk-cards" });
  private readonly box: Box;
  private readonly panels: Panels;
  /** What runs beside it, at the side. */
  private readonly work: Work;
  private readonly diff: Diff;
  /** The same in short, under the box. */
  private readonly runs: Runs;
  /** Claude's own lines around its prompt. */
  private readonly around: Around;
  private readonly voice: Voice;
  private readonly toWork = h("button", { class: "tk-quiet tk-to-work", type: "button", "data-agent": "never", "aria-expanded": "false" }, "Work");
  private readonly toDiff = h("button", { class: "tk-quiet", type: "button", "data-agent": "never", "aria-expanded": "false", title: "What was changed, by file and line" }, "Changes");
  /** Mode, effort, context and limits, as Claude said them last. */
  private said: Now | null = null;
  private sayAt = "";
  private voiceFor: boolean | null = null;
  /** This answer was told to stop. */
  private stopped = false;
  private readonly finder: HTMLElement;
  private readonly findIn = h("input", { class: "tk-field", type: "text", placeholder: "Find in this session", "aria-label": "Find in this session", spellcheck: false });
  private readonly findSays = h("span", { class: "tk-faint", role: "status" });
  private readonly unfoldAll = h("button", { class: "tk-quiet tk-all", type: "button" }, "Open all steps");
  private readonly addressBar = h("div", { class: "tk-address", role: "group", "aria-label": "The address of a link", hidden: true });
  /** Over the terminal: why it came up, or the way back. */
  private readonly why = h("div", { class: "tk-why", role: "status", hidden: true });
  private readonly back = h("button", { class: "btn tk-back", type: "button", title: `Show this session as a page (${KEY})` }, "Page ", h("kbd", null, KEY));

  private rows: Row[] = [];
  /** What Claude writes now. */
  private live: Live[] = [];
  private stirTimer = 0;
  private calmTimer = 0;
  private facts: Facts | null = null;
  private earlier = false;
  private asks: Ask[] = [];
  private readonly drawnCards = new Map<number, { as: string; el: HTMLElement }>();
  private readonly drawn = new Map<string, { as: string; el: HTMLElement }>();
  private sinceLine: { before: string; text: string } | null = null;
  private first = true;
  private follow = false;
  /** The message of the person that stands at the top until they move the page. */
  private held: string | null = null;
  private heldAt = 0;
  /** How high the line "Working" was when the page was last at its end. */
  private lineAtEnd = 0;
  private gone = false;
  private looking = false;
  private again = false;
  private timer = 0;
  private faceTimer = 0;
  private drawTimer = 0;
  private after: number[] = [];
  private paging = false;
  private finds: string[] = [];
  private findAt = -1;
  private all = false;
  private readonly told = new Set<string>();
  private readonly offs: (() => void)[] = [];
  private readonly hands: Hands;
  /** For what still grows: code gets its colours when it is whole. */
  private readonly plainHands: Hands;
  private readonly settleCards: () => void;

  constructor(private readonly ctx: AppCtx, readonly tab: FrontTab, readonly pty: string, private readonly kept: Kept) {
    this.hands = {
      html,
      open: (to) => void this.open(to),
      address: (to) => this.address(to),
      copy: (t) => void api.clipboardWrite(t).catch((e) => ctx.toast("Could not copy: " + errText(e), "error")),
      plain: (t) => bare.text(t),
      say: {
        reply: (s) => this.box.reply(s),
        copy: (t) => this.hands.copy(t),
        failed: (e) => ctx.toast(errText(e), "error"),
      },
      whole: (row) => void this.whole(row),
      back: (row) => this.panels.back(row),
      unfolded: kept.unfolded,
      all: false,
    };
    this.plainHands = { ...this.hands, html: (t) => sanitized(bare.html(t)) };
    this.voice = new Voice({
      pty,
      footer: () => this.around.footer(),
      front: () => this.front && !document.hidden,
      put: (text) => this.box.spoken(text),
      say: (text, ...acts) => this.box.say(text, ...acts),
      terminal: () => this.toTerminal(),
      stay: (line) => this.sheet("stay", line),
    });
    this.box = new Box(kept.queue, {
      voice: this.voice,
      send: (what) => void this.say(what),
      stop: () => void this.stop(),
      empty: () => void this.emptyBox(),
      sheet: (which, words) => this.sheet(which, words),
      commands: () => api.talkList(pty, "commands"),
      folder: (path) => this.folder(path),
      history: () => api.talkList(pty, "history").then(saidOf),
      picture: (data) => api.talkPicture(pty, data),
      down: () => this.runs.enter(),
      give: (what) => api.talkFile(pty, what),
      pickFiles: () => ctx.pickFiles({ title: "Give Claude files" }),
    }, () => this.settleSoon());
    this.panels = new Panels({
      pty,
      facts: () => this.facts,
      now: () => this.said,
      commands: () => this.box.commands,
      run: (line) => this.say({ text: line }),
      terminal: (line) => this.inTerminal(line),
      fill: (t) => this.box.pick(t),
      focus: () => this.focus(),
      work: () => this.toSide("work"),
      besides: kept.besides,
      said: () => this.rows,
      draft: (t) => this.box.isEmpty && this.box.fill(t),
      cut: (said, went) => {
        kept.cut = { said, went, undone: false, knew: this.rows.filter((r) => r.kind === "person").map((r) => r.id) };
        this.drawEnds();
        this.toEnd();
        // What came after it goes with the next look.
        this.soon();
      },
      undone: (id) => {
        if (kept.cut?.went.undo === id) kept.cut.undone = true;
        this.drawEnds();
      },
      words: (text) => asWords(text, this.hands),
      open: (path) => isHere(path) && ctx.openFile(tab.spec.machine, slashes(path)),
      everything: () => this.everything(),
      copy: (t) => this.hands.copy(t),
      save: (t) => this.save(t),
      told: async (mode) => {
        this.works({ ...(this.said ?? nowOf(null)), mode });
        if (!mode) await this.ask();
      },
    });
    // What is unfolded there is no matter of the page.
    const inWork: Hands = { ...this.hands, unfolded: new Set(), whole: () => {}, back: undefined, say: undefined };
    this.work = new Work({
      pty,
      draw: (b) => draw(b, inWork),
      terminal: (line) => this.inTerminal(line),
      focus: () => this.focus(),
      moved: () => this.beside(),
      front: () => this.front && !document.hidden && !this.facts?.away,
      seen: (all) => this.runs.take(all),
    });
    this.diff = new Diff({
      pty,
      kept: kept.review,
      rows: () => this.rows,
      earlier: () => this.earlier,
      cwd: () => this.facts?.cwd ?? null,
      draft: (t) => this.box.isEmpty && (this.box.fill(t), true),
      terminal: (line) => this.inTerminal(line),
      focus: () => this.focus(),
      // In a narrow page the box was away, and could not measure what was put into it.
      moved: () => (this.beside(), this.box.fit()),
    });
    this.runs = new Runs({
      pty,
      front: () => this.front && !document.hidden && !this.facts?.away,
      open: (id) => {
        const t = id ? this.runs.of(id) : null;
        if (id === null) (this.work.shut(), this.focus());
        else if (t) (this.diff.shut(), this.work.open(t));
        else this.toSide("work");
      },
      current: () => this.work.current,
      focus: () => this.focus(),
      room: () => this.el.clientHeight * 0.3,
      moved: () => this.settleSoon(),
    });
    this.around = new Around({
      pty,
      term: tab.view.term,
      front: () => this.front && !document.hidden,
      asked: () => this.asks.length > 0,
      speaks: () => this.voice.speaks,
      terminal: () => this.toTerminal(),
      say: (text) => this.box.say(text, ["Go to the terminal", () => this.toTerminal()]),
      moved: () => this.settleSoon(),
    });
    this.toWork.addEventListener("click", (e) => e.isTrusted && (this.work.isOpen ? this.work.shut() : this.toSide("work")));
    this.toDiff.addEventListener("click", (e) => e.isTrusted && (this.diff.isOpen ? this.diff.shut() : this.toSide("diff")));
    const toTerminal = h("button", { class: "tk-quiet", type: "button", title: `The same session in its terminal (${KEY})` }, "Terminal ", h("kbd", null, KEY));
    toTerminal.addEventListener("click", () => this.toggle());
    this.unfoldAll.addEventListener("click", () => this.setAll(!this.all));
    const step = (by: number) => {
      const b = h("button", { class: "tk-quiet", type: "button", title: by > 0 ? "Next" : "Previous", "aria-label": by > 0 ? "Next" : "Previous" }, by > 0 ? "↓" : "↑");
      b.addEventListener("click", () => this.findStep(by));
      return b;
    };
    const shut = h("button", { class: "tk-quiet", type: "button", title: "Close", "aria-label": "Close find" }, "×");
    shut.addEventListener("click", () => this.findClose());
    this.finder = h("div", { class: "tk-find", hidden: true }, this.findIn, this.findSays, step(-1), step(1), shut);
    this.scroller = h("div", { class: "tk-page selectable", tabIndex: 0, role: "log", "aria-label": "What was said in this session" }, this.none, this.col, this.ends, this.now, this.room);
    this.scroller.setAttribute("aria-live", "off");
    this.el = h(
      "div",
      { class: "tk" },
      h("div", { class: "tk-head" }, this.name, this.where, this.state, this.unfoldAll, this.toDiff, this.toWork, toTerminal),
      this.blocky,
      h("div", { class: "tk-body" }, this.finder, this.addressBar, this.scroller, this.below),
      h("div", { class: "tk-foot" }, this.cards, this.panels.el, this.around.above, this.box.el, this.around.below, this.runs.el),
      this.work.el,
      this.diff.el,
    );
    this.settleCards = onlyStill(this.cards, "button");
    this.back.addEventListener("click", () => this.toggle());
    this.why.addEventListener("click", (e) => {
      // This one is the person's: it gives the terminal the keyboard.
      if (e.isTrusted && this.kept.faces.now().asks) this.toggle();
    });
    this.listenTo();
    tab.pane.append(this.el, this.why, this.back);
    this.drawEnds();
    // It was read before: the terminal does not show up for the moment until the first look.
    if (kept.last !== null) {
      this.face();
      if (this.front && who().person) this.focus();
    }
  }

  private listenTo(): void {
    const on = (el: EventTarget, kind: string, f: (e: any) => void, capture = false) => {
      el.addEventListener(kind, f, capture);
      this.offs.push(() => el.removeEventListener(kind, f, capture));
    };
    on(this.tab.pane, "keydown", (e: KeyboardEvent) => {
      if (this.el.contains(e.target as Node)) return this.key(e);
      // Keys for the terminal, and not for the window or by a session.
      if (e.isTrusted && !e.metaKey && !["Shift", "Control", "Alt", "Meta", "CapsLock"].includes(e.key) && !appKeys(e)) this.kept.faces.typed();
    }, true);
    on(this.scroller, "scroll", () => {
      // Moved by something else, for example to what the keyboard has reached: not to be taken back.
      if (Math.abs(this.scroller.scrollTop - this.heldAt) > 2) this.held = null;
      this.scrolled();
    });
    on(this.scroller, "wheel", (e: WheelEvent) => {
      this.held = null;
      if (e.deltaY < 0) this.follow = false;
    });
    on(this.scroller, "mousedown", () => (this.held = null));
    on(this.el, DROPPED, (e: CustomEvent<Dropped>) => {
      const { paths, path, text } = e.detail;
      if (paths.length) void this.box.addFiles(paths.map(slashes));
      else if (path) this.box.putPath(path);
      else if (text) this.box.put(seen(text));
      this.focus();
    });
    this.offs.push(marked(this.scroller, this.hands.say!));
    on(this.below, "click", () => this.toEnd());
    // With a suggestion of the system in it the first Escape would only put that away.
    for (const a of ["autocomplete", "autocorrect", "autocapitalize"]) this.findIn.setAttribute(a, "off");
    on(this.findIn, "input", () => this.find());
    on(this.findIn, "keydown", (e: KeyboardEvent) => {
      if (e.key === "Enter" && !e.isComposing) this.findStep(e.shiftKey ? -1 : 1);
    });
    on(document, "visibilitychange", () => (this.tell(), !document.hidden && this.soon()));
    this.offs.push(this.ctx.on("text-size", () => (this.box.fit(), this.beside())), this.ctx.on("theme", () => this.around.soon()));
    const size = new ResizeObserver(() => (this.beside(), this.settle()));
    size.observe(this.scroller);
    // What comes into sight gets its real height only then.
    size.observe(this.col);
    this.offs.push(() => size.disconnect());
    // After it is gone the listener may still be on its way.
    void listen("tether://asks", () => void this.lookAsks()).then((off) => (this.gone ? off() : this.offs.push(off)));
    void listen<string>("tether://talk", (e) => e.payload === this.pty && this.stir()).then((off) => (this.gone ? off() : this.offs.push(off)));
  }

  /** Claude writes. */
  private stir(): void {
    this.stirTimer ||= window.setTimeout(() => ((this.stirTimer = 0), void this.look()), STIR_MS);
    window.clearTimeout(this.calmTimer);
    this.calmTimer = window.setTimeout(() => void this.look(), CALM_MS);
  }

  /** Reads the session. Rejects when it has no page. */
  async start(): Promise<void> {
    for (;;) {
      const seen = await api.talkOpen(this.pty);
      if (this.gone) return void api.talkClose(this.pty);
      if (!isAway(seen)) {
        await this.lookAsks();
        if (!this.gone) this.take(seen);
        return;
      }
      this.why.textContent = `No line to ${machineName(this.tab.spec.machine)}. The page comes with it.`;
      this.why.hidden = this.kept.faces.choice === "terminal";
      await new Promise((r) => (this.timer = window.setTimeout(r, LINE_MS)));
    }
  }

  /** Another tab is in front now, or the page was switched off. */
  end(): void {
    if (this.gone) return;
    this.gone = true;
    this.tell();
    if (!this.first) this.kept.last = this.blocks().filter((b) => !isLive(b.id)).pop()?.id ?? null;
    for (const t of [this.stirTimer, this.calmTimer, this.timer, this.faceTimer, this.drawTimer, ...this.after]) window.clearTimeout(t);
    for (const off of this.offs) off();
    clear(this.cards);
    this.settleCards();
    this.panels.shut();
    this.work.shut();
    this.diff.shut();
    this.runs.end();
    this.around.end();
    this.voice.close();
    hush();
    this.tab.pane.classList.remove("tk-front");
    for (const el of [this.el, this.why, this.back]) el.remove();
    void api.talkClose(this.pty).catch(() => {});
  }

  // -------------------------------------------------------------- the two faces

  get front(): boolean {
    return this.tab.pane.classList.contains("tk-front");
  }

  /** When the person went to the terminal by themselves. */
  private went = 0;

  /** The other face, for the person who wants it. */
  toggle(): void {
    const keyboard = this.kept.faces.toggle();
    if (keyboard) {
      this.went = Date.now();
      void api.talkCount("the person", []).catch(() => {});
    }
    this.face();
    if (keyboard) this.tab.view.focus();
    else {
      // The person may have changed something there.
      void this.ask();
      void this.voice.look();
      this.focus();
      this.soon();
      // What was run there has been read by then.
      window.setTimeout(() => this.front && (this.went = 0), 5000);
    }
  }

  focus(): void {
    this.box.focus();
  }

  /** The person has asked for the page. */
  shown(): void {
    // Before the first look the terminal stays in front.
    if (!this.facts) return;
    this.face();
    if (this.front) this.focus();
    this.soon();
  }

  openFind(): void {
    this.finder.hidden = false;
    this.findIn.focus();
    this.findIn.select();
  }

  /** Words of another part of the window, for the person to send. */
  put(text: string): void {
    this.box.put(text);
    this.focus();
  }

  private face(): void {
    const { face, why, asks } = this.kept.faces.now();
    const view = face === "view";
    const had = this.tab.pane.contains(document.activeElement);
    const changes = view !== this.front;
    this.tab.pane.classList.toggle("tk-front", view);
    this.why.hidden = view || !why;
    this.why.classList.toggle("is-asking", asks);
    if (why) {
      const says = why + (asks ? ` Click into the terminal or press ${KEY} to answer.` : "");
      if (this.why.textContent !== says) this.why.textContent = says;
    }
    if (changes && had) {
      // The keyboard goes along to the page. It never goes along to a terminal that came up by itself.
      if (view) this.focus();
      else (document.activeElement as HTMLElement | null)?.blur();
    }
    this.kept.paged(view);
    if (changes && view) this.around.soon();
    if (changes && view) (this.unseen ? this.openEnd() : this.settle());
    this.tell();
  }

  /** The tab, the top bar and the list say the same as this page, while it is in front. */
  private toldIs = "null";
  private tell(): void {
    const f = this.front && !this.gone && !document.hidden ? this.facts : null;
    const says = f && !f.away && !f.broken ? { state: f.state, background: f.background } : null;
    const is = JSON.stringify(says);
    if (is === this.toldIs) return;
    this.toldIs = is;
    this.ctx.emit("talk-says", { key: this.tab.key, says });
  }

  private judge(): void {
    if (!this.facts) return;
    const now = performance.now();
    this.kept.faces.see(this.facts, { here: this.asks.some((a) => !a.ignored), ignored: this.asks.some((a) => a.ignored) }, now);
    this.face();
    window.clearTimeout(this.faceTimer);
    const next = this.kept.faces.next(now);
    if (next !== null) this.faceTimer = window.setTimeout(() => this.soon(), next + 20);
  }

  // -------------------------------------------------------------- writing

  /** Sends what the person has just sent, or `waiting`, one of those that they have told to go later. */
  private async say(what: Saying & { /** it stands in the terminal for the person's own Enter */ hand?: boolean }, empty = false, waiting?: Waiting): Promise<Outcome | null> {
    const { queue } = this.kept;
    const { text } = what;
    if (queue.going || this.gone) return null;
    const foreign = waiting ? waiting.foreign : this.box.foreign(text);
    const pictures = what.pictures ?? [];
    // It goes when Claude has finished, behind those that are there already.
    // With the mod it goes at once, and Claude reads it next. A command waits for the prompt all the same.
    const next = this.facts?.state === "answers" && this.facts.live && !pictures.length && (atOnce(text) || !/^\s*[/!]/.test(text));
    if (!waiting && !next && (this.facts?.state === "answers" || this.facts?.state === "asks")) return this.later(text, pictures, foreign);
    queue.going = true;
    this.box.see(this.facts);
    let out: Outcome;
    let wrong = "";
    try {
      out = await api.talkSend(this.pty, { text, empty, later: !!waiting, run: what.hand ? undefined : Queue.runs(text, foreign), pictures: pictures.length ? pictures : undefined });
    } catch (e) {
      out = "ended";
      wrong = "Your message was not sent: " + errText(e);
      if (this.gone) this.ctx.toast(wrong, "error");
    }
    if (out === "unsure") {
      this.kept.unsure = { text, knew: this.rows.filter((r) => says(r, text)).map((r) => r.id) };
    }
    if (out === "unsure" || out === "line") this.lineLost();
    queue.going = false;
    // Also when another tab is in front by now: it must not go a second time.
    if (out === "sent" || out === "handed" || out === "stands") {
      if (waiting) queue.take(waiting.id);
      else {
        queue.sent(text);
        if (pictures.length) queue.shown();
      }
    } else if (waiting && out !== "works" && out !== "asks" && out !== "line") queue.hold(true);
    const command = /^\s*[/!]/.test(text);
    if (out === "handed" && !command) this.kept.handed.push(text);
    if (this.gone) return out;
    this.box.see(this.facts);
    switch (out) {
      case "sent":
      case "handed":
        // It may have changed the model or the mode.
        if (command) window.setTimeout(() => void this.ask(), 800);
        break;
      case "stands":
        // A command shows in the terminal what it does, and Enter is the person's.
        this.kept.faces.terminal();
        this.face();
        // One that waited has come by itself, and takes no keyboard.
        if (!waiting) this.tab.view.focus();
        if (text.startsWith("!") && (this.facts?.background || this.facts?.agents)) this.box.say("Something may still run beside this session and could ask you something, so this line stands in Claude's own box, and Enter there is yours.", ["Go to the terminal", () => this.toTerminal()]);
        break;
      case "works":
      case "asks":
        if (!waiting) this.later(text, pictures, foreign);
        break;
      case "typed":
        this.box.say("Something may stand in Claude's own box, and would go along.", ["Look in the terminal", () => this.toTerminal()], ["It is empty, send", () => void this.say(what, true, waiting)]);
        break;
      case "unproven":
        this.kept.faces.failed("no proof", LOST);
        this.face();
        break;
      case "nokey":
        this.box.say("Your key bindings leave Claude Code no key that Tether could send with.", ["Copy the message", () => this.hands.copy(text)], ["Go to the terminal", () => this.toTerminal()]);
        break;
      case "version":
        this.box.say("Tether cannot send to this version of Claude Code. It can from 2.1.339 on.", ["Copy the message", () => this.hands.copy(text)], ["Go to the terminal", () => this.toTerminal()]);
        break;
      case "unsure":
        this.box.say("The line broke while this was sent, and it may have arrived. It goes from here when the page shows it. If it does not, send it again.");
        break;
      case "line":
        // One that waited goes when the line is back.
        if (!waiting) this.box.say("There is no line to the other computer. Your message was not sent.");
        break;
      case "busy":
        this.box.say("Something else is just being said to this session. Try it again.");
        break;
      default:
        this.box.say(wrong || "Your message was not sent. This session has ended.");
    }
    this.soon();
    return out;
  }

  private later(text: string, pictures: string[], foreign = false): Outcome {
    this.kept.queue.add(text, pictures, foreign);
    this.kept.queue.sent(text);
    if (pictures.length) this.kept.queue.shown();
    this.box.see(this.facts);
    return "works";
  }

  /** What is there without a word to Claude: the lists over the box, and a few things of the page. */
  private sheet(which: string, words?: string): void {
    if (which === "copy") {
      const last = this.blocks().filter((b) => b.kind === "text" && !isLive(b.id)).pop();
      if (last?.kind !== "text") return this.box.say("There is no answer yet.");
      void (last.row.whole ? api.talkRow(this.pty, last.row.id) : Promise.resolve(last.row)).then((r) => {
        this.hands.copy(r.text ?? "");
        this.ctx.toast("The last answer is copied.", "hint");
      }, (e) => this.ctx.toast("Could not read all of it: " + errText(e), "error"));
    } else if (which === "fold") this.setAll(!this.all);
    else if (which === "terminal") this.toTerminal();
    else if (which === "work" || which === "diff") this.toSide(which);
    else if (which === "now") void this.goNow();
    else this.panels.show(which, words);
  }

  /** What Claude has and has not read goes at once. */
  private async goNow(): Promise<void> {
    if (this.facts?.state !== "answers" || !this.kept.handed.length) return this.box.say("Nothing waits in Claude now.");
    const out = await api.talkNow(this.pty).catch((e: unknown) => (this.ctx.toast("Not sent: " + errText(e), "error"), null));
    if (this.gone) return;
    if (out === "typed") this.box.say("Something stands in Claude's own box, and would go along.", ["Look in the terminal", () => this.toTerminal()]);
    else if (out === "nokey") this.box.say("That key does not work here. Claude reads it next.");
    else if (out === "line" || out === "unsure") this.lineLost();
    this.soon();
  }

  /** A line for the person's own Enter. While Claude works only the terminal: nothing is put into its box then. */
  private inTerminal(line?: string): void {
    if (line && (this.facts?.state === "prompt" || this.facts?.state === "failed")) void this.say({ text: line, hand: true });
    else this.toTerminal();
  }

  private async folder(path: string): Promise<{ name: string; isDir: boolean }[]> {
    const [dir] = folderOf(path);
    const at = isAbsolute(dir) ? dir : this.facts?.cwd ? joinPath(this.facts.cwd, dir) : null;
    return at && isHere(at) ? api.fsList(this.tab.spec.machine, at) : [];
  }

  /** Asks Claude how it works now. Never by the clock: when the page opens, and when something may have changed. */
  private async ask(): Promise<void> {
    if (this.gone || !this.facts?.live) return;
    const v = await api.talkList(this.pty, "now").catch(() => null);
    // Without an answer the mode is not known any more.
    if (!this.gone) this.works(v ? nowOf(v) : { ...(this.said ?? nowOf(null)), mode: null });
  }

  private works(now: Now): void {
    this.said = now;
    this.box.tell(now);
  }

  /** The whole conversation, also what is not loaded yet and what was cut. */
  private async everything(): Promise<string> {
    while (this.earlier && !this.gone) if (!(await this.before())) await new Promise((r) => window.setTimeout(r, 100));
    if (this.gone) throw new Error("The page was closed.");
    if (this.unread) throw new Error("The older part of this conversation could not be read.");
    const all: Row[] = [];
    for (const r of this.rows) all.push(r.whole && ["person", "claude", "command", "output", "shell"].includes(r.kind) ? await api.talkRow(this.pty, r.id) : r);
    return asText(all);
  }

  private async save(text: string): Promise<boolean> {
    const name = this.tab.title().replace(/[^\p{L}\p{N} _-]+/gu, " ").trim().slice(0, 60) || "conversation";
    const to = await this.ctx.pickPath("save", { title: "Save this conversation", defaultPath: name + ".md", filters: [{ name: "Markdown", extensions: ["md"] }] });
    if (!to) return false;
    await api.fsWriteText("local", to, text);
    return true;
  }

  /** Words in Claude's own box that are not the person's. */
  private async emptyBox(): Promise<void> {
    const out = await api.talkEmpty(this.pty).catch((e): Outcome => (this.ctx.toast("The box was not emptied: " + errText(e), "error"), "ended"));
    if (this.gone) return;
    if (out === "line" || out === "unsure") this.lineLost();
    else if (out !== "emptied" && out !== "ended") this.box.say("The box could not be emptied from here. Delete the words in the terminal.", ["Go to the terminal", () => this.toTerminal()]);
    this.soon();
  }

  /** One key for each answer, whatever becomes of it. */
  private async stop(): Promise<void> {
    if (this.stopped || this.facts?.state !== "answers" || this.facts.away) return;
    this.stopped = true;
    // What waits was meant for after a whole answer.
    this.kept.queue.hold(true);
    this.box.see(this.facts);
    const out = await api.talkStop(this.pty).catch((e): Outcome => (this.ctx.toast("It could not be stopped: " + errText(e), "error"), "ended"));
    if (this.gone) return;
    if (out === "unsure") this.box.say("The line broke. Look whether it has stopped once it is back.");
    else if (out === "line") this.lineLost();
    else if (out === "runs") this.kept.faces.failed("stop did nothing", "Claude still works, although it was told to stop.");
    else if (out === "back") this.box.say("Stopped before Claude had begun, so your message stands in Claude's own box again.", ["Go to the terminal", () => this.toTerminal()]);
    else if (out === "nokey") this.box.say("Your key bindings leave Claude Code no key that stops it.", ["Go to the terminal", () => this.toTerminal()]);
    this.face();
    this.soon();
  }

  /** The same session once more, with what shows its text live. Only by the person's own press. */
  private async restart(go: HTMLButtonElement): Promise<void> {
    go.disabled = true;
    go.textContent = "Restarting";
    const why = await api.talkRestart(this.pty).then(() => "", errText);
    if (this.gone) return;
    this.blockyIs = "";
    this.drawBlocky();
    if (why) this.box.say("Not restarted. " + why, ["Go to the terminal", () => this.toTerminal()]);
    this.soon();
  }

  private drawBlocky(): void {
    const b = this.facts?.blocks ?? null;
    const rests = this.facts?.state === "prompt" || this.facts?.state === "failed";
    const as = JSON.stringify([b, rests]);
    if (as === this.blockyIs) return;
    this.blockyIs = as;
    this.blocky.hidden = !b;
    if (!b) return void (this.blocky.open = false);
    const go = h("button", { class: "btn", type: "button", disabled: !rests }, "Restart for live text");
    go.addEventListener("click", (e) => {
      if (e.isTrusted) void this.restart(go);
    });
    this.blocky.replaceChildren(
      h("summary", null, "Text comes in blocks"),
      h("p", null, b.why + " Each text is here once it is finished."),
      ...(b.restart ? [h("p", null, "A restart ends Claude here and resumes the same session at once, with the same rights. Nothing of the conversation is lost." + (rests ? "" : " It can be done when Claude has finished.")), go] : []),
    );
  }

  private toTerminal(): void {
    this.kept.faces.terminal();
    this.face();
    this.tab.view.focus();
  }

  // -------------------------------------------------------------- reading

  /** Something has happened in this session. */
  soon(): void {
    for (const t of this.after) window.clearTimeout(t);
    void this.look();
    this.after = AFTER_MS.map((ms) => window.setTimeout(() => void this.look(), ms));
  }

  private async look(): Promise<void> {
    if (this.gone || !this.facts || document.hidden) return;
    if (this.looking) return void (this.again = true);
    this.looking = true;
    const had = this.live[this.live.length - 1];
    try {
      const seen = await api.talkLook(this.pty, had ? [had.id, had.to] : null);
      if (this.gone) return;
      if (isAway(seen)) this.lineLost();
      else this.take(seen);
    } catch (e) {
      if (!this.gone) this.take({ rows: [], gone: [], anew: false, earlier: this.earlier, live: [], facts: { ...this.facts, broken: "The session could not be read: " + errText(e) } });
    } finally {
      this.looking = false;
      if (this.again && !this.gone) {
        this.again = false;
        void this.look();
      }
    }
  }

  /** What is here stays, nothing can be sent, and it is asked again. */
  private lineLost(): void {
    if (!this.facts || this.gone) return;
    this.facts = { ...this.facts, away: true };
    this.head();
    this.box.see(this.facts);
    this.now.hidden = true;
    window.clearTimeout(this.timer);
    this.timer = window.setTimeout(() => void this.look(), LINE_MS);
  }

  /** It has arrived after all. */
  private arrived(rows: Row[]): void {
    const { unsure: sent, queue } = this.kept;
    if (!sent || !rows.some((r) => says(r, sent.text) && !sent.knew.includes(r.id))) return;
    this.kept.unsure = null;
    const waited = queue.all.find((w) => w.text === sent.text);
    if (waited) queue.take(waited.id);
    else queue.sent(sent.text);
    this.box.say("");
  }

  private take(seen: Seen): void {
    if (seen.again) {
      // The same rows have the same ids, so what is drawn stays where it is.
      this.rows = above(this.rows, seen.rows);
      this.live = [];
    }
    if (seen.anew) {
      this.rows = [];
      this.unread = false;
      this.first = true;
      this.kept.last = null;
      this.kept.unfolded.clear();
    }
    if (seen.gone.length) {
      const gone = new Set(seen.gone);
      this.rows = this.rows.filter((r) => !gone.has(r.id));
    }
    this.rows.push(...seen.rows);
    this.arrived(seen.rows);
    if (this.kept.cut && (seen.anew || goesOn(this.kept.cut, this.rows))) {
      this.kept.cut = null;
      this.drawEnds();
    }
    const wrote = this.live.length > 0 || seen.live.length > 0;
    this.live = grown(this.live, seen.live);
    if (seen.facts.state !== "answers") this.kept.handed.length = 0;
    else for (const r of seen.rows) {
      const at = r.kind === "person" ? this.kept.handed.findIndex((t) => words(t) === words(r.text ?? "")) : -1;
      if (at >= 0) this.kept.handed.splice(at, 1);
    }
    this.earlier = seen.earlier;
    this.facts = seen.facts;
    if (seen.facts.state !== "starting") {
      // One in which nothing was said cannot be opened again: its words belong to the folder.
      const session = !seen.facts.guessed && this.rows.some((r) => r.kind === "person" || r.kind === "claude") ? seen.facts.session : null;
      const says = seen.facts.guessed ? "" : this.kept.is({ machine: this.tab.spec.machine, session, folder: seen.facts.cwd || this.tab.spec.cwd });
      if (says) this.box.say(says);
    }
    const names = unknowns(seen.rows).filter((n) => !this.told.has(n));
    if (names.length) {
      for (const n of names) this.told.add(n);
      void api.talkCount("", names).catch(() => {});
    }
    const ran = this.went ? ranThere(seen.rows, this.went) : null;
    if (ran) {
      this.went = 0;
      void api.talkCount("the person then " + ran, []).catch(() => {});
    }
    this.judge();
    this.head();
    this.drawBlocky();
    this.runs.see(this.facts);
    this.around.see(this.facts);
    if (seen.facts.state !== "answers") this.stopped = false;
    this.box.see(this.facts);
    const at = JSON.stringify([seen.facts.live, seen.facts.state, seen.facts.session, seen.facts.mode]);
    if (at !== this.sayAt) {
      this.sayAt = at;
      if (!seen.facts.live) this.said = null;
      if (seen.facts.live !== this.voiceFor) {
        this.voiceFor = seen.facts.live;
        void this.voice.look();
      }
      this.box.tell(this.said);
      void this.ask();
    }
    const next = this.asks.length ? null : this.kept.queue.next(this.facts);
    if (next) void this.say(next, false, next);
    if (this.first) this.render();
    else if (wrote || seen.again || seen.rows.length || seen.gone.length || seen.anew || !this.now.hidden || seen.facts.state === "answers") this.renderSoon();
    window.clearTimeout(this.timer);
    const wait = this.every(seen.facts);
    if (wait) this.timer = window.setTimeout(() => void this.look(), wait);
  }

  /** How long until the next look by itself; 0: only when something happens. */
  private every(f: Facts): number {
    if (f.state !== "ended" && this.kept.queue.all.length && !this.kept.queue.held) return LOOK_MS;
    // Who has chosen the terminal wants nothing of this.
    if (f.state === "ended" || this.kept.faces.choice === "terminal") return 0;
    // At rest too: a dialog that opens stands only in Claude's own file, and the terminal says nothing of it.
    return f.state === "prompt" || f.state === "failed" ? SLOW_MS : LOOK_MS;
  }

  /** The older part could not be read. */
  private unread = false;
  private async before(): Promise<boolean> {
    if (this.paging || !this.earlier || this.gone) return false;
    this.paging = true;
    try {
      const known = new Set(this.rows.map((r) => r.id));
      let rows: Row[], more: boolean;
      // After a lost answer it is read from the end once more, and what is here already comes again.
      do {
        [rows, more] = await api.talkPage(this.pty);
        if (this.gone) return false;
        rows = rows.filter((r) => !known.has(r.id));
      } while (!rows.length && more);
      const from = this.scroller.scrollHeight - this.scroller.scrollTop;
      this.rows = [...rows, ...this.rows];
      this.kept.cut?.knew.push(...rows.map((r) => r.id));
      this.earlier = more;
      this.render();
      // What the person reads stays where it is.
      this.scroller.scrollTop = this.scroller.scrollHeight - from;
    } catch (e) {
      this.earlier = false;
      this.unread = true;
      void api.log("error", "talk, earlier: " + errText(e));
    } finally {
      this.paging = false;
    }
    return true;
  }

  private async whole(row: Row): Promise<void> {
    try {
      const all = await api.talkRow(this.pty, row.id);
      const at = this.rows.findIndex((r) => r.id === row.id);
      if (this.gone || at < 0) return;
      this.rows[at] = all;
      for (const b of this.blocks()) if (b.kind === "work" ? b.steps.some((s) => s.row.id === row.id || s.result?.id === row.id) : b.id === row.id || b.out?.some((o) => o.id === row.id)) this.drawn.delete(b.id);
      this.render();
    } catch (e) {
      this.ctx.toast("Could not read all of it: " + errText(e), "error");
    }
  }

  // -------------------------------------------------------------- drawing

  private made: Block[] | null = null;
  private madeOf: Row[] | null = null;
  private madeN = -1;
  private blocks(): Block[] {
    if (!this.made || this.madeOf !== this.rows || this.madeN !== this.rows.length) [this.made, this.madeOf, this.madeN] = [blocks([...this.rows, ...liveRows(this.live)]), this.rows, this.rows.length];
    return this.made;
  }

  private drawEnds(): void {
    const { cut } = this.kept;
    this.ends.hidden = !cut;
    this.ends.replaceChildren(...(cut ? this.panels.ends(cut) : []));
    this.settleSoon();
  }

  private renderSoon(): void {
    if (!this.drawTimer) this.drawTimer = window.setTimeout(() => ((this.drawTimer = 0), this.gone || this.render()), DRAW_MS);
  }

  private render(): void {
    this.made = null;
    const all = this.blocks();
    // "Working" may have come before the message that it works on, and that is no step away from the end.
    const wasEnd = isAtEnd(this.left(), this.now.offsetHeight - this.lineAtEnd);
    if (this.first && all.length) this.sinceLine = since(all, this.kept.last);
    const want = new Set(all.map((b) => b.id));
    for (const [id, d] of this.drawn) if (!want.has(id)) (d.el.remove(), this.drawn.delete(id));
    let said: HTMLElement | null = null;
    let next = this.col.firstElementChild;
    const put = (el: HTMLElement) => {
      if (next === el) next = el.nextElementSibling;
      else this.col.insertBefore(el, next);
    };
    for (const old of this.col.querySelectorAll(":scope > .tk-since")) {
      if (old === next) next = old.nextElementSibling;
      old.remove();
    }
    for (const b of all) {
      if (this.sinceLine?.before === b.id) put(h("div", { class: "tk-since" }, this.sinceLine.text));
      const as = stamp(b);
      const had = this.drawn.get(b.id);
      let el = had?.el;
      if (!el || had!.as !== as) {
        const made = draw(b, isLive(b.id) ? this.plainHands : this.hands);
        made.dataset.id = b.id;
        if (el) {
          if (next === el) next = made;
          el.replaceWith(made);
        } else if (b.kind === "said" && !this.first) said = made;
        el = made;
        this.drawn.set(b.id, { as, el });
      }
      put(el);
    }
    // Whatever stands behind is of no block any more.
    while (next) {
      const rest: Element = next;
      next = next.nextElementSibling;
      rest.remove();
    }
    this.working(all);
    this.empty(all);
    this.settle();
    if (this.first && all.length) {
      this.first = false;
      // While Claude starts the terminal is in front, and a page that is not there cannot be scrolled.
      if (this.front) this.openEnd();
      else this.unseen = true;
    } else if (said && (wasEnd || this.follow)) {
      // What was just said goes to the top, and the answer grows below it.
      this.follow = false;
      this.held = said.dataset.id!;
      this.settle();
    } else if (this.follow) this.scroller.scrollTop = this.scroller.scrollHeight;
    this.scrolled();
  }

  /** What Claude does now: a word, what runs, and how long. */
  private working(all: Block[]): void {
    const works = this.facts?.state === "answers" && !this.facts.away;
    this.now.hidden = !works;
    if (!works) return;
    const last = all[all.length - 1];
    const step = last?.kind === "work" ? last.steps.filter((s) => s.row.kind === "tool" && !s.result).pop() : undefined;
    const began = [...this.rows].reverse().find((r) => r.kind === "person")?.at ?? 0;
    const s = began ? Math.max(0, Math.round((Date.now() - began) / 1000)) : 0;
    const time = !began ? "" : s < 60 ? s + " s" : Math.floor(s / 60) + " min " + (s % 60) + " s";
    this.nowLine.replaceChildren(h("b", null, "Working"), h("span", null, [step && "runs " + (step.row.name ?? ""), time].filter(Boolean).join(" · ")));
    const { handed } = this.kept;
    // The button keeps the keyboard while the time runs.
    if (JSON.stringify(handed) === this.nextIs) return;
    this.nextIs = JSON.stringify(handed);
    const go = h("button", { class: "tk-quiet", type: "button", title: "Claude stops what it does and reads it", "data-agent": "never" }, "Read it now");
    go.addEventListener("click", (e) => e.isTrusted && void this.goNow());
    this.nextUp.replaceChildren(...handed.map((t, i) => h("div", { class: "tk-next" }, h("span", null, "Claude reads this next"), i === handed.length - 1 && go, h("div", null, t))));
  }

  /** A page is never blank without a word about it. */
  private empty(all: Block[]): void {
    const e = all.length ? null : emptyText(this.facts!);
    this.none.hidden = !e;
    if (!e) return void this.none.replaceChildren();
    if (this.none.firstElementChild?.textContent === e.text) return;
    const go = h("button", { class: "btn", type: "button" }, "Go to the terminal");
    go.addEventListener("click", () => this.toTerminal());
    this.none.replaceChildren(h("p", null, e.text), ...(e.terminal ? [go] : []));
  }

  private head(): void {
    const f = this.facts!;
    const waiting = this.asks.length;
    const { text: word, needs } = stateWord(f, waiting);
    this.name.textContent = this.tab.title();
    this.toWork.classList.toggle("is-on", f.background);
    this.toWork.title = f.background ? "Something runs in the background of this session" : "What runs beside this session";
    const at = this.tab.spec.machine;
    this.where.textContent = [unsure(f), at !== "local" && machineName(at), f.cwd && folder(f.cwd), f.branch, f.model, f.context && Math.round(f.context / 1000) + "k tokens"].filter(Boolean).join(" · ");
    this.where.title = unsure(f) ? "Claude's own note of this session cannot be read. What you send goes to the terminal, whatever conversation runs there." : (f.cwd ?? "");
    this.state.classList.toggle("is-needed", needs);
    // Read aloud only when it is another word.
    if (this.state.textContent !== word) this.state.textContent = word;
    this.tell();
  }

  /** A page opens at its end. */
  private openEnd(): void {
    this.unseen = false;
    this.settle();
    this.scroller.scrollTop = this.scroller.scrollHeight;
    // Its end is in sight together with what the person said last.
    if (this.room.offsetHeight) this.held = this.blocks().filter((b) => b.kind === "said").pop()?.id ?? null;
    this.settle();
  }

  /** There is one side: what stands there makes room. */
  private toSide(which: "work" | "diff"): void {
    if (which === "work") this.diff.shut();
    else this.work.shut();
    this[which].show();
  }

  /** The panel at the side begins under the head. In a narrow page it leaves the box and the questions free. */
  private beside(): void {
    const on = this.work.isOpen || this.diff.isOpen;
    this.runs.draw();
    this.el.style.setProperty("--tk-high", this.el.clientHeight + "px");
    this.el.classList.toggle("has-side", on);
    this.el.classList.toggle("has-changes", this.diff.isOpen);
    this.toWork.setAttribute("aria-expanded", String(this.work.isOpen));
    this.toDiff.setAttribute("aria-expanded", String(this.diff.isOpen));
    if (!on) return;
    const body = this.scroller.parentElement!;
    this.el.style.setProperty("--side-top", body.offsetTop + "px");
    this.el.style.setProperty("--side-foot", this.el.clientHeight - body.offsetTop - body.offsetHeight + "px");
  }

  /** The room under the last message, so that it can stand at the top while the answer is short. */
  private settle(): void {
    if (this.gone || !this.front) return;
    const said = [...this.col.children].reverse().find((e) => e.classList.contains("tk-said")) as HTMLElement | undefined;
    const tail = [this.now, this.ends].find((e) => !e.hidden) ?? this.col;
    const end = tail.offsetTop + tail.offsetHeight;
    const need = said ? this.scroller.clientHeight - (end - said.offsetTop) - 24 : 0;
    this.room.style.height = Math.max(0, need) + "px";
    const held = this.held && this.drawn.get(this.held)?.el;
    if (held) {
      this.scroller.scrollTop = held.offsetTop - 16;
      this.heldAt = this.scroller.scrollTop;
    }
    this.scrolled();
  }

  /** The box has grown or shrunk. */
  private settleSoon(): void {
    window.requestAnimationFrame(() => this.settle());
  }

  /** What lies below the window, without the empty room. */
  private left(): number {
    const s = this.scroller;
    return s.scrollHeight - s.scrollTop - s.clientHeight - this.room.offsetHeight;
  }

  private scrolled(): void {
    const end = isAtEnd(this.left());
    this.below.hidden = end;
    if (end && this.front) this.lineAtEnd = this.now.offsetHeight;
    if (this.earlier && !this.first && this.front && this.scroller.scrollTop < 600) void this.before();
  }

  private toEnd(): void {
    this.follow = true;
    this.held = null;
    this.scroller.scrollTop = this.scroller.scrollHeight;
    this.scrolled();
  }

  private setAll(on: boolean): void {
    this.hands.all = this.all = on;
    this.unfoldAll.textContent = on ? "Fold all steps" : "Open all steps";
    if (!on) this.kept.unfolded.clear();
    this.redraw();
  }

  /** Everything anew, with the same thing under the eyes. */
  private redraw(): void {
    const at = [...this.drawn.values()].find((d) => d.el.offsetTop + d.el.offsetHeight > this.scroller.scrollTop)?.el;
    const id = at?.dataset.id;
    const off = at ? at.offsetTop - this.scroller.scrollTop : 0;
    this.drawn.clear();
    clear(this.col);
    this.render();
    const now = id ? this.drawn.get(id)?.el : undefined;
    if (now) this.scroller.scrollTop = now.offsetTop - off;
  }

  // -------------------------------------------------------------- cards

  private async lookAsks(): Promise<void> {
    try {
      // The question at the end of a reply stands in the reply.
      this.asks = (await api.askShow()).filter((a) => a.tab === this.pty && !isWritten(a));
    } catch (e) {
      void api.log("error", "talk, questions: " + errText(e));
    }
    if (this.gone) return;
    this.around.now();
    this.drawCards();
    if (this.facts) {
      this.head();
      this.judge();
      this.soon();
    }
  }

  private drawCards(): void {
    const shown = this.asks.filter((a) => !a.ignored);
    for (const [id, d] of this.drawnCards) {
      if (shown.some((a) => a.id === id)) continue;
      const had = d.el.contains(document.activeElement);
      d.el.remove();
      this.drawnCards.delete(id);
      // The button that was pressed is gone, and the person writes on.
      if (had) this.box.focus();
    }
    shown.forEach((a, n) => {
      const as = cardIs(a);
      const had = this.drawnCards.get(a.id);
      // Another one that comes or goes changes its number only: the person may be writing in it.
      if (had?.as === as) return count(had.el, n + 1, shown.length);
      const el = card(a, {
        terminal: () => this.toTerminal(),
        failed: (e) => this.ctx.toast("The answer was not taken: " + errText(e), "error"),
        answered: () => void this.lookAsks(),
        values: () => {
          const { forms } = this.kept;
          if (!forms.has(a.id)) forms.set(a.id, new Map());
          return forms.get(a.id)!;
        },
        open: (url) => openUrl(url),
      });
      // Its machine does not answer now, and an answer would be lost.
      el.inert = a.away;
      count(el, n + 1, shown.length);
      if (had) had.el.replaceWith(el);
      else this.cards.append(el);
      this.drawnCards.set(a.id, { as, el });
    });
    for (const id of this.kept.forms.keys()) if (!this.asks.some((a) => a.id === id)) this.kept.forms.delete(id);
    this.settleCards();
  }

  // -------------------------------------------------------------- keys, find, links

  private key(e: KeyboardEvent): void {
    const take = () => (e.preventDefault(), e.stopPropagation());
    const main = appKeys(e) || (mainKey(e) && !e.shiftKey && !e.altKey);
    const field = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement;
    const side = [this.work, this.diff].find((s) => s.el.contains(e.target as Node));
    if (side && !main) {
      // Its keys are its own: Escape here stops no answer.
      if (e.key === "Escape" && !e.isComposing) (take(), side.escape());
      return;
    }
    // Back into the box. It stops nothing either.
    if (this.runs.el.contains(e.target as Node) && e.key === "Escape") return void (take(), this.focus());
    if (!field) this.held = null;
    if (main && e.key.toLowerCase() === "f") {
      take();
      this.openFind();
    } else if (main && (e.key === "ArrowUp" || e.key === "ArrowDown") && !field) {
      take();
      this.toSaid(e.key === "ArrowUp" ? -1 : 1);
    } else if (e.key === "Escape" && !this.addressBar.hidden) {
      take();
      this.addressBar.hidden = true;
      this.focus();
    } else if (e.key === "Escape" && !this.finder.hidden) {
      take();
      this.findClose();
    } else if (e.key === "Escape" && this.box.escape()) take();
    else if (e.key === "Escape" && this.panels.isOpen) {
      take();
      this.panels.shut();
    } else if (e.key === "Escape" && !e.isComposing && this.facts?.state === "answers" && !(e.target as Element).closest(".tk-card")) {
      take();
      if (!e.repeat) void this.stop();
    } else if (e.key === "End" && !field) {
      take();
      this.toEnd();
    }
  }

  /** The person's message before or after the one that stands at the top. */
  private toSaid(by: number): void {
    const top = this.scroller.scrollTop + 17;
    const all = [...this.col.querySelectorAll<HTMLElement>(":scope > .tk-said")];
    const to = by < 0 ? all.filter((e) => e.offsetTop < top - 2).pop() : all.find((e) => e.offsetTop > top + 2);
    this.follow = false;
    this.held = null;
    if (to) this.scroller.scrollTop = to.offsetTop - 16;
    else if (by > 0) this.toEnd();
  }

  private find(): void {
    this.finds = found(this.blocks(), this.findIn.value, (t) => wordsOf(bare.html(t)));
    this.findAt = this.finds.length;
    this.findStep(-1);
  }

  private findStep(by: number): void {
    const n = this.finds.length;
    for (const d of this.drawn.values()) d.el.classList.remove("is-found");
    this.findSays.textContent = !this.findIn.value.trim() ? "" : !n ? (this.earlier ? "Not in what is loaded" : "Not found") : "";
    if (!n) return;
    this.findAt = (this.findAt + by + n) % n;
    this.findSays.textContent = `${this.findAt + 1} of ${n}`;
    const el = this.drawn.get(this.finds[this.findAt])?.el;
    if (!el) return;
    // What is folded opens where the words are.
    if (el instanceof HTMLDetailsElement) el.open = true;
    el.classList.add("is-found");
    this.follow = false;
    this.held = null;
    this.scroller.scrollTop = el.offsetTop - this.scroller.clientHeight / 3;
  }

  private findClose(): void {
    this.finder.hidden = true;
    for (const d of this.drawn.values()) d.el.classList.remove("is-found");
    this.focus();
  }

  /** A link's address, whole, and the way to copy what is shown there. */
  private address(to: Goes): void {
    // An address is written in plain letters; a path was refused if anything in it hides.
    const says = to.to === "web" ? to.url : to.path;
    const copy = h("button", { class: "tk-quiet", type: "button" }, "Copy address");
    const shut = h("button", { class: "tk-quiet", type: "button", title: "Close", "aria-label": "Close" }, "×");
    copy.addEventListener("click", () => {
      this.hands.copy(says);
      this.addressBar.hidden = true;
    });
    shut.addEventListener("click", () => (this.addressBar.hidden = true));
    this.addressBar.replaceChildren(h("code", null, seen(says)), copy, shut);
    this.addressBar.hidden = false;
    copy.focus();
  }

  private async open(to: Goes): Promise<void> {
    if (to.to === "file") {
      const at = isAbsolute(to.path) ? to.path : this.facts?.cwd ? joinPath(this.facts.cwd, to.path) : null;
      // Tether's own viewer, which starts nothing.
      // Once more, on what is really opened: Windows signs in at a computer that is only looked at.
      if (at && isHere(at)) this.ctx.openFile(this.tab.spec.machine, at, to.line ? { line: to.line } : undefined);
      return;
    }
    if (to.ask && !(await this.ctx.confirm("This address carries a lot with it. Open it?\n\n" + to.url, { okLabel: "Open" }))) return;
    await openUrl(to.url).catch((e) => this.ctx.toast("Could not open the browser: " + errText(e), "error"));
  }
}
