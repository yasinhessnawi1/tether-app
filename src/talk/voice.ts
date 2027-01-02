// Speaking to a session from its page. The person holds the button, or Space in the empty box, and the words come into
// the box when they let go. They are never sent from here. Claude's own voice writes them down where it can; where it
// cannot, Tether's own does, on a Mac.
import { hush } from "../say";
import { listen } from "@tauri-apps/api/event";
import { api } from "../api";
import { h } from "../dom";
import type { Outcome } from "./pure";

/** "hold", or why Claude's voice cannot be used from here. */
export type Can = "hold" | "off" | "tap" | "sends" | "key" | "version" | "link" | "account" | "far";
export interface Spoken { why: Outcome | null; text: string | null; sent: boolean }

export interface VoiceHands {
  pty: string;
  /** Claude's lines under its prompt as they are now; null when nobody can say where they are. */
  footer(): string | null;
  /** The person sees this page. */
  front(): boolean;
  put(text: string): void;
  say(text: string, ...acts: [string, () => void][]): void;
  terminal(): void;
  /** A command that only the terminal can show. */
  stay(line: string): void;
}

const WHY: Record<Exclude<Can, "hold">, string> = {
  off: "Claude's voice is off.",
  tap: "Claude's voice is set to tap, which sends what you say by itself.",
  sends: "Claude's voice is set to send what you say by itself.",
  key: "Your key bindings leave Claude's voice no key that Tether can hold.",
  version: "This Claude Code is too old for it.",
  link: "Claude's voice needs the live link to this session.",
  account: "Claude's voice needs a sign-in with a Claude subscription.",
  far: "Claude's voice hears only on its own computer.",
};
const ENDED: Partial<Record<Outcome, string>> = {
  asks: "Claude asks something. Answer that first.",
  works: "Claude or one of its agents works. Speak when it has finished.",
  typed: "Something stands in Claude's own box. Send it or delete it in the terminal first.",
  ended: "This session has ended.",
  busy: "Something else is being said to this session.",
};
const UNHEARD = "Claude Code does not say that it listens.";
const NONE = "Tether has no voice of its own on this computer.";

const LISTENS = /listening/i;
/** It hears, or writes down what it has heard. */
const AT_IT = /listening|keep holding|transcribing|processing|● ?rec\b/i;
const TICK_MS = 100;
/** Claude has not said by then that it listens. */
const DEAF_MS = 4000;
const QUIET_MS = 500;
/** With no lines to read. */
const UNSEEN_MS = 1500;
const LAST_WORDS_MS = 3000;
const LONGEST_MS = 120_000;

interface News { id: number; stage: "permission" | "words" | "failed"; text: string; done: boolean }
interface Run { id: number; own: boolean; ending: boolean; since: number; heard: boolean; seen: boolean; quiet: number; ticks: number; text: string; timer: number; over(): void }

/** Each is told apart by its number, also after a reload. */
let last = 0;
/** The person has chosen Tether's own where Claude's is only off. */
let ownInstead = false;

export class Voice {
  readonly el: HTMLElement;
  private readonly button = h("button", { class: "btn tk-speak", type: "button", "data-agent": "never", hidden: true }, "Speak");
  private readonly call = h("button", { class: "tk-quiet", type: "button", "data-agent": "never", hidden: true, title: "Talk with Claude out loud, in the terminal" }, "Call");
  private can: Can | null = null;
  private own = false;
  private run: Run | null = null;
  /** The person holds it now, whether anything has begun or not. */
  private holds: object | null = null;
  private over = false;
  private offs: (() => void)[] = [];

  constructor(private readonly hands: VoiceHands) {
    this.el = h("span", { class: "tk-voice" }, this.call, this.button);
    this.call.addEventListener("click", (e) => e.isTrusted && hands.stay("/voice call"));
    const b = this.button;
    // The keyboard stays where it is.
    b.addEventListener("mousedown", (e) => e.preventDefault());
    b.addEventListener("pointerdown", (e) => {
      if (!e.isTrusted || e.button !== 0) return;
      b.setPointerCapture(e.pointerId);
      void this.press();
    });
    for (const what of ["pointerup", "pointercancel", "lostpointercapture", "blur"]) b.addEventListener(what, () => this.end());
    const its = (e: KeyboardEvent) => e.key === " " || e.key === "Enter";
    b.addEventListener("keydown", (e) => {
      if (!its(e)) return;
      e.preventDefault();
      if (e.isTrusted && !e.repeat) void this.press();
    });
    b.addEventListener("keyup", (e) => its(e) && this.end());
    // A screen reader presses it without holding it: once to begin, once more to end.
    b.addEventListener("click", (e) => {
      if (e.isTrusted && e.detail === 0) this.run || this.holds ? this.end() : void this.press();
    });
    const gone = () => this.end();
    window.addEventListener("blur", gone);
    document.addEventListener("visibilitychange", gone);
    this.offs.push(() => window.removeEventListener("blur", gone), () => document.removeEventListener("visibilitychange", gone));
    void listen<News>("tether://dictate", ({ payload }) => this.heard(payload)).then((off) => (this.over ? off() : this.offs.push(off)), () => {});
  }

