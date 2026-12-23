import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "../styles/tokens.css";
import "./notch.css";
import { clear, h } from "../dom";
import { answers, details, folder, level, questionsOf, until, wants, yesOrNo, type Ask, type Limits, type NotchState, type Question } from "./pure";

/** A card that has just come cannot be answered yet: the click was meant for what was there before. */
const CALM_MS = 600;

const root = document.getElementById("notch")!;
let state: NotchState = { asks: [], waiting: [], limits: [] };
let chosen = new Map<string, string[]>();
let shown = 0;
let ready = 0;
let error = "";

function button(label: string, onClick: () => void, cls = ""): HTMLButtonElement {
  return h("button", { type: "button", class: cls, onClick }, label);
}

async function answer(a: Ask, how: Record<string, unknown>): Promise<void> {
  if (performance.now() < ready) return;
  try {
    await invoke("notch_answer", { id: a.id, answer: how });
  } catch (e) {
    error = String(e);
    draw();
  }
}

const open = (tab: string | null) => void invoke("notch_open", { tab });

function question(a: Ask, qs: Question[]): HTMLElement[] {
  // one question with one choice: the click is the answer
  const direct = qs.length === 1 && !qs[0].multi;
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
  clear(root);
  if (error) root.append(h("p", { class: "nt-error" }, error));
  if (a) root.append(...card(a, state.asks.length));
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
  state = s;
  draw();
}

void listen("tether://notch", () => void refresh());
void refresh();
