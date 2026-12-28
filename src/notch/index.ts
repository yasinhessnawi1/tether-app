import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "../styles/tokens.css";
import "./notch.css";
import { clear, h } from "../dom";
import { lookAgain, onContrast } from "../look";
import { icon, sign } from "../ui/icons";
import { onlyStill } from "../ui/still";
import { noUnseen } from "../ui/unseen";
import { answers, details, DOUBT, first, folder, level, linesBelow, meant, meantFor, putAnswer, putKey, questionsOf, isAsk, isForm, isOld, isWritten, replyOf, resting, restKey, signFor, tail, talkTo, visible, wants, waysOf, where, writtenOf, yesOrNo, type Ask, type Limits, type NotchState, type Put, type Question, type Talk, type Way } from "./pure";

/** A card that has just come cannot be answered yet: the click was meant for what was there before. */
const CALM_MS = 600;

const root = document.getElementById("notch")!;
// Drawn anew each time: a button is the same one while it says the same about the same question.
noUnseen();
const watch = onlyStill(root, ".nt-option, .nt-answer, .nt-main", (b) => shown + " " + b.textContent);
let state: NotchState = { asks: [], waiting: [], put: [], limits: [], talk: null, sessions: [], seen: false };
let chosen = new Map<string, string[]>();
let shown = "";
/** Which of those that rest is shown. */
let turn = "";
let ready = 0;
let error = "";
/** An answer is on its way, perhaps to another machine. */
let going = false;
/** The session that gets the words, or `putKey` of a question that was put aside; empty: the first one. */
let target = "";
/** What was said and is already in the choice below it. */
let used = "";

function button(label: string, onClick: () => void, cls = ""): HTMLButtonElement {
  return h("button", { type: "button", class: cls, onClick }, label);
}

/** The first line of a card: its sign, what it is, where, and which one of how many. */
const head = (r: Ask | Put, what: string, where: string, title: string, count: HTMLElement | false): HTMLElement =>
  h("div", { class: "nt-top" }, sign(signFor(r)), h("span", { class: "nt-what" }, what), h("span", { class: "nt-where", title }, where), count);
const askHead = (a: Ask, count: HTMLElement | false): HTMLElement =>
  head(a, wants(a), where(a) + (a.agent ? " · agent " + visible(a.agent) : ""), a.cwd + (a.label ? " on " + a.label : ""), count);

/** One of several that can be marked. */
const choice = (on: boolean, onClick: () => void, ...inside: (string | HTMLElement | null)[]): HTMLElement =>
  h("button", { type: "button", class: "nt-option" + (on ? " nt-on" : ""), "aria-pressed": String(on), onClick }, ...inside, icon("tick"));

const waitsRow = (title: string, onOpen: () => void): HTMLElement =>
  h("div", { class: "nt-row" }, sign("needs"), h("span", { class: "nt-name" }, title), h("span", { class: "nt-count" }, "waits for you"), button("Open", onOpen));
const wrong = (text: string): HTMLElement => h("p", { class: "nt-error" }, sign("error"), h("span", null, text));

/** False: it was not given. */
async function answer(a: Ask, how: Record<string, unknown>): Promise<boolean> {
  if (going || performance.now() < ready) return false;
  going = true;
  draw();
  let failed = "";
  try {
    await invoke("notch_answer", { id: a.id, answer: how });
    if (state.talk) await hush();
  } catch (e) {
    failed = String(e);
  }
  going = false;
  const done = !failed;
  // about the one that was answered, not about the next one
  if (shown === "ask " + a.id) error = failed;
  draw();
  return done;
}

const way = (a: Ask, w: Way, words?: string): Promise<boolean> => answer(a, { kind: "way", way: w.id, words });

// One whose tab is not open here is shown among the questions.
const open = (tab: string | null) => void invoke("notch_open", { tab, questions: tab === null });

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
    h("p", { class: "nt-question" }, visible(q.question) + (q.multi ? " (more than one is fine)" : "")),
    h("div", { class: "nt-options" }, q.options.map((o) => choice(!!chosen.get(q.question)?.includes(o.label), () => pick(q, o.label), visible(o.label), o.description ? h("small", null, visible(o.description)) : null))),
  ]);
  const main = direct ? null : button("Send", send, "nt-main nt-answer");
  if (main) main.disabled = !answers(qs, chosen);
  return [...parts, buttons(a, main ? [main] : [])];
}

function buttons(a: Ask, first: HTMLElement[]): HTMLElement {
  const { terminal } = waysOf(a);
  // The question goes from here, and stands in the terminal alone. Without a tab here there is no terminal to show.
  // A form is filled in on the page, and that is where Open leads.
  const there = terminal && !isForm(a) && a.tab !== null && !a.away && !a.sent;
  const last = there
    ? button("In the terminal", () => void way(a, terminal).then((done) => { if (done) open(a.tab); }), terminal.main ? "nt-main nt-answer" : "nt-answer")
    : button("Open", () => open(a.tab), a.ignored ? "nt-main" : "");
  if (there) last.title = terminal.label;
  return h("div", { class: "nt-buttons" }, first, h("div", { class: "nt-last" }, button("Later", () => void invoke("notch_later"), "nt-quiet"), last));
}

