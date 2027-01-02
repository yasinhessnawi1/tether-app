// Sessions as pages: which tab has one, and the way between a page and its terminal. Loaded only once
// the person has switched it on, see `setting.ts`.
import { newReview } from "./diff";
import "./talk.css";
import { api } from "../api";
import type { AppCtx } from "../ctx";
import type { FrontTab } from "../terminal/tabs";
import { Faces } from "./face";
import { LOST, TalkPage, type Kept } from "./page";
import { added, leaves, leftOf, taken, whoIs, without, type Left, type Who } from "./left";
import { Queue, restored } from "./queue";

/** Drafts and what waits, by tab. */
const KEEP = "tether.talk";
/** So often one that is not in front is asked whether it takes what waits for it. */
const ASIDE_MS = 2000;
/** So often a paired machine hears that its page is still here. After 150 seconds without it, it counts as gone. */
const HERE_MS = 30_000;

export interface TalkTabs {
  /** The session in front; null for a web page, the persona, or nothing. */
  frontTab(): FrontTab | null;
}

export interface Talk {
  /** The key. False: what is in front has no page, and never will. */
  toggle(): boolean;
  /** The page of the session in front, whatever was chosen for it before. It says why when there is none. */
  show(): void;
  /** This tab shows its page now. */
  shows(key: string): boolean;
  /** Keyboard for the page in front. False: the terminal has it. */
  focus(): boolean;
  /** Finds in the page in front. False: the terminal is in front. */
  find(): boolean;
  /** Puts words into the box of the page in front. False: the terminal is in front. */
  put(text: string): boolean;
  end(): void;
}

