import "./shelf.css";
import { listen } from "@tauri-apps/api/event";
import { api, type AskAnswer, type ShelfAnswer } from "../api";
import type { AppCtx } from "../ctx";
import { basename, clear, h, relTime } from "../dom";
import { machineName } from "../names";
import { answers, details, DOUBT, folder, isForm, questionsOf, replyOf, visible, waits, wants, waysOf, writtenOf, yesOrNo, type Ask, type Way } from "../notch/pure";
import { errText } from "../sessions/modal";
import { answerText, history, inTurn, isHere, keyOf, onItsWay, parts, queue, soonHeard, unread, type Item } from "./pure";
import { onlyStill } from "../ui/still";
import { as, asNow, OTHER } from "../ui/who";

/** As in the backend: until then an answer can be taken back. */
const UNDO_MS = 5000;
const FAR_MS = 20_000;
/** For a machine that did not answer. */
const FAR_LATER_MS = 120_000;

interface Far { all: Item[]; next: number; look: () => Promise<void> }

/** What sessions put aside for the person, here and on paired machines. */
export function mountShelf(el: HTMLElement, ctx: AppCtx, onCount: (n: number) => void, openTab: (tab: string, keyboard: boolean) => boolean, heard: (asks: Ask[]) => void): { /** Brings the card of this question in sight. */ show(a: Ask): void } {
  const places = new Map<string, Far>();
  let asks: Ask[] = [];
  /** Those that were answered in this window, and those whose terminal was brought up. */
  const mine = new Set<number>();
  const brought = new Set<number>();
  let past = false;
  let problem: string | null = null;
  /** What was typed and not sent, by question. */
  const drafts = new Map<string, string>();
  const open = new Set<string>();
  const drawn = new Map<string, { as: string; el: HTMLElement }>();

  const summary = h("span", { class: "shf-sum" });
  const tabNow = h("button", { class: "prs-view", type: "button" }, "Waiting");
  const tabPast = h("button", { class: "prs-view", type: "button" }, "History");
  const find = h("input", { class: "prs-find shf-find", type: "search", placeholder: "Search the history" });
  find.spellcheck = false;
  const list = h("div", { class: "shf-list", "data-agent": "never" });
  const watch = onlyStill(list, "button");
  clear(el);
  el.appendChild(h("div", { class: "shf-root" }, h("div", { class: "shf-head", "data-agent": "free" }, tabNow, tabPast, summary), find, list));

  const all = (): Item[] => [...places.values()].flatMap((p) => p.all);

  const say = (e: unknown) => ctx.toast(errText(e), "error");

  const send = async (q: Item, a: Partial<ShelfAnswer>) => {
    const comment = (drafts.get(keyOf(q)) ?? "").trim();
    // It may go to another machine: one answer at a time, and it shows that it is on its way.
    const card = drawn.get(keyOf(q))?.el;
    if (card?.inert) return;
    if (card) card.inert = true;
    try {
      await api.shelfAnswer(q.machine, q.uid, q.at, { choice: null, done: false, dropped: false, comment, ...a });
      drafts.delete(keyOf(q));
      window.setTimeout(() => void look(q.machine), UNDO_MS + 500);
    } catch (e) {
      say(e);
    }
    if (card) card.inert = false;
    await look(q.machine);
  };

  /** False: it was not given. */
  const answerAsk = async (a: Ask, how: AskAnswer): Promise<boolean> => {
    // It may go to another machine: one answer at a time.
    const card = drawn.get("ask " + a.id)?.el;
    if (card?.inert) return false;
    if (card) card.inert = true;
    let done = true;
    try {
      mine.add(a.id);
      await api.askAnswer(a.id, how);
    } catch (e) {
      done = false;
      mine.delete(a.id);
      say(e);
    }
    if (card) card.inert = false;
    await lookAsks();
    return done;
  };

  /** Goes to the session that asks, also when it has no tab here yet. */
  const showAsk = async (a: Ask) => {
    const go = asNow();
    // Its tab may have come or gone since it was asked.
    await lookAsks();
    const tab = asks.find((x) => x.id === a.id)?.tab ?? a.tab;
    if (tab !== null && go(() => openTab(tab, true))) return;
    await go(() => findSession(a.machine, (r) => r.sessionId === a.session));
  };

  /**
   * Claude has not taken an answer, and only its terminal helps: it comes up. The keyboard stays where
   * it is, or the next key would answer. Who works at something else here is only told.
   */
  const bring = (a: Ask) => {
    brought.add(a.id);
    if (a.tab !== null && (mine.has(a.id) || !document.hasFocus()) && as(OTHER, () => openTab(a.tab!, false))) return;
    ctx.toast("Claude did not take an answer and still asks: " + folder(a.cwd) + ". Answer it in its terminal.", "error");
  };

  /** The person's alone: no session presses or fills this, not even when it asks first. */
  const own = (card: HTMLElement): HTMLElement => {
    card.dataset.agent = "never";
    return card;
  };

  /** One that stops its session: the same that stands in its tab, at the top of the screen and on the phone. */
  const stopCard = (a: Ask) => {
    const go = h("button", { class: "shf-who", type: "button", title: "Go to this session" }, folder(a.cwd));
    const show = () => void showAsk(a);
    go.addEventListener("click", show);
    const top = h("div", { class: "shf-meta" }, h("b", { class: "shf-id is-stop" }, wants(a)), go, a.agent && h("span", null, "agent " + visible(a.agent)), a.machine !== "local" && h("span", { class: "shf-far" }), h("span", { class: "shf-when" }, relTime(a.at)));
    const small = (label: string, run: () => void, main = false) => {
      const b = h("button", { class: "ses-btn ses-small" + (main ? " ses-primary" : ""), type: "button" }, label);
      b.addEventListener("click", run);
      return b;
    };
    if (a.ignored) return h("section", { class: "shf-card is-stop" }, top, h("div", { class: "shf-ask" }, "Claude still asks. Your answer was not taken: " + visible(a.sent ?? "")), h("p", null, "Answer it in its terminal."), h("div", { class: "shf-own" }, small("Go to its terminal", show, true)));
    // Not "answered": Claude has not said yet that it was taken.
    if (a.sent !== null) return h("section", { class: "shf-card is-stop is-given" }, top, h("div", { class: "shf-answer" }, "Sent: " + visible(a.sent)));
    const { yes, words, no, terminal } = waysOf(a);
    const way = (w: Way, words?: string) => answerAsk(a, { kind: "way", way: w.id, words });
    // A form is filled in on the page of its session.
    const last = isForm(a) ? small("Fill it in", show, true) : terminal && small(terminal.label, () => {
      const go = asNow();
      void way(terminal).then((done) => (done ? go(() => showAsk(a)) : undefined));
    }, terminal.main);
    if (last && !isForm(a)) last.title = "This card goes, and the terminal alone asks";
    const written = writtenOf(a);
    if (written) {
      // All of the reply: what a yes would allow may stand above the question, or in the code below it.
      const all = replyOf(a);
      const text = h("input", { class: "ses-input shf-text", type: "text", placeholder: "Your answer, in your own words" });
      text.setAttribute("aria-label", "Your answer to: " + written);
      const go = small("Send", () => {
        if (go.disabled) return;
        // Typing it there takes a moment: once is enough.
        go.disabled = true;
        void answerAsk(a, { kind: "words", text: text.value }).then(() => void (go.disabled = !text.value.trim()));
      }, true);
      go.disabled = true;
      text.addEventListener("input", () => void (go.disabled = !text.value.trim()));
      text.addEventListener("keydown", (e) => {
        if (e.key === "Enter" && !e.isComposing) go.click();
      });
      const away = small("Put away", () => void answerAsk(a, { kind: "deny" }));
      away.title = "Take it off this list. Nothing is said to the session.";
      return h("section", { class: "shf-card is-stop" }, top, h("div", { class: "shf-ask" }, visible(written)), all && h("pre", { class: "shf-what-now" }, visible(all)), h("div", { class: "shf-own" }, text, go), h("div", { class: "shf-own is-send" }, small("Open its tab", show), away));
    }
    const qs = questionsOf(a);
    if (!qs && a.ways.length) {
      const why = h("input", { class: "ses-input shf-text", type: "text", placeholder: a.tool === "ExitPlanMode" ? "What to change in it" : "Why not, or what to do instead" });
      why.setAttribute("aria-label", why.placeholder);
      const refuse = words && small(words.label, () => void way(words, why.value.trim() || undefined));
      why.addEventListener("keydown", (e) => {
        if (e.key === "Enter" && !e.isComposing && why.value.trim()) refuse?.click();
      });
      const choices = yes.map((w) => {
        const b = h("button", { class: "shf-choice" + (w.main ? " is-best" : ""), type: "button" }, h("span", { class: "shf-label" }, w.label), w.what && h("span", { class: "shf-what is-exact" }, visible(w.what)));
        b.addEventListener("click", () => void way(w));
        return b;
      });
      return h(
        "section",
        { class: "shf-card is-stop" },
        top,
        a.long ? h("p", null, "It is too long to show here. Read it in its tab.") : h("pre", { class: "shf-what-now" }, details(a)),
        a.doubt && h("p", null, DOUBT),
        choices.length > 0 && h("div", { class: "shf-choices" }, choices),
        refuse && h("div", { class: "shf-own" }, why, refuse),
        h("div", { class: "shf-own is-send" }, no.map((w) => small(w.label, () => void way(w))), last),
      );
    }
    if (!qs) {
      if (!yesOrNo(a)) return h("section", { class: "shf-card is-stop" }, top, a.long && h("p", null, "It is too long to show here. Read it in its tab."), h("div", { class: "shf-own" }, small("Open its tab", show)));
      return h("section", { class: "shf-card is-stop" }, top, h("pre", { class: "shf-what-now" }, details(a)), h("div", { class: "shf-own" }, small("Allow once", () => void answerAsk(a, { kind: "allow" }), true), small("No", () => void answerAsk(a, { kind: "deny" }))));
    }
    const chosen = new Map<string, string[]>();
    const own = new Map<string, string>();
    const direct = qs.length === 1 && !qs[0].multi;
    const send = () => {
      const all = answers(qs, chosen, own);
      if (all) void answerAsk(a, { kind: "choose", answers: all });
    };
    const go2 = small("Send", send, true);
    const fit = () => void (go2.disabled = !answers(qs, chosen, own));
    const parts = qs.map((q) => {
      const buttons = q.options.map((o) => {
        const b = h("button", { class: "shf-choice", type: "button" }, h("span", { class: "shf-label" }, visible(o.label)), o.description && h("span", { class: "shf-what" }, visible(o.description)));
        if (!direct) b.setAttribute("aria-pressed", "false");
        b.addEventListener("click", () => {
          // This one alone is the answer. When it does not arrive, Send still means the words that stand there.
          if (direct) return void answerAsk(a, { kind: "choose", answers: { [q.question]: o.label } });
          const now = chosen.get(q.question) ?? [];
          chosen.set(q.question, !q.multi ? [o.label] : now.includes(o.label) ? now.filter((l) => l !== o.label) : [...now, o.label]);
          buttons.forEach((x, i) => x.setAttribute("aria-pressed", String(!!chosen.get(q.question)?.includes(q.options[i].label))));
          fit();
        });
        return b;
      });
      const text = h("input", { class: "ses-input shf-text", type: "text", placeholder: "Something else" });
      text.setAttribute("aria-label", "Your own words for: " + visible(q.question));
      text.addEventListener("input", () => {
        own.set(q.question, text.value);
        fit();
      });
      text.addEventListener("keydown", (e) => {
        if (e.key === "Enter" && !e.isComposing) send();
      });
      return h("div", null, h("div", { class: "shf-ask" }, visible(q.question) + (q.multi ? " (more than one is fine)" : "")), h("div", { class: "shf-choices" }, buttons), h("div", { class: "shf-own" }, text));
    });
    fit();
    return h("section", { class: "shf-card is-stop" }, top, parts, h("div", { class: "shf-own is-send" }, last, go2));
  };

  type Row = Awaited<ReturnType<typeof api.listSessions>>[number];
  /** Opens the session that fits the first of these. */
  const findSession = async (machine: string, ...fits: ((r: Row) => boolean)[]) => {
    const go = asNow();
    try {
      const rows = await api.listSessions(machine);
      const s = fits.map((f) => rows.find(f)).find((r) => r);
      if (s) go(() => ctx.openSession(s));
      else ctx.toast("This session is not in the list any more.", "hint");
    } catch (e) {
      say(e);
    }
  };
  const goTo = (q: Item) => findSession(q.machine, (r) => q.by.session !== null && r.sessionId === q.by.session, (r) => q.tab !== null && r.live?.pid === q.by.pid);

  const meta = (q: Item) => {
    const who = h("button", { class: "shf-who", type: "button", title: "Go to this session" }, q.by.title);
    who.addEventListener("click", () => void goTo(q));
    return h(
      "div",
      { class: "shf-meta" },
      h("b", { class: "shf-id is-" + q.kind, title: q.kind === "question" ? "A question" : "An open question" }, q.id),
      h("span", { title: q.project }, basename(q.project)),
      who,
      q.machine !== "local" && h("span", null, machineName(q.machine)),
      h("span", { class: "shf-when" }, relTime(q.at)),
    );
  };

  const more = (q: Item) => {
    const some = parts(q.more);
    if (!some.length) return null;
    const d = h(
      "details",
      { class: "shf-more" },
      h("summary", null, "More"),
      some.map((p) => h("div", { class: "shf-part" }, h("h4", null, p.title), p.text ? h("p", null, visible(p.text)) : h("ul", null, p.list!.map((t) => h("li", null, visible(t)))))),
    );
    d.open = open.has(keyOf(q));
    d.addEventListener("toggle", () => void (d.open ? open.add(keyOf(q)) : open.delete(keyOf(q))));
    return d;
  };

  const card = (q: Item) => {
    const text = h("textarea", { class: "ses-input shf-text", rows: 1, placeholder: q.options.length ? "Something else, or a comment" : "Answer or comment" });
    text.setAttribute("aria-label", "Your own words for " + q.id);
    text.value = drafts.get(keyOf(q)) ?? "";
    const go = h("button", { class: "ses-btn ses-small", type: "button" }, "Send");
    const fit = () => {
      go.disabled = !text.value.trim();
      text.style.height = "auto";
      if (text.scrollHeight) text.style.height = `min(16rem, ${text.scrollHeight + 2}px)`;
      text.style.overflowY = text.scrollHeight > 160 ? "auto" : "";
    };
    text.addEventListener("input", () => {
      drafts.set(keyOf(q), text.value);
      fit();
    });
    text.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" || !(e.metaKey || e.ctrlKey) || go.disabled) return;
      e.preventDefault();
      void send(q, {});
    });
    go.addEventListener("click", () => void send(q, {}));
    go.disabled = !text.value.trim();
    const choices = q.options.map((o, i) => {
      const b = h(
        "button",
        { class: "shf-choice" + (i === q.recommended ? " is-best" : ""), type: "button" },
        h("span", { class: "shf-label" }, visible(o.label), i === q.recommended && h("i", null, "Recommended")),
        o.what && h("span", { class: "shf-what" }, visible(o.what)),
        i === q.recommended && q.because && h("span", { class: "shf-what" }, visible(q.because)),
      );
      b.addEventListener("click", () => void send(q, { choice: o.label }));
      return b;
    });
    const done = h("button", { class: "ses-btn ses-small ses-primary", type: "button" }, "Done");
    done.addEventListener("click", () => void send(q, { done: true }));
    const drop = h("button", { class: "shf-drop", type: "button", title: "The session is told to decide itself, or to leave it" }, "Don't answer");
    drop.addEventListener("click", () => void send(q, { dropped: true }));
    return h(
      "section",
      { class: "shf-card", "aria-label": q.id },
      meta(q),
      h("div", { class: "shf-ask" }, visible(q.ask)),
      q.more.steps.length > 0 && h("ol", { class: "shf-steps" }, q.more.steps.map((t) => h("li", null, visible(t)))),
      choices.length > 0 && h("div", { class: "shf-choices" }, choices),
      h("div", { class: "shf-own" }, text, go, q.kind === "open" && done),
      h("div", { class: "shf-foot" }, more(q), drop),
    );
  };

  const small = (label: string, run: () => Promise<unknown>, q: Item) => {
    const b = h("button", { class: "ses-btn ses-small", type: "button" }, label);
    b.addEventListener("click", () => {
      b.disabled = true;
      void run().catch(say).then(() => look(q.machine));
    });
    return b;
  };

  const sent = (q: Item) =>
    h(
      "div",
      { class: "shf-sent" },
      meta(q),
      h("div", { class: "shf-ask" }, visible(q.ask)),
      h("div", { class: "shf-answer" }, visible(answerText(q))),
      h(
        "div",
        { class: "shf-way" },
        h("span", null, onItsWay(q, Date.now(), UNDO_MS)),
        q.tab !== null && q.held === "typed" && small("Nothing stands there, tell it", () => api.shelfWake(q.machine, q.uid), q),
        q.tab === null && small("Open it", () => goTo(q), q),
        small("Take back", () => api.shelfUndo(q.machine, q.uid), q),
      ),
    );

  const old = (q: Item) => {
    const d = h(
      "details",
      { class: "shf-old" },
      h("summary", null, h("b", { class: "shf-id is-" + q.kind }, q.id), h("span", { class: "shf-ask" }, visible(q.ask)), h("span", { class: "shf-answer" }, visible(answerText(q)))),
      meta(q),
      q.options.length > 0 && h("div", { class: "shf-part" }, h("h4", null, "The choices"), h("ul", null, q.options.map((o, i) => h("li", null, visible(o.label) + (i === q.recommended ? " (recommended)" : "") + (o.what ? ": " + visible(o.what) : ""))))),
      q.more.steps.length > 0 && h("div", { class: "shf-part" }, h("h4", null, "Steps"), h("ol", null, q.more.steps.map((t) => h("li", null, visible(t))))),
      parts(q.more).map((p) => h("div", { class: "shf-part" }, h("h4", null, p.title), p.text ? h("p", null, visible(p.text)) : h("ul", null, p.list!.map((t) => h("li", null, visible(t)))))),
    );
    d.open = open.has("old " + keyOf(q));
    d.addEventListener("toggle", () => void (d.open ? open.add("old " + keyOf(q)) : open.delete("old " + keyOf(q))));
    return d;
  };

  const note = (...t: string[]) => h("div", { class: "prs-note" }, t.map((x) => h("div", null, x)));

  /** The same element as long as it says the same, so that nobody is interrupted while typing. */
  const kept = (key: string, as: string, make: () => HTMLElement): HTMLElement => {
    const had = drawn.get(key);
    if (had?.as === as) return had.el;
    const made = { as, el: make() };
    drawn.set(key, made);
    return made.el;
  };

  const timedAt = (e: HTMLElement, at: number): HTMLElement => {
    e.querySelector(".shf-when")!.textContent = relTime(at);
    return e;
  };
  const timed = (e: HTMLElement, q: Item) => timedAt(e, q.at);

  const head = (text: string) => kept("head " + text, text, () => h("h3", { class: "shf-title" }, text));

  const draw = () => {
    const items = all();
    const ws = ctx.getWorkspace();
    const now = queue(items, ws);
    const stopped = asks.filter(waits).length;
    onCount(now.length + stopped);
    tabNow.classList.toggle("is-on", !past);
    tabPast.classList.toggle("is-on", past);
    find.style.display = past ? "" : "none";
    const here = now.filter((q) => isHere(q, ws)).length;
    const still = stopped ? `${stopped} stopped` : "";
    const wait = now.length ? `${now.length} waiting` + (here && here < now.length ? `, ${here} in this project` : "") : "";
    summary.textContent = past ? "" : [still, wait].filter(Boolean).join(", ");
    const out: HTMLElement[] = [];
    if (problem) out.push(kept("problem", problem, () => note(problem!)));
    if (past) {
      for (const g of history(items, ws, find.value)) {
        out.push(head(basename(g.project) + (g.machine === "local" ? "" : " · " + machineName(g.machine))));
        for (const q of g.items) out.push(kept("old " + keyOf(q), JSON.stringify(q.answer) + q.withdrawn, () => old(q)));
      }
      if (!out.length) out.push(kept("none", find.value, () => note(find.value ? "Nothing fits." : "Nothing has been answered yet.")));
    } else {
      const way = unread(items);
      if (asks.length) out.push(head(asks.length > 1 ? "These sessions stand still" : "This session stands still"));
      for (const a of asks) {
        const c = timedAt(kept("ask " + a.id, JSON.stringify([a.sent, a.ignored, a.doubt]), () => own(stopCard(a))), a.at);
        const far = c.querySelector(".shf-far");
        if (far) far.textContent = machineName(a.machine) + (a.away ? ", does not answer now" : "");
        out.push(c);
      }
      if (asks.length && now.length && !(here && here < now.length)) out.push(head("These can wait"));
      for (const [title, some] of [["This project", now.slice(0, here)], ["Other projects", now.slice(here)]] as const) {
        if (some.length && here && here < now.length) out.push(head(title));
        for (const q of some) out.push(timed(kept(keyOf(q), "waits", () => card(q)), q));
      }
      if (way.length) out.push(head("Answered, on the way"));
      for (const q of way) out.push(timed(kept(keyOf(q), onItsWay(q, Date.now(), UNDO_MS), () => sent(q)), q));
      if (!out.length) out.push(kept("none", "", () => note("Nothing waits for you.", "Sessions put questions here that they can work without for a while. What stops them is still asked in their tab.")));
    }
    const before = [...list.children];
    for (const c of before) if (!out.includes(c as HTMLElement)) c.remove();
    out.forEach((c, i) => {
      if (list.children[i] !== c) list.insertBefore(c, list.children[i] ?? null);
    });
    // Something may have come or gone above what is there: buttons stand where others stood.
    watch();
    const alive = new Set(out);
    for (const [k, d] of drawn) if (!alive.has(d.el)) drawn.delete(k);
  };

  const look = (machine: string): Promise<void> => {
    const p: Far = places.get(machine) ?? { all: [], next: 0, look: inTurn(() => lookNow(machine, p)) };
    places.set(machine, p);
    return p.look();
  };

  const lookNow = async (machine: string, p: Far): Promise<void> => {
    p.next = Date.now() + FAR_MS;
    try {
      const got = await api.shelfShow(machine);
      p.all = got.all.map((q) => ({ ...q, machine }));
      if (machine === "local") problem = got.problem;
      // Its session may be told, or may read it, without a word to this window.
      if (p.all.some((q) => soonHeard(q, Date.now()))) p.next = Date.now() + 3000;
    } catch (e) {
      // One that is away or older keeps what it last said.
      if (machine === "local") problem = errText(e);
      else p.next = Date.now() + FAR_LATER_MS;
    }
    draw();
  };

  const lookAsks = inTurn(async () => {
    try {
      asks = await api.askShow();
      heard(asks);
      for (const all of [mine, brought]) for (const id of all) if (!asks.some((a) => a.id === id)) all.delete(id);
      for (const a of asks) if (a.ignored && !brought.has(a.id)) bring(a);
    } catch (e) {
      // What stood there stays: an empty list would say that nothing waits.
      void api.log("error", "questions that stop: " + errText(e));
    }
    draw();
  });

  const round = async () => {
    if (document.hidden) return;
    const machines = (await api.listMachines()).filter((m) => m.kind !== "ssh").map((m) => m.id);
    for (const id of places.keys()) if (!machines.includes(id)) places.delete(id);
    for (const id of machines) {
      const p = places.get(id);
      const due = !p || Date.now() >= p.next;
      if (due && (id !== "local" || !p || p.all.some((q) => soonHeard(q, Date.now())))) void look(id);
    }
  };

  tabNow.addEventListener("click", () => ((past = false), draw()));
  tabPast.addEventListener("click", () => ((past = true), draw()));
  find.addEventListener("input", draw);
  ctx.on("workspace", draw);
  void listen<string>("tether://shelf", (e) => void look(e.payload || "local"));
  void listen("tether://asks", () => void lookAsks());
  void lookAsks();
  window.addEventListener("focus", () => {
    for (const p of places.values()) p.next = 0;
    void round().catch(() => {});
  });
  window.setInterval(() => void round().catch(() => {}), 3000);
  void round().catch((e: unknown) => void api.log("error", "questions: " + errText(e)));
  draw();
  return {
    show(a) {
      past = false;
      draw();
      const card = drawn.get("ask " + a.id)?.el;
      if (!card) return ctx.toast("This question is not asked any more.", "hint");
      card.scrollIntoView({ block: "nearest" });
      // The keyboard goes to the card and not into it: no key answers anything yet.
      card.tabIndex = -1;
      card.focus({ preventScroll: true });
    },
  };
}