  /** Whether Claude's voice can be used now, which the person may have changed in the terminal. */
  async look(): Promise<void> {
    const is = await api.talkVoice<{ can: Can; own: boolean }>(this.hands.pty, "can").catch(() => null);
    if (this.over || !is) return;
    [this.can, this.own] = [is.can, is.own];
    this.draw();
  }

  /** Space held in the empty box. Only for Claude's own, which the person has turned on. */
  get byKey(): boolean {
    return this.can === "hold" && !this.run;
  }

  get speaks(): boolean {
    return this.run !== null;
  }

  private get which(): "Claude" | "Tether" | null {
    return this.can === "hold" ? "Claude" : this.own && (this.can !== "off" || ownInstead) ? "Tether" : null;
  }

  private draw(): void {
    const { run, which, can, button } = this;
    this.call.hidden = !can || !["hold", "off", "tap", "sends", "key"].includes(can);
    button.hidden = !can;
    button.textContent = run ? (run.ending ? "Writing" : run.heard ? "Listening" : "Keep holding") : "Speak" + (which ? ` (${which})` : "");
    button.setAttribute("aria-pressed", String(!!run && !run.ending));
    button.classList.toggle("is-on", !!run && !run.ending && run.heard);
    const why = can && can !== "hold" ? WHY[can] + " " : "";
    button.title = which === "Claude" ? "Hold it and speak, or hold Space in the empty box. Claude Code sends the sound to Anthropic, which writes it down. Nothing is sent to Claude before you press Send."
      : which === "Tether" ? why + "Hold it and speak: this Mac writes it down by itself."
      : why;
  }

  async press(): Promise<void> {
    if (this.run || !this.hands.front()) return;
    // It would hear what is read aloud.
    hush();
    const mine = (this.holds = {});
    // It may be on by now.
    if (this.can !== "hold" && !this.which) {
      await this.look();
      // Let go meanwhile, or gone: then nothing begins.
      if (this.holds !== mine || this.over || !this.hands.front()) return;
    }
    const which = this.which;
    if (which) return which === "Claude" ? this.claudes() : this.ours();
    this.holds = null;
    const can = this.can ?? "link";
    if (can === "hold") return;
    if (can === "off") {
      return this.hands.say(WHY.off, ["Turn it on", () => void this.turnOn()], ...(this.own ? [["Use Tether's own", () => ((ownInstead = true), this.draw())] as [string, () => void]] : []));
    }
    this.hands.say(WHY[can] + (can === "far" ? " " + NONE : ""), ...(can === "far" ? [] : [["Go to the terminal", () => this.hands.terminal()] as [string, () => void]]));
  }

  private async turnOn(): Promise<void> {
    const out = await api.talkVoice<Outcome>(this.hands.pty, "on").catch(() => null);
    for (let i = 0; i < 6 && out === "sent" && this.can !== "hold" && !this.over; i++) {
      await new Promise((r) => window.setTimeout(r, 500));
      await this.look();
    }
    if (this.over) return;
    if (this.can === "hold") this.hands.say("Claude's voice is on, for all your sessions of this account. Hold Speak, or Space in the empty box.");
    else this.hands.say(ENDED[out ?? "unproven"] ?? "Nothing says that it is on now. Look in the terminal.", ["Go to the terminal", () => this.hands.terminal()]);
  }

