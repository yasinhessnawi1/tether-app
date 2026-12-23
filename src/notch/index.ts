import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "../styles/tokens.css";
import "./notch.css";
import { clear, h } from "../dom";
import { answers, details, folder, level, meant, questionsOf, until, wants, yesOrNo, type Ask, type Limits, type NotchState, type Question, type Talk } from "./pure";

/** A card that has just come cannot be answered yet: the click was meant for what was there before. */
const CALM_MS = 600;

const root = document.getElementById("notch")!;
let state: NotchState = { asks: [], waiting: [], limits: [], talk: null, sessions: [] };
let chosen = new Map<string, string[]>();
let shown = 0;
let ready = 0;
let error = "";
/** The session that gets the words; empty: the first one. */
let target = "";
/** What was said and is already in the choice below it. */
let used = "";

function button(label: string, onClick: () => void, cls = ""): HTMLButtonElement {
  return h("button", { type: "button", class: cls, onClick }, label);
}

async function answer(a: Ask, how: Record<string, unknown>): Promise<void> {
  if (performance.now() < ready) return;
  try {
    await invoke("notch_answer", { id: a.id, answer: how });
    if (state.talk) await hush();
  } catch (e) {
    error = String(e);
    draw();
  }
}

const open = (tab: string | null) => void invoke("notch_open", { tab });

function question(a: Ask, qs: Question[]): HTMLElement[] {
  // one question with one choice: the click is the answer
  const direct = qs.length === 1 && !qs[0].multi && !state.talk;
  const send = (): void => {
    const all = answers(qs, chosen);
    if (all) void answer(a, { kind: "choose", answers: all });
  };
  const pick = (q: Question, label: string): void => {
    if (performance.now() < ready) return;
    const now = chosen.get(q.question) ?? [];
    chosen.set(q.question, !q.multi ? [label] : now.includes(label) ? now.filter((l) => l !== label) : [...now, label]);
    if (direct) send();
    else draw();
  };
  const parts = qs.flatMap((q) => [
    h("p", { class: "nt-question" }, q.question + (q.multi ? " (more than one is fine)" : "")),
    h("div", { class: "nt-options" }, q.options.map((o) => {
      const on = !!chosen.get(q.question)?.includes(o.label);
      const b = h("button", { type: "button", class: "nt-option" + (on ? " nt-on" : ""), "aria-pressed": String(on), onClick: () => pick(q, o.label) }, o.label, o.description && h("small", null, o.description));
      return b;
    })),
  ]);
  const main = direct ? null : button("Send", send, "nt-main");
  if (main) main.disabled = !answers(qs, chosen);
  return [...parts, buttons(a, main ? [main] : [])];
}

function buttons(a: Ask, first: HTMLElement[]): HTMLElement {
  return h("div", { class: "nt-buttons" }, first, h("span", { class: "nt-space" }), button("Later", () => void invoke("notch_later"), "nt-quiet"), button("Open", () => open(a.tab)));
}

function card(a: Ask, n: number): HTMLElement[] {
  const top = h("div", { class: "nt-top" }, h("span", { class: "nt-what" }, wants(a)), h("span", { class: "nt-where", title: a.cwd }, folder(a.cwd)), n > 1 && h("span", { class: "nt-count" }, "1 of " + n));
  const qs = questionsOf(a);
  if (qs) return [top, ...question(a, qs)];
  if (!yesOrNo(a)) return [top, buttons(a, [])];
  return [top, h("pre", { class: "nt-details" }, details(a)), buttons(a, [button("Allow once", () => void answer(a, { kind: "allow" }), "nt-main"), button("No", () => void answer(a, { kind: "deny" }))])];
}

const hush = (): Promise<void> => invoke<void>("notch_hush");

/** The words so far, and what they are for. */
function said(t: Talk): HTMLElement {
  const text = { permission: "macOS asks whether Tether may listen. Allow it, then hold Control and Option again.", listening: t.text || "Listening. Let go when you are done.", heard: t.text, failed: t.text }[t.stage];
  return h("p", { class: "nt-said" + (t.stage === "heard" || t.text ? "" : " nt-dim") + (t.stage === "failed" ? " nt-error" : "") }, text);
}

