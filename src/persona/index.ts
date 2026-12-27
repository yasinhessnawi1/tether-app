import "./persona.css";
import { api, type PersonaChanged, type PersonaEvent, type PersonaShown, type PersonaState } from "../api";
import type { AppCtx } from "../ctx";
import { clear, h } from "../dom";
import { IS_MAC } from "../platform";
import { startLogin } from "../sessions/dialogs";
import { errText } from "../sessions/modal";
import type { ClaudeTabs } from "../terminal/index";
import { acceptView } from "./accept";
import { calmButton } from "./button";
import { mountKnown, type Known } from "./known";
import { buttonsOf, looks, mayWake, needsTerminal, stateLine, USED_WHAT, usedLine } from "./pure";
import { mountSetup, type Setup } from "./setup";
import { side } from "./side";
import { mountTalk, type Talk } from "./talk";
import { mountScreen } from "./terminal";
import { asNow } from "../ui/who";

/** There is one now, above all projects. */
const WHO = "varde";
const EVERY_MS = 60_000;
/** While it is awake and in front. */
const STATE_MS = 1000;
/** Below this the overview stands under the talk. */
const NARROW = 820;
const LS_NAME = "tether.persona.name";

/** What would be lost with it when Tether ends now. */
export interface PersonaBusy {
  name: string;
  /** Words wait for it, or an answer is under way. */
  answers: boolean;
  /** Something stands in a field that was not sent. */
  draft: boolean;
}

/**
 * The tab of the persona. What stands in it comes from sessions and notes, so it is only ever put in as
 * plain text, and nothing of it leaves the pane: a toast has no word of it, and there is no dialog. To look at the tab starts nobody.
 */