  private start(own: boolean, tick: (r: Run) => void): Run {
    this.hands.say("");
    last = Math.max(Date.now(), last + 1);
    const run: Run = { id: last, own, ending: false, since: Date.now(), heard: false, seen: false, quiet: 0, ticks: 0, text: "", timer: 0, over: () => {} };
    run.timer = window.setInterval(() => {
      run.ticks++;
      if (!run.ending && (Date.now() - run.since > LONGEST_MS || !this.hands.front())) this.end();
      tick(run);
    }, TICK_MS);
    this.run = run;
    this.draw();
    return run;
  }

  private stop(run: Run): boolean {
    window.clearInterval(run.timer);
    if (this.run !== run) return false;
    this.run = null;
    this.draw();
    return true;
  }

  /** The person has let go, or is not here any more. */
  end(): void {
    const { run } = this;
    this.holds = null;
    if (!run || run.ending) return;
    run.ending = true;
    this.draw();
    if (!run.own) void api.talkVoice(this.hands.pty, "go").catch(() => {});
    else {
      void api.dictate("stop", run.id).catch(() => {});
      window.setTimeout(() => run.over(), LAST_WORDS_MS);
    }
  }

  // -------------------------------------------------------------- Claude's

  private claudes(): void {
    const { hands } = this;
    let told = false;
    const run = this.start(false, (r) => {
      const says = hands.footer();
      if (!r.ending && LISTENS.test(says ?? "") && !r.heard) {
        r.heard = true;
        this.draw();
      }
      if (AT_IT.test(says ?? "")) r.seen = true;
      // It may listen all the same, in words that are not known here: the person sees this and goes on or not.
      if (!r.ending && !r.seen && !told && Date.now() - r.since > DEAF_MS) {
        told = true;
        hands.say(UNHEARD);
      }
      r.quiet = r.ending && !AT_IT.test(says ?? "") ? r.quiet + TICK_MS : 0;
      const what = !r.ending ? "held" : r.quiet < (says === null ? UNSEEN_MS : QUIET_MS) ? "go" : r.seen ? "quiet" : "unsure";
      // The first word of it may have been too early, so it is said again.
      if (r.ending || r.ticks % 3 === 0) void api.talkVoice(hands.pty, what).catch(() => {});
    });
    void api.talkVoice<Spoken>(hands.pty, "hold").then(
      (got) => {
        this.stop(run);
        this.became(got, run.seen, told);
      },
      (e: unknown) => {
        this.stop(run);
        hands.say("Claude's voice did not begin: " + (typeof e === "string" ? e : String((e as Error)?.message ?? e)));
      },
    );
  }

  private became({ why, text, sent }: Spoken, heard: boolean, deaf: boolean): void {
    const { hands } = this;
    const look: [string, () => void] = ["Go to the terminal", () => hands.terminal()];
    if (text) hands.put(text);
    if (text && deaf) hands.say("");
    if (text === null) hands.say("What you said stands in Claude's own box, in the terminal.", look);
    else if (sent) hands.say("Claude Code has sent it by itself.");
    else if (why) hands.say(ENDED[why] ?? "Claude's voice cannot be used here now.", look);
    else if (text) return;
    else if (deaf) hands.say(UNHEARD + " It may say why in the terminal.", look);
    else hands.say(heard ? "Nothing was understood." : "Hold it while you speak.");
  }

  // -------------------------------------------------------------- Tether's own

  private ours(): void {
    const run = this.start(true, (r) => {
      // Without this Tether turns the microphone off.
      if (!r.ending && r.ticks % 3 === 0) void api.dictate("held", r.id).catch(() => {});
    });
    run.heard = true;
    this.draw();
    run.over = () => {
      if (!this.stop(run)) return;
      void api.dictate("cancel", run.id).catch(() => {});
      this.hands.say(run.text ? "" : "Nothing was understood.");
      if (run.text) this.hands.put(run.text);
    };
    api.dictate("start", run.id).catch((e: unknown) => this.heard({ id: run.id, stage: "failed", text: String(e), done: true }));
  }

  private heard({ id, stage, text, done }: News): void {
    const { run } = this;
    if (!run?.own || run.id !== id) return;
    if (stage === "words") {
      if (text.trim()) run.text = text.trim();
      if (done) run.over();
      else this.hands.say(run.text);
    } else if (run.text) run.over();
    else if (this.stop(run)) this.hands.say(stage === "permission" ? "macOS asks whether Tether may listen. Allow it, then hold Speak again." : text || "Nothing was understood.");
  }

  /** The page goes. What was said still comes into the box of the next one. */
  close(): void {
    this.end();
    this.over = true;
    for (const off of this.offs) off();
  }
}