/** The answers of a card: what lets Claude go on, one below the other, with all that each of them allows. */
function offers(a: Ask): HTMLElement[] {
  const { yes, words, no } = waysOf(a);
  const plain = yes.length === 1;
  const say = (w: Way): HTMLElement => button(w.label, () => void way(a, w), "nt-answer" + (w.main ? " nt-main" : ""));
  const list = yes.map((w) => h("button", { type: "button", class: "nt-option" + (w.main ? " nt-main" : ""), onClick: () => void way(a, w) }, w.label, w.what && h("small", { class: "nt-what-more" }, visible(w.what))));
  return [
    a.long && h("p", { class: "nt-question" }, "It is too long to show here. Read it in its tab."),
    !a.long && h("pre", { class: "nt-details" }, details(a)),
    !a.long && h("p", { class: "nt-question nt-dim nt-below" }),
    a.doubt && h("p", { class: "nt-question" }, DOUBT),
    !plain && list.length > 0 && h("div", { class: "nt-options" }, list),
    buttons(a, [...(plain ? yes.map(say) : []), ...(words ? [say(words)] : []), ...no.map(say)]),
  ].filter((e) => e !== false);
}

function card(a: Ask, n: number): HTMLElement[] {
  const top = askHead(a, n > 1 && h("span", { class: "nt-count" }, "1 of " + n));
  if (a.away) return [top, h("p", { class: "nt-question" }, a.label + " does not answer now. You can answer this once it is back."), buttons(a, [])];
  if (a.ignored) return [top, h("p", { class: "nt-question" }, "Claude still asks. Your answer was not taken: " + visible(a.sent ?? "")), h("p", { class: "nt-question nt-dim" }, "Answer it in its terminal."), buttons(a, [])];
  const qs = questionsOf(a);
  if (qs) return [top, ...question(a, qs)];
  if (a.ways.length) return [top, ...offers(a)];
  if (!yesOrNo(a)) return [top, a.long && h("p", { class: "nt-question" }, "It is too long to show here. Read it in its tab."), buttons(a, [])].filter((e) => e !== false);
  return [top, h("pre", { class: "nt-details" }, details(a)), h("p", { class: "nt-question nt-dim nt-below" }), buttons(a, [button("Allow once", () => void answer(a, { kind: "allow" }), "nt-main nt-answer"), button("No", () => void answer(a, { kind: "deny" }), "nt-answer")])];
}

const theRest = (): Ask | Put | undefined => {
  const all = resting(state);
  return all.find((r) => restKey(r) === turn) ?? all[0];
};

/** "2 of 3", and the button to the one after it. */
function among(r: Ask | Put): { count: HTMLElement | false; next: HTMLElement | false } {
  const all = resting(state);
  const at = all.indexOf(r);
  if (all.length < 2) return { count: false, next: false };
  const next = (): void => {
    turn = restKey(all[(at + 1) % all.length]);
    draw();
  };
  return { count: h("span", { class: "nt-count" }, at + 1 + " of " + all.length), next: button("Next", next) };
}

/** All of the reply that ends with this question, below the question itself. */
const reply = (a: Ask): HTMLElement[] => {
  const all = replyOf(a);
  return all ? [h("pre", { class: "nt-details" }, visible(all))] : [];
};

/** A reply that ends with a question. Its session rests. */
function writtenCard(a: Ask): HTMLElement[] {
  const { count, next } = among(a);
  const top = askHead(a, count);
  if (a.away) return [top, h("p", { class: "nt-question" }, a.label + " does not answer now. You can answer this once it is back."), buttons(a, next ? [next] : [])];
  const away = button("Put away", () => void answer(a, { kind: "deny" }), "nt-answer");
  away.title = "Take it off this list. Nothing is said to the session.";
  // Words that are said go to sessions of this Mac.
  const how = a.machine === "local" ? "Hold Control and Option and say your answer, or open it." : "Open it to answer.";
  return [
    top,
    h("p", { class: "nt-question" }, a.long ? "It is too long to show here. Read it in its tab." : visible(writtenOf(a) ?? "")),
    ...reply(a),
    h("p", { class: "nt-question nt-dim" }, how),
    buttons(a, next ? [away, next] : [away]),
  ];
}

async function answerPut(p: Put, how: Record<string, unknown>): Promise<void> {
  if (performance.now() < ready) return;
  ready = performance.now() + CALM_MS;
  try {
    await invoke("notch_answer_put", { machine: p.machine, uid: p.uid, at: p.at, answer: how });
  } catch (e) {
    error = String(e);
    draw();
  }
}

