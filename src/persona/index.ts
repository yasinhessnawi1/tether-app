import "./persona.css";
import { api, type PersonaShown, type PersonaState } from "../api";
import type { AppCtx } from "../ctx";
import { clear, h } from "../dom";
import { IS_MAC } from "../platform";
import { errText } from "../sessions/modal";
import type { ClaudeTabs } from "../terminal/index";
import { buttonsOf, looks, stateLine } from "./pure";
import { mountSetup, type Setup } from "./setup";
import { side } from "./side";
import { mountScreen } from "./terminal";

/** There is one now, above all projects. */
const WHO = "varde";
const EVERY_MS = 60_000;
/** While it is awake and in front. */
const STATE_MS = 1000;
const LS_NAME = "tether.persona.name";

/**
 * The tab of the persona. What stands in it comes from sessions and notes, so it is only ever put in as
 * plain text, and nothing of it leaves the pane: no toast, no dialog.
 */
export function mountPersona(ctx: AppCtx, tabs: ClaudeTabs, showQuestions: () => void): { toggle(): void } {
  let on = false;
  let timer: number | null = null;
  let busy = false;
  let again = false;
  let shown: PersonaShown | null = null;
  let drawn = "";
  let setup: Setup | null = null;
  let settings = false;

  const label = h("span", { class: "term-tab-title" }, localStorage.getItem(LS_NAME) || "Persona");
  const button = h("button", { class: "term-tab", type: "button", role: "tab", title: `All your projects at a glance (${IS_MAC ? "Cmd+J" : "Ctrl+Shift+J"})`, "data-private": "", "data-agent": "never" }, label);
  const problem = h("div", { class: "psn-problem", role: "alert" });
  const body = h("div", { class: "psn-body" }, h("div", { class: "psn-page psn-dim" }, "Looking at your projects."));
  const now = h("span", { class: "psn-what", role: "status" });
  const start = h("button", { class: "ses-btn ses-small ses-primary", type: "button", onClick: () => void act(() => api.personaStart(WHO, 100, 30)) }, "Start");
  const retry = h("button", { class: "ses-btn ses-small", type: "button", onClick: () => void act(() => api.personaEnd(WHO).then(() => api.personaStart(WHO, 100, 30))) }, "Try again");
  const stop = h("button", { class: "ses-btn ses-small", type: "button", onClick: () => void act(() => api.personaEnd(WHO)) }, "Stop");
  const bar = h("div", { class: "psn-bar", hidden: true }, now, start, retry, stop);
  const screen = mountScreen(ctx, WHO, (e) => say(errText(e)));
  const pane = h("div", { class: "psn-root", tabIndex: -1, "data-private": "", "data-agent": "never" }, problem, bar, screen.el, body);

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

  const drawState = () => {
    const s = state;
    // One that runs can always be stopped, whatever became of its settings.
    const there = s !== null && (s.state !== "asleep" || (!!shown?.setUp && !settings));
    bar.hidden = !there;
    screen.show(there ? s.tab : null);
    if (!there) return;
    const b = buttonsOf(s.state);
    const text = stateLine(s, shown?.bounds?.name ?? (label.textContent || "It")) + (b.start && shown?.whyNot ? " " + shown.whyNot : "");
    // It is read aloud at each change.
    if (now.textContent !== text) now.textContent = text;
    start.hidden = !b.start;
    start.disabled = acting || !shown?.canStart;
    retry.hidden = !b.again;
    stop.hidden = !b.stop;
    retry.disabled = stop.disabled = acting;
  };

  const lookState = async () => {
    const n = ++asked;
    try {
      const got = await api.personaState(WHO);
      if (n !== asked) return;
      state = got;
    } catch (e) {
      if (n === asked) say(errText(e));
    }
    const wanted = on && state !== null && state.state !== "asleep";
    if (wanted && ticks === null) ticks = window.setInterval(() => void (document.hidden || lookState()), STATE_MS);
    if (!wanted && ticks !== null) {
      window.clearInterval(ticks);
      ticks = null;
    }
    drawState();
  };

  const act = async (what: () => Promise<void>) => {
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
    if (state?.state !== "asleep") screen.focus();
  };

  // ---------------------------------------------------------------- the overview

  const draw = () => {
    const s = shown;
    if (!s) return;
    say(failed);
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
      body.replaceChildren(h("div", { class: "psn-page psn-dim" }, s.whyNot));
      return;
    }
    if (!s.setUp || settings) {
      if (setup) return setup.update(s);
      setup = mountSetup(s, (saved) => {
        settings = false;
        setup = null;
        drawn = "";
        if (saved) {
          body.replaceChildren(h("div", { class: "psn-page psn-dim" }, "Saved. Looking at your projects."));
          void look();
        } else draw();
        drawState();
      });
      drawn = "";
      body.replaceChildren(setup.el);
      body.scrollTop = 0;
      return;
    }
    setup = null;
    const as = looks(s);
    if (as !== drawn) {
      drawn = as;
      const at = body.scrollTop;
      const key = document.activeElement instanceof HTMLElement && body.contains(document.activeElement) ? document.activeElement.dataset.key : undefined;
      clear(body);
      body.append(side(s, { open: (ref) => void open(ref), quietStill: () => void quiet(), settings: () => ((settings = true), draw()) }));
      body.scrollTop = at;
      if (key) [...body.querySelectorAll<HTMLElement>("[data-key]")].find((b) => b.dataset.key === key)?.focus();
    }
    const time = body.querySelector(".psn-at");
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
      else if (p) showQuestions();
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
