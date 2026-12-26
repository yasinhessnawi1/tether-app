// Sessions as pages: which tab has one, and the way between a page and its terminal. Loaded only once
// the person has switched it on, see `setting.ts`.
import "./talk.css";
import { api } from "../api";
import type { AppCtx } from "../ctx";
import type { FrontTab } from "../terminal/tabs";
import { Faces } from "./face";
import { TalkPage, type Kept } from "./page";

export interface TalkTabs {
  /** The session in front; null for a web page, the persona, or nothing. */
  frontTab(): FrontTab | null;
}

export interface Talk {
  /** The key. False: what is in front has no page, and never will. */
  toggle(): boolean;
  /** Keyboard for the page in front. False: the terminal has it. */
  focus(): boolean;
  /** Something types into the terminal for the person: it has to be seen. */
  terminal(): void;
  end(): void;
}

export function mountTalk(ctx: AppCtx, tabs: TalkTabs): Talk {
  const kept = new Map<string, Kept>();
  /** Why a terminal has no page. */
  const none = new Map<string, string>();
  let page: TalkPage | null = null;

  const change = () => {
    const tab = tabs.frontTab();
    const pty = tab?.view.ptyId ?? null;
    if (page && tab && page.tab.pane === tab.pane && page.pty === pty) return;
    page?.end();
    page = null;
    if (!tab || !pty || none.has(pty) || pty.startsWith("far-")) return;
    let k = kept.get(tab.key);
    if (!k) kept.set(tab.key, (k = { faces: new Faces("view", (why) => void api.talkCount(why, []).catch(() => {})), last: null, unfolded: new Set() }));
    const p = new TalkPage(ctx, tab, pty, k);
    page = p;
    p.start().catch((e: unknown) => {
      none.set(pty, String(e));
      p.end();
      if (page === p) page = null;
    });
  };
  const offs = [
    ctx.on("tab-front", change),
    ctx.on("tab-told", (key) => {
      // Its program has only now a terminal, or another one.
      if (tabs.frontTab()?.key === key) (change(), page?.soon());
    }),
    ctx.on("tab-gone", (key) => {
      kept.delete(key);
      if (page?.tab.key === key) (page.end(), (page = null));
    }),
  ];
  change();

  return {
    toggle() {
      const tab = tabs.frontTab();
      if (!tab) return false;
      if (page) page.toggle();
      else ctx.toast(none.get(tab.view.ptyId ?? "") ?? "This session has no page. It runs in its terminal.");
      return true;
    },
    focus() {
      if (!page?.front) return false;
      page.focus();
      return true;
    },
    terminal: () => page?.terminal(),
    end() {
      for (const off of offs) off();
      page?.end();
      page = null;
    },
  };
}