const thePut = (): Put | undefined => {
  const r = theRest();
  return r && !isAsk(r) ? r : state.put[0];
};

/** One that can wait: it was put aside, and its session works on. */
function putCard(p: Put): HTMLElement[] {
  const { count, next } = among(p);
  const where = folder(p.project) + (p.label ? " on " + p.label : "");
  const options = p.options.map((o, i) => {
    return h("button", { type: "button", class: "nt-option", onClick: () => void answerPut(p, { choice: o.label }) }, visible(o.label), i === p.recommended && [" ", h("span", { class: "nt-word" }, "Recommended")], o.what && h("small", null, visible(o.what)), i === p.recommended && p.because && h("small", null, visible(p.because)));
  });
  return [
    head(p, p.id, where + " · it can wait", p.by.title, count),
    h("p", { class: "nt-question" }, visible(p.ask)),
    p.more.steps.length ? h("ol", { class: "nt-steps" }, p.more.steps.map((s) => h("li", null, visible(s)))) : h("span"),
    h("div", { class: "nt-options" }, options),
    h("div", { class: "nt-buttons" }, p.kind === "open" && button("Done", () => void answerPut(p, { done: true }), "nt-main"), next, h("span", { class: "nt-space" }), button("Later", () => void invoke("notch_later"), "nt-quiet"), button("Open", () => void invoke("notch_open", { tab: null, questions: true }))),
  ];
}

const hush = (): Promise<void> => invoke<void>("notch_hush");

/** The words so far, and what they are for. */
function said(t: Talk): HTMLElement {
  const text = { permission: "macOS asks whether Tether may listen. Allow it, then hold Control and Option again.", listening: t.text || "Listening. Let go when you are done.", heard: t.text, failed: t.text }[t.stage];
  return t.stage === "failed" ? wrong(text) : h("p", { class: "nt-said" + (t.stage === "heard" || t.text ? "" : " nt-dim") }, text);
}

function talking(t: Talk): HTMLElement[] {
  const space = h("span", { class: "nt-space" });
  const away = button(t.stage === "heard" ? "Throw away" : "Close", () => void hush(), "nt-quiet");
  if (t.stage !== "heard") return [said(t), h("div", { class: "nt-buttons" }, space, away)];
  // Another one may have come in front since: the words stay with the one they were for.
  const p = meantFor(state.put, target, thePut());
  if (!state.sessions.length && !p) return [said(t), h("div", { class: "nt-where" }, "No session on this Mac can take it now."), h("div", { class: "nt-buttons" }, space, away)];
  // A question that was not shown may be hours old: the words are not for it unless the person says so.
  const r = theRest();
  const sessions = talkTo(state.sessions, state.seen && r && isAsk(r) && !first(state) ? r.tab : null);
  // never on to another session by itself: the click was meant for the one that was marked
  target ||= sessions[0]?.id ?? putKey(p!);
  const forPut = p !== undefined && target === putKey(p);
  const to = state.sessions.find((s) => s.id === target);
  const send = async (): Promise<void> => {
    if (p && forPut) return answerPut(p, putAnswer(p, t.text));
    if (!to || performance.now() < ready) return;
    ready = performance.now() + CALM_MS;
    try {
      await invoke("notch_say", { tab: to.id, text: t.text });
    } catch (e) {
      error = String(e);
      draw();
    }
  };
  const written = (tab: string): Ask | undefined => state.asks.find((a) => a.tab === tab && isWritten(a));
  const asked = (tab: string): HTMLElement | null => {
    const a = written(tab);
    return a ? h("small", null, "Answers: " + visible(writtenOf(a) ?? "")) : null;
  };
  const list = sessions.slice(0, 6).map((s) => choice(s === to, () => { target = s.id; draw(); }, s.title, asked(s.id)));
  if (p) {
    const as = putAnswer(p, t.text).choice;
    list.unshift(choice(forPut, () => { target = putKey(p); draw(); }, "Answer " + p.id + (as ? ": " + visible(as) : " in these words"), h("small", null, visible(p.ask))));
  }
  const main = button("Send", () => void send(), "nt-main");
  main.disabled = !to && !forPut;
  // It could not go, and the words still stand here.
  const there = error && to ? button("Open the terminal", () => open(to.id)) : null;
  const a = to && written(to.id);
  return [said(t), h("div", { class: "nt-options" }, list), ...(a ? reply(a) : []), h("div", { class: "nt-buttons" }, main, there, space, away)];
}

/** A no can say why, in the words that were just said. */
function because(a: Ask, t: Talk): HTMLElement[] {
  const { words } = waysOf(a);
  if (t.stage !== "heard" || !words || a.away || a.ignored) return [];
  return [h("div", { class: "nt-buttons" }, button(words.label + ", with these words", () => void way(a, words, t.text), "nt-answer"))];
}

