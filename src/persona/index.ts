import "./persona.css";
import { api, type PersonaChanged, type PersonaEvent, type PersonaShown, type PersonaState } from "../api";
import type { AppCtx } from "../ctx";
import { clear, h } from "../dom";
import { appKeys, IS_MAC } from "../platform";
import { errText } from "../sessions/modal";
import type { ClaudeTabs } from "../terminal/index";
import { acceptView } from "./accept";
import { buttonsOf, looks, mayWake, stateLine, usedLine } from "./pure";
import { mountSetup, type Setup } from "./setup";
import { side } from "./side";
import { mountTalk, type Talk } from "./talk";
import { mountScreen } from "./terminal";

/** There is one now, above all projects. */
const WHO = "varde";
const EVERY_MS = 60_000;
/** While it is awake and in front. */
const STATE_MS = 1000;
/** Below this the overview stands under the talk. */
const NARROW = 820;
const LS_NAME = "tether.persona.name";

/**
 * The tab of the persona. What stands in it comes from sessions and notes, so it is only ever put in as
 * plain text, and nothing of it leaves the pane: no toast, no dialog. To look at the tab starts nobody.
 */
export function mountPersona(ctx: AppCtx, tabs: ClaudeTabs, showQuestions: () => void): { toggle(): void } {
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

  const label = h("span", { class: "term-tab-title" }, localStorage.getItem(LS_NAME) || "Persona");
  const button = h("button", { class: "term-tab", type: "button", role: "tab", title: `All your projects, and a talk about them (${IS_MAC ? "Cmd+J" : "Ctrl+Shift+J"})`, "data-private": "", "data-agent": "never" }, label);
  const problem = h("div", { class: "psn-problem", role: "alert" });
  const changed = h("div", null);
  const content = h("div", null, h("div", { class: "psn-page psn-dim" }, "Looking at your projects."));
  const body = h("div", { class: "psn-body" }, changed, content);
  const main = h("div", { class: "psn-main" }, body);
  const now = h("span", { class: "psn-what", role: "status" });
  const used = h("span", { class: "psn-dim" });
  const small = (text: string, run: () => void) => h("button", { class: "ses-btn ses-small", type: "button", onClick: run }, text);
  const retry = small("Try again", () => void act(() => api.personaEnd(WHO).then(() => api.personaStart(WHO, 100, 30))));
  const sleep = small("Let it sleep", () => void act(() => api.personaEnd(WHO)));
  const terminal = small("Terminal", () => showTerminal(!wanted));
  terminal.title = `The real terminal it runs in (${IS_MAC ? "Cmd+E" : "Ctrl+Shift+E"})`;
  const toggle = h("input", { type: "checkbox", role: "switch" });
  const bar = h("div", { class: "psn-bar", hidden: true }, now, used, retry, sleep, terminal, h("label", { class: "psn-switch" }, toggle, "On"));
  const screen = mountScreen(ctx, WHO, (e) => say(errText(e)));
  const pane = h("div", { class: "psn-root", tabIndex: -1, "data-private": "", "data-agent": "never" }, problem, bar, screen.el, main);
  new ResizeObserver(() => pane.classList.toggle("psn-narrow", pane.clientWidth < NARROW)).observe(pane);

  /** Of a click, until the next one. */
  let failed = "";
  const say = (text: string) => {
    failed = text;
    problem.textContent = [failed, shown?.problem].filter(Boolean).join(" ");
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

  const showTerminal = (is: boolean) => {
    wanted = is;
    drawState();
    if (is) screen.focus();
    else talk?.focus();
  };

  const drawState = () => {
    const s = state;
    // One that runs can always be stopped, whatever became of its settings.
    const there = s !== null && (s.state !== "asleep" || (!!shown?.setUp && !settings));
    bar.hidden = !there;
    const needed = s !== null && (s.state === "asks" || s.state === "noTools");
    const see = there && s.tab !== null && (wanted || needed);
    screen.show(see ? s.tab : null);
    terminal.setAttribute("aria-expanded", String(see));
    if (!there) return;
    const b = buttonsOf(s.state);
    const why = s.state === "asleep" && shown?.on && shown.whyNot ? " " + shown.whyNot : "";
    const text = stateLine(s, shown?.bounds?.name ?? (label.textContent || "It"), shown?.on) + why;
    // It is read aloud at each change.
    if (now.textContent !== text) now.textContent = text;
    used.textContent = shown ? usedLine(shown.today) : "";
    retry.hidden = !b.again;
    sleep.hidden = !b.sleep;
    terminal.hidden = s.tab === null || needed;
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
      if (state?.state !== "asks" && got.state === "asks") window.setTimeout(() => screen.focus());
      state = got;
    } catch (e) {
      if (n === asked) say(errText(e));
    }
    const often = on && state !== null && state.state !== "asleep";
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

  toggle.addEventListener("change", () => {
    const to = toggle.checked;
    void act(async () => {
      await api.personaSwitch(to);
      if (shown) shown.on = to;
    }).then(look);
  });

  /** At a click into the field, or when the person writes there. */
  const wake = () => {
    if (waking || !mayWake(shown, state)) return;
    waking = true;
    void act(() => api.personaStart(WHO, 100, 30)).finally(() => (waking = false));
  };

  const heard = (e: PersonaEvent) => {
    if (e.kind === "lookAgain") return void look();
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

  const accept = (c: PersonaChanged, take: boolean) => void act(() => api.personaAccept(c.file, c.sha, take)).then(look);

  const drawChanged = (s: PersonaShown) => {
    const as = JSON.stringify(s.changed);
    if (as === changedAs) return;
    changedAs = as;
    clear(changed);
    const view = acceptView(s.changed, accept);
    if (view) changed.append(view);
  };

  const draw = () => {
    const s = shown;
    if (!s) return;
    say(failed);
    drawChanged(s);
    const talks = s.setUp && !settings;
    if (talks && !talk) {
      talk = mountTalk({ id: WHO, open: (ref) => void open(ref), wake, changed: heard, failed: (e) => say(errText(e)) });
      main.prepend(talk.el);
    }
    if (talk) {
      talk.el.hidden = !talks;
      talk.update(s);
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
      if (setup) return setup.update(s);
      setup = mountSetup(s, (saved) => {
        settings = false;
        setup = null;
        drawn = "";
        if (saved) {
          content.replaceChildren(h("div", { class: "psn-page psn-dim" }, "Saved. Looking at your projects."));
          void look();
        } else draw();
        drawState();
      });
      drawn = "";
      content.replaceChildren(setup.el);
      body.scrollTop = 0;
      return;
    }
    setup = null;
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
        const s = (await api.listSessions(p.machine)).filter((r) => r.sessionId === p.id);
        const it = s.find((r) => r.configDir === p.account) ?? s[0];
        if (it) ctx.openSession(it);
        else say("This session is not in the list any more.");
      } else if (p?.kind === "stopping" && p.tab !== null && tabs.showPty(p.tab)) return;
      else if (p?.kind === "note") {
        // Notes are only read on this computer.
        const folder = shown?.projects.find((t) => t.id === p.project)?.folder;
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

  pane.addEventListener("keydown", (e) => {
    if (e.repeat || !appKeys(e) || e.key.toLowerCase() !== "e" || terminal.hidden || bar.hidden) return;
    e.preventDefault();
    e.stopPropagation();
    showTerminal(!wanted);
  }, true);

  tabs.setFixed({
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
    focus: () => pane.focus({ preventScroll: true }),
  });

  return { toggle: () => (tabs.fixedInFront() ? tabs.leaveFixed() : tabs.showFixed()) };
}