function talking(t: Talk): HTMLElement[] {
  const space = h("span", { class: "nt-space" });
  const away = button(t.stage === "heard" ? "Throw away" : "Close", () => void hush(), "nt-quiet");
  if (t.stage !== "heard") return [said(t), h("div", { class: "nt-buttons" }, space, away)];
  if (!state.sessions.length) return [said(t), h("div", { class: "nt-where" }, "No session on this Mac can take it now."), h("div", { class: "nt-buttons" }, space, away)];
  // never on to another session by itself: the click was meant for the one that was marked
  target ||= state.sessions[0].id;
  const to = state.sessions.find((s) => s.id === target);
  const send = async (): Promise<void> => {
    if (!to || performance.now() < ready) return;
    ready = performance.now() + CALM_MS;
    try {
      await invoke("notch_say", { tab: to.id, text: t.text });
    } catch (e) {
      error = String(e);
      draw();
    }
  };
  const list = state.sessions.slice(0, 6).map((s) => h("button", { type: "button", class: "nt-option" + (s === to ? " nt-on" : ""), "aria-pressed": String(s === to), onClick: () => { target = s.id; draw(); } }, s.title));
  const main = button("Send", () => void send(), "nt-main");
  main.disabled = !to;
  return [said(t), h("div", { class: "nt-options" }, list), h("div", { class: "nt-buttons" }, main, space, away)];
}

/** A question with options is answered by voice too: the option is marked, and "Send" sends it. */
function spoken(a: Ask, t: Talk): HTMLElement[] | null {
  const qs = questionsOf(a);
  if (!qs) return null;
  const heard = t.stage === "heard";
  if (heard && used !== t.text) {
    used = t.text;
    const open = qs.find((q) => !chosen.get(q.question)?.length) ?? qs[0];
    const label = meant(open, t.text);
    error = label ? "" : "That is none of the options, or more than one of them.";
    if (label) chosen.set(open.question, [label]);
  }
  if (!heard) used = "";
  return [said(t), ...card(a, state.asks.length)];
}

function limits(all: Limits[]): HTMLElement {
  if (!all.length) return h("div", { class: "nt-where" }, "Nothing is waiting for you.");
  const now = Date.now() / 1000;
  return h("div", { class: "nt-limits" }, all.flatMap((l) => l.windows.map((w, i) => {
    const bar = h("i", { class: level(w.percent) });
    bar.style.width = w.percent + "%";
    return [h("span", null, i ? "" : l.account), h("span", { class: "nt-dim" }, w.name), h("div", { class: "nt-bar" }, bar), h("span", { class: "nt-dim" }, [Math.round(w.percent) + "%", until(w.resetsAt, now)].filter(Boolean).join(", "))];
  })));
}

function draw(): void {
  const a = state.asks[0];
  if ((a?.id ?? 0) !== shown) {
    shown = a?.id ?? 0;
    chosen = new Map();
    error = "";
    ready = performance.now() + CALM_MS;
  }
  const t = state.talk;
  if (!t) used = target = "";
  const body = t && ((a && spoken(a, t)) ?? talking(t));
  clear(root);
  if (error) root.append(h("p", { class: "nt-error" }, error));
  if (body) root.append(...body);
  else if (a) root.append(...card(a, state.asks.length));
  else if (state.waiting.length) {
    root.append(...state.waiting.map((w) => h("div", { class: "nt-row" }, h("span", null, w.title), h("span", { class: "nt-count" }, "waits for you"), button("Open", () => open(w.id)))));
    root.append(h("div", { class: "nt-buttons" }, h("span", { class: "nt-space" }), button("Later", () => void invoke("notch_later"), "nt-quiet")));
  } else root.append(limits(state.limits));
  void invoke("notch_height", { height: Math.ceil(root.getBoundingClientRect().height) });
}

let asked = 0;
async function refresh(): Promise<void> {
  const mine = ++asked;
  const s = await invoke<NotchState>("notch_state");
  // a slower, older reply must not undo a newer one
  if (mine !== asked) return;
  // new buttons under the pointer: words that came, or the card that was behind them
  if ((s.talk?.stage === "heard" && state.talk?.stage !== "heard") || (state.talk && !s.talk)) ready = performance.now() + CALM_MS;
  if (s.talk?.stage !== state.talk?.stage) error = "";
  // nothing to decide there: it goes by itself
  if (s.talk && s.talk.stage !== state.talk?.stage && (s.talk.stage === "failed" || s.talk.stage === "permission")) {
    const stage = s.talk.stage;
    window.setTimeout(() => state.talk?.stage === stage && void hush(), 7000);
  }
  state = s;
  draw();
}

void listen("tether://notch", () => void refresh());
void refresh();