/** A question with options is answered by voice too: the option is marked, and "Send" sends it. */
function spoken(a: Ask, n: number, t: Talk): HTMLElement[] | null {
  const qs = a.away ? null : questionsOf(a);
  if (!qs) return null;
  const heard = t.stage === "heard";
  if (heard && used !== t.text) {
    used = t.text;
    const open = qs.find((q) => !chosen.get(q.question)?.length) ?? qs[0];
    const label = meant(open, t.text);
    error = label ? "" : "That is not just one of the options. Say only its name, or choose it below.";
    if (label) chosen.set(open.question, [label]);
  }
  if (!heard) used = "";
  return [said(t), ...card(a, n)];
}

function limits(all: Limits[]): HTMLElement {
  if (!all.length) return h("div", { class: "nt-where" }, "Nothing is waiting for you.");
  const now = Date.now() / 1000;
  return h("div", { class: "nt-limits" }, all.flatMap((l) => l.windows.map((w, i) => {
    const bar = h("i", { class: level(w.percent) });
    bar.style.width = w.percent + "%";
    return [h("span", null, i ? "" : l.account), h("span", { class: "nt-dim" }, w.name), h("div", { class: "nt-bar" + (isOld(l.at, now) ? " is-old" : "") }, bar), h("span", { class: "nt-dim" }, tail(w, l.at, now))];
  })));
}

/** Nobody should say yes to a part: says how much of the details stands below what is shown. */
function below(): void {
  const text = root.querySelector<HTMLElement>(".nt-details");
  const note = root.querySelector<HTMLElement>(".nt-below");
  if (!text || !note) return;
  const style = getComputedStyle(text);
  const count = (): number => linesBelow(text, parseFloat(style.lineHeight), parseFloat(style.paddingBottom));
  if (!count()) return note.remove();
  const say = (): void => {
    const n = count();
    note.textContent = n ? `${n} more ${n === 1 ? "line" : "lines"} below` : "This is the end of it.";
  };
  text.addEventListener("scroll", say);
  say();
}

/** A card that is higher than its window scrolls. While the window still grows it does not count as one. */
const page = document.documentElement;
const fit = (): void => void page.classList.toggle("nt-long", root.getBoundingClientRect().height > window.innerHeight + 1);

function draw(): void {
  const { ask: a, of } = first(state) ?? { ask: null, of: 0 };
  const r = theRest();
  // Its buttons come and go with its machine.
  const was = shown;
  const now = (a ? "ask " + a.id : r ? restKey(r) : "") + ((a ?? (r && isAsk(r) ? r : null))?.away ? " away" : "") + (a?.ignored ? " still" : "");
  if (now !== shown) {
    shown = now;
    chosen = new Map();
    error = "";
    ready = performance.now() + CALM_MS;
  }
  const t = state.talk;
  if (!t) used = target = "";
  // The words of the person do not hide that a session stands still.
  const body = t && ((a && spoken(a, of, t)) ?? [...talking(t), ...(a ? [waitsRow(wants(a) + " · " + where(a), () => open(a.tab)), ...because(a, t)] : [])]);
  // drawn again is not begun again: it stays where the person has scrolled to
  const at = was === shown ? [page.scrollTop, root.querySelector(".nt-details")?.scrollTop ?? 0] : [0, 0];
  clear(root);
  if (error) root.append(wrong(error));
  if (body) root.append(...body);
  else if (a) root.append(...card(a, of));
  else if (state.waiting.length || r) {
    root.append(...state.waiting.map((w) => waitsRow(w.title, () => open(w.id))));
    // It may lie here for days, and what is left of the limits is looked up here too.
    if (r) root.append(...(isAsk(r) ? writtenCard(r) : putCard(r)), ...(state.limits.length ? [limits(state.limits)] : []));
    else root.append(h("div", { class: "nt-buttons" }, h("span", { class: "nt-space" }), button("Later", () => void invoke("notch_later"), "nt-quiet")));
  } else root.append(limits(state.limits));
  if (going) for (const b of root.querySelectorAll<HTMLButtonElement>(".nt-option, .nt-answer")) b.disabled = true;
  const text = root.querySelector(".nt-details");
  if (text) text.scrollTop = at[1];
  below();
  page.scrollTop = at[0];
  watch();
  void invoke("notch_height", { height: Math.ceil(root.getBoundingClientRect().height) }).then(fit);
}
window.addEventListener("resize", fit);

let asked = 0;
async function refresh(): Promise<void> {
  const mine = ++asked;
  // The main window may have changed how it looks since; nobody tells it here.
  lookAgain();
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

onContrast(() => lookAgain());
void listen("tether://notch", () => void refresh());
void refresh();