export function mountPersona(ctx: AppCtx, tabs: ClaudeTabs, showQuestions: () => void): { toggle(): void; busy(): Promise<PersonaBusy> } {
  let on = false;
  let timer: number | null = null;
  let busy = false;
  let again = false;
  let shown: PersonaShown | null = null;
  let drawn = "";
  let changedAs = "";
  let setup: Setup | null = null;
  let settings = false;
  let talk: Talk | null = null;
  /** The page "What it knows", while it stands in place of the side. */
  let known: Known | null = null;

  const label = h("span", { class: "term-tab-title" }, localStorage.getItem(LS_NAME) || "Persona");
  const button = h("button", { class: "term-tab", type: "button", role: "tab", title: `All your projects, and a talk about them (${IS_MAC ? "Cmd+J" : "Ctrl+Shift+J"})`, "data-private": "", "data-agent": "never" }, label);
  const problem = h("div", { class: "psn-problem", role: "alert" });
  const changed = h("div", null);
  const content = h("div", null, h("div", { class: "psn-page psn-dim" }, "Looking at your projects."));
  const body = h("div", { class: "psn-body" }, changed, content);
  const main = h("div", { class: "psn-main" }, body);
  const now = h("span", { class: "psn-what", role: "status" });
  const used = h("span", { class: "psn-dim", title: USED_WHAT });
  const small = (text: string, run: () => void) => h("button", { class: "ses-btn ses-small", type: "button", onClick: run }, text);
  const retry = small("Try again", () => void act(() => api.personaAgain(WHO, 100, 30)));
  const sleep = small("Let it sleep", () => void act(() => api.personaEnd(WHO)));
  const terminal = small("Terminal", () => toTerminal());
  /** Accounts on which Claude asks something first. */
  const asks = h("span", { class: "psn-asks" });
  let asksAs = "";
  // The key of the window for its next part presses this one, while the keyboard is on this page.
  terminal.dataset.key = "part";
  terminal.title = `The real terminal it runs in (${IS_MAC ? "Cmd+E" : "Ctrl+Shift+E"})`;
  const toggle = h("input", { type: "checkbox", role: "switch" });
  const bar = h("div", { class: "psn-bar", hidden: true }, now, used, asks, retry, sleep, terminal, h("label", { class: "psn-switch" }, toggle, "On"));
  const screen = mountScreen(ctx, WHO, (e) => say(errText(e)));
  const pane = h("div", { class: "psn-root", tabIndex: -1, "data-private": "", "data-agent": "never" }, problem, bar, screen.el, main);
  new ResizeObserver(() => pane.classList.toggle("psn-narrow", pane.clientWidth < NARROW)).observe(pane);

  /** Of a click, until the next one. */
  let failed = "";
  const say = (text: string) => {
    failed = text;
    const all = [failed, shown?.problem].filter(Boolean).join(" ");
    // It is read aloud each time it is set.
    if (problem.textContent !== all) problem.textContent = all;
  };

  // ---------------------------------------------------------------- the one that is awake

  let state: PersonaState | null = null;
  let acting = false;
  let asked = 0;
  let ticks: number | null = null;
  /** The person wants to see its terminal. */
  let wanted = false;
  /** One click starts it once. */
  let waking = false;
  /** Said beside its state until it starts again. */
  let note = "";

  const showTerminal = (is: boolean) => {
    wanted = is;
    drawState();
    if (is) screen.focus();
    else talk?.focus();
  };

  /** The button and the shortcut. One that needs an answer is shown anyway, so they go there and back. */
  const toTerminal = () => {
    if (!state || !needsTerminal(state.state)) return showTerminal(!wanted);
    if (screen.focused()) talk?.focus();
    else screen.focus();
  };

  const drawState = () => {
    const s = state;
    // One that runs can always be stopped, whatever became of its settings.
    const there = s !== null && (s.state !== "asleep" || (!!shown?.setUp && !settings));
    bar.hidden = !there;
    const needed = s !== null && needsTerminal(s.state);
    if (s?.state !== "asleep") note = "";
    const see = there && s.tab !== null && (wanted || needed);
    screen.show(see ? s.tab : null);
    terminal.setAttribute("aria-expanded", String(see));
    if (!there) return;
    const b = buttonsOf(s.state);
    const why = s.state === "asleep" && s.waits === null && shown?.on && shown.whyNot ? " " + shown.whyNot : "";
    const text = stateLine(s, shown?.bounds?.name ?? (label.textContent || "It"), shown?.on) + note + why;
    // It is read aloud at each change.
    if (now.textContent !== text) now.textContent = text;
    used.textContent = shown ? usedLine(shown.today, s.account) : "";
    // It answers no question while it thinks.
    const open = b.stop ? [] : s.asks;
    const as = JSON.stringify(open);
    if (as !== asksAs) {
      asksAs = as;
      asks.replaceChildren(
        ...open.map((a) => {
          const go = calmButton(`Answer Claude on ${a.name}`, () => void act(() => api.personaAnswer(WHO, a.configDir, 100, 30)));
          go.title = "Claude asks something on this account before it can be used";
          return go;
        }),
      );
    }
    retry.hidden = !b.again;
    sleep.hidden = !b.sleep;
    terminal.hidden = s.tab === null;
    const word = needed ? "Go to the terminal" : "Terminal";
    if (terminal.textContent !== word) terminal.textContent = word;
    retry.disabled = sleep.disabled = acting;
    if (!acting) toggle.checked = !!shown?.on;
    toggle.disabled = acting;
    talk?.thinks(b.stop);
  };

  const lookState = async () => {
    const n = ++asked;
    try {
      const got = await api.personaState(WHO);
      if (n !== asked) return;
      // When Claude asks something, the button leads to its terminal. A key that was meant for something else must not answer.
      state = got;
    } catch (e) {
      if (n === asked) say(errText(e));
    }
    const often = on && state !== null && (state.state !== "asleep" || state.waits !== null);
    if (often && ticks === null) ticks = window.setInterval(() => void (document.hidden || lookState()), STATE_MS);
    if (!often && ticks !== null) {
      window.clearInterval(ticks);
      ticks = null;
    }
    drawState();
  };

  const act = async (what: () => Promise<unknown>) => {
    if (acting) return;
    acting = true;
    say("");
    drawState();
    try {
      await what();
    } catch (e) {
      say(errText(e));
    } finally {
      acting = false;
    }
    await lookState();
  };

  const turn = (to: boolean) =>
    void act(async () => {
      await api.personaSwitch(to);
      if (!shown) return;
      shown.on = to;
      talk?.update(shown);
    }).then(look);
  toggle.addEventListener("change", () => turn(toggle.checked));

  /** At a click into the field, or when the person writes there. */
  const wake = (): boolean => {
    if (waking || acting || !mayWake(shown, state)) return false;
    waking = true;
    void act(() => api.personaStart(WHO, 100, 30)).finally(() => (waking = false));
    return true;
  };

  const heard = (e: PersonaEvent) => {
    if (e.kind === "lookAgain") return void look();
    if (e.kind === "places") {
      if (!shown) return;
      shown.places = e.places;
      return talk?.update(shown);
    }
    if (e.kind === "today" && shown) shown.today = e.today;
    // Its answer grows many times a second.
    if (e.kind === "live") return;
    void lookState();
  };

  // ---------------------------------------------------------------- the side

  const add = h("input", { class: "ses-input", type: "text", maxLength: 120, "aria-label": "Something for our list", "data-key": "add" });
  add.placeholder = "Something for our list";
  const list = async (op: "add" | "done" | "drop" | "order", items: { id?: string; text?: string }[]) => {
    say("");
    try {
      const got = await api.personaList(WHO, op, items);
      if (shown) shown.list = got;
      if (op === "add") add.value = "";
      draw();
    } catch (e) {
      say(errText(e));
    }
  };
  const addNow = () => void (add.value.trim() && list("add", [{ text: add.value }]));
  add.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.isComposing && !e.repeat) addNow();
  });
  const adding = h("div", { class: "psn-add" }, add, small("Add", addNow));

  const accept = (c: PersonaChanged, take: boolean) => void act(async () => {
      await api.personaAccept(c.file, c.sha, take);
      if (c.file.startsWith("talks/")) talk?.again();
    }).then(look);

  const login = async (a: PersonaShown["accounts"][number]) => {
    say("");
    try {
      const p = (await api.listProfiles("local")).find((x) => x.configDir === a.configDir);
      if (p) await startLogin(ctx, "local", a.name, p.envConfigDir);
      else say("This account is not here any more.");
    } catch (e) {
      say(errText(e));
    }
  };

  const drawChanged = (s: PersonaShown) => {
    const as = JSON.stringify(s.changed);
    if (as === changedAs) return;
    changedAs = as;
    clear(changed);
    const view = acceptView(s.changed, accept);
    if (view) changed.append(view);
  };

  /** They are drawn at once: to look everywhere takes a moment. */
  const noted = (notes: PersonaShown["notes"]) => {
    if (!shown) return;
    shown.notes = notes;
    talk?.update(shown);
    known?.update(shown);
  };

  const undo = async (note: string) => {
    say("");
    try {
      await api.personaNote(WHO, note, "back");
      noted((shown?.notes ?? []).map((n) => (n.id === note ? { ...n, state: "back" } : n)));
    } catch (e) {
      say(errText(e));
    }
  };

  const knows = () => {
    known = mountKnown({
      id: WHO,
      close() {
        known = null;
        drawn = "";
        draw();
        body.scrollTop = 0;
        content.querySelector<HTMLElement>("[data-key=knows]")?.focus();
      },
      failed: (e) => say(errText(e)),
      went: () => say(""),
      told: (text) => ctx.toast(text),
      changed: noted,
      anew: () => api.personaAnew(WHO).finally(() => void lookState()),
    });
    say("");
    draw();
    body.scrollTop = 0;
    known?.focus();
  };

  const draw = () => {
    const s = shown;
    if (!s) return;
    say(failed);
    drawChanged(s);
    const talks = s.setUp && !settings;
    const first = talks && !talk;
    if (first) {
      talk = mountTalk({ id: WHO, open: (ref) => void open(ref), wake, on: () => turn(true), changed: heard, undo: (n) => void undo(n), failed: (e) => say(errText(e)), went: () => say("") });
      main.prepend(talk.el);
    }
    if (talk) {
      talk.el.hidden = !talks;
      talk.update(s);
      // It was not there yet when the tab came to the front.
      if (first && document.activeElement === pane) talk.focus();
    }
    drawState();
    const name = s.bounds?.name;
    if (name && name !== label.textContent) {
      label.textContent = name;
      try {
        localStorage.setItem(LS_NAME, name);
      } catch {
        /* the usual word next time */
      }
    }
    if (!s.bounds) {
      setup = null;
      drawn = "";
      content.replaceChildren(h("div", { class: "psn-page psn-dim" }, s.whyNot));
      return;
    }
    if (!s.setUp || settings) {
      known = null;
      if (setup) return setup.update(s);
      setup = mountSetup(s, (saved) => {
        settings = false;
        setup = null;
        drawn = "";
        if (saved) {
          const ran = state !== null && state.state !== "asleep";
          void lookState().then(() => {
            if (!ran || state?.state !== "asleep") return;
            note = " It was put to sleep, and starts with what you saved.";
            drawState();
          });
          content.replaceChildren(h("div", { class: "psn-page psn-dim" }, "Saved. Looking at your projects."));
          void look();
        } else draw();
        drawState();
      }, (a) => void login(a));
      drawn = "";
      content.replaceChildren(setup.el);
      body.scrollTop = 0;
      return;
    }
    setup = null;
    if (known) {
      drawn = "";
      known.update(s);
      if (known.el.parentElement !== content) content.replaceChildren(known.el);
      return;
    }
    const as = looks(s);
    if (as !== drawn) {
      drawn = as;
      const at = body.scrollTop;
      const key = document.activeElement instanceof HTMLElement && content.contains(document.activeElement) ? document.activeElement.dataset.key : undefined;
      clear(content);
      content.append(
        side(s, {
          open: (ref) => void open(ref),
          quietStill: () => void quiet(),
          knows,
          settings: () => ((settings = true), draw()),
          list: (op, ids) => void list(op, ids.map((id) => ({ id }))),
          add: adding,
        }),
      );
      body.scrollTop = at;
      if (key) [...content.querySelectorAll<HTMLElement>("[data-key]")].find((b) => b.dataset.key === key)?.focus();
    }
    const time = content.querySelector(".psn-at");
    if (time) time.textContent = "As of " + s.overview.at;
  };

  const look = async (): Promise<void> => {
    if (!on) return;
    if (busy) return void (again = true);
    busy = true;
    try {
      do {
        again = false;
        const got = await api.personaShow(WHO);
        // What was saved meanwhile is not in it.
        if (again) continue;
        shown = got;
        if (on) draw();
      } while (again && on);
    } catch (e) {
      say(errText(e));
    } finally {
      busy = false;
    }
  };

  const open = async (ref: string) => {
    const p = shown?.places[ref];
    say("");
    try {
      if (p?.kind === "session") {
        const go = asNow();
        const s = (await api.listSessions(p.machine)).filter((r) => r.sessionId === p.id);
        const it = s.find((r) => r.configDir === p.account) ?? s[0];
        if (it) go(() => ctx.openSession(it));
        else say("This session is not in the list any more.");
      } else if (p?.kind === "stopping" && p.tab !== null && tabs.showPty(p.tab)) return;
      else if (p?.kind === "note") {
        // Notes are only read on this computer.
        const folder = shown?.projects.find((t) => t.id === p.project)?.folders.find((f) => f.here)?.folder;
        if (folder) ctx.openFile("local", `${folder}/${p.file}`);
        else say("This note is not here any more.");
      } else if (p) showQuestions();
      else say("This is not here any more.");
    } catch (e) {
      say(errText(e));
    }
  };

  const quiet = async () => {
    say("");
    try {
      await api.personaQuiet("still", true);
    } catch (e) {
      say(errText(e));
    }
    await look();
  };

  tabs.setFixed({
    name: "persona",
    button,
    pane,
    shown(front) {
      on = front;
      if (timer !== null) window.clearInterval(timer);
      timer = front ? window.setInterval(() => void (document.hidden || look()), EVERY_MS) : null;
      void lookState();
      if (!front) return;
      say("");
      void look();
    },
    // To stand in the field starts nobody.
    focus: () => (talk && !talk.el.hidden ? talk.focus() : pane.focus({ preventScroll: true })),
  });

  return {
    toggle: () => (tabs.fixedInFront("persona") ? tabs.leaveFixed() : tabs.showFixed("persona")),
    async busy() {
      const answers = await api.personaState(WHO).then((s) => s.busy, () => false);
      return { name: shown?.bounds?.name ?? (label.textContent || "It"), answers, draft: !!talk?.draft() || add.value.trim() !== "" };
    },
  };
}