export function mountTalk(ctx: AppCtx, tabs: TalkTabs): Talk {
  const kept = new Map<string, Kept>();
  /** Why a terminal has no page. */
  const none = new Map<string, string>();
  let page: TalkPage | null = null;
  /** The terminal whose page the person has asked for: they hear why there is none. */
  let wanted: string | null = null;
  let saved: Record<string, unknown> = {};
  try {
    saved = Object(JSON.parse(localStorage.getItem(KEEP) ?? "{}"));
  } catch {
    /* nothing was kept */
  }
  let saving = 0;
  const save = () => {
    saving ||= window.setTimeout(() => {
      saving = 0;
      for (const [key, k] of kept) {
        if (k.queue.kept.draft || k.queue.kept.aside || k.queue.all.length || k.faces.choice === "terminal") saved[key] = { ...k.queue.kept, face: k.faces.choice, who: k.who };
        else delete saved[key];
      }
      try {
        localStorage.setItem(KEEP, JSON.stringify(saved));
      } catch {
        /* the page works without */
      }
    }, 500);
  };

  /** The words of tabs that are gone. */
  let left: Left[] | null = null;
  const leave = (all: Left[]) => {
    left = all;
    void api.talkLeave(all).catch((e: unknown) => void api.log("error", "what was written in a tab: " + String(e)));
  };
  /** Tabs that went before the file was read. */
  const early: Left[] = [];
  void api.talkLeft().catch(() => []).then((raw) => {
    left = leftOf(raw, Date.now());
    if (early.length) leave(early.reduce(added, left));
    page?.soon();
  });
  /** What a tab says of itself, until its page knows more. */
  const begunAs = (tab: FrontTab): Who => {
    const args = tab.spec.args ?? [];
    const at = args.indexOf("--resume");
    return { machine: tab.spec.machine, session: at < 0 ? null : args[at + 1] ?? null, folder: tab.spec.cwd };
  };
  /** Whose words are in a tab, also before it has a page again. */
  const whose = (key: string): Who | null => kept.get(key)?.who ?? ((saved[key] as { who?: Who } | undefined)?.who || null);
  const is = (key: string, k: Kept, who: Who): string => {
    if (whoIs(who) !== (k.who && whoIs(k.who))) {
      k.who = who;
      save();
    }
    // Once for each session: a tab that is open already does not get the words of one closed beside it.
    if (!left || k.asked === whoIs(who)) return "";
    k.asked = whoIs(who);
    const { mine, rest } = taken(left, who, Date.now());
    if (mine.length) leave(rest);
    // Its tab before went with the whole of Tether, and nobody closed it.
    for (const [other, was] of Object.entries(saved)) {
      const its = (was as { who?: Who } | null)?.who;
      if (other === key || kept.has(other) || !its?.session || whoIs(its) !== whoIs(who)) continue;
      const l = leaves(its, restored(was), 0, Date.now());
      if (l) mine.push(l);
      delete saved[other];
      save();
    }
    for (const l of mine) k.queue.back(l);
    return without(mine.reduce((n, l) => n + l.pictures, 0));
  };
  const gone = (key: string) => {
    const who = whose(key);
    const k = kept.get(key);
    const words = who && leaves(who, k?.queue.kept ?? restored(saved[key]), k?.queue.pictures.length ?? 0, Date.now());
    if (words) left ? leave(added(left, words)) : early.push(words);
  };

  /** What waits goes also while the person is with another session. */
  let telling = false;
  let round = 0;
  const aside = window.setInterval(() => {
    if (telling) return;
    // From another one each time: one that works long, or whose computer is away, keeps no other waiting.
    const all = [...kept];
    const from = ++round % Math.max(1, all.length);
    for (const [key, k] of [...all.slice(from), ...all.slice(0, from)]) {
      const next = page?.tab.key === key ? null : k.queue.next({ state: "prompt", broken: null });
      if (!next) continue;
      telling = k.queue.going = true;
      // The backend looks what the session does, and refuses while it works or asks.
      void api.talkSend(k.pty, { text: next.text, empty: false, later: true, run: Queue.runs(next.text, next.foreign), pictures: next.pictures }).then((out) => {
        k.queue.going = false;
        if (out === "sent" || out === "handed") k.queue.take(next.id);
        else if (out === "stands") {
          // It stands in the terminal, where the person finds it.
          k.queue.take(next.id);
          k.faces.terminal();
        } else if (out !== "works" && out !== "asks" && out !== "busy" && out !== "line") k.queue.hold(true);
        if (out === "unsure") ctx.toast("The line broke while a message that waited was sent. It may have arrived: look before you send it again.", "error");
        if (out === "unproven") k.faces.failed("no proof", LOST);
      }, () => {
        k.queue.going = false;
        k.queue.hold(true);
      }).finally(() => (telling = false));
      return;
    }
  }, ASIDE_MS);

  /** Which terminals have been told that the person sees their page. Only those get the form of a tool server. */
  const paged = new Map<string, string>();
  const tellPaged = (key: string, pty: string, on: boolean) => {
    if (on ? paged.get(key) === pty : !paged.has(key)) return;
    if (on) paged.set(key, pty);
    else paged.delete(key);
    void api.talkForms(pty, on).catch(() => {});
  };
  const here = window.setInterval(() => {
    for (const pty of paged.values()) void api.talkForms(pty, true).catch(() => {});
  }, HERE_MS);

  const change = () => {
    const tab = tabs.frontTab();
    const pty = tab?.view.ptyId ?? null;
    if (page && tab && page.tab.pane === tab.pane && page.pty === pty) return;
    page?.end();
    page = null;
    if (!tab || !pty || none.has(pty)) return;
    let k = kept.get(tab.key);
    if (!k) {
      const was = saved[tab.key] as { face?: unknown } | undefined;
      const faces = new Faces(was?.face === "terminal" ? "terminal" : "view", (why) => void api.talkCount(why, []).catch(() => {}));
      kept.set(tab.key, (k = { faces, last: null, unfolded: new Set(), unsure: null, queue: new Queue(restored(was), save), handed: [], pty, who: (was as { who?: Who } | undefined)?.who ?? begunAs(tab), asked: null, is: (who) => is(tab.key, kept.get(tab.key)!, who), forms: new Map(), besides: [], review: newReview(), cut: null, paged: (on) => tellPaged(tab.key, kept.get(tab.key)?.pty ?? pty, on) }));
    }
    k.pty = pty;
    const p = new TalkPage(ctx, tab, pty, k);
    page = p;
    p.start().then(() => {
      if (wanted !== pty) return;
      wanted = null;
      if (p.front) p.focus();
    }, (e: unknown) => {
      none.set(pty, String(e));
      p.end();
      if (page === p) page = null;
      if (wanted !== pty) return;
      wanted = null;
      ctx.toast("No page: " + String(e), "hint");
    });
  };
  const show = () => {
    const tab = tabs.frontTab();
    if (!tab) return;
    const pty = tab.view.ptyId;
    const was = saved[tab.key] as { face?: unknown } | undefined;
    if (was) was.face = "view";
    // What failed once may work now.
    if (pty) none.delete(pty);
    wanted = pty;
    const k = kept.get(tab.key);
    k?.faces.page();
    change();
    page?.shown();
    save();
  };
  const offs = [
    ctx.on("tab-front", change),
    ctx.on("tab-told", (key) => {
      // Its program has only now a terminal, or another one.
      if (tabs.frontTab()?.key === key) (change(), page?.soon());
    }),
    ctx.on("tab-gone", (key) => {
      gone(key);
      kept.get(key)?.paged(false);
      kept.delete(key);
      delete saved[key];
      save();
      if (page?.tab.key === key) (page.end(), (page = null));
    }),
  ];
  change();

  return {
    toggle() {
      const tab = tabs.frontTab();
      if (!tab) return false;
      if (page) (page.toggle(), save());
      else show();
      return true;
    },
    show,
    shows: (key) => page?.tab.key === key && page.front,
    focus() {
      if (!page?.front) return false;
      page.focus();
      return true;
    },
    find() {
      if (!page?.front) return false;
      page.openFind();
      return true;
    },
    put(text) {
      if (!page?.front) return false;
      page.put(text);
      return true;
    },
    end() {
      window.clearInterval(aside);
      window.clearInterval(here);
      for (const off of offs) off();
      page?.end();
      page = null;
      for (const k of kept.values()) k.paged(false);
    },
  };
}
