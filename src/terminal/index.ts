import "./terminal.css";
import { api, type PtySpec, type SessionInfo } from "../api";
import type { Doing } from "../ui/signs";
import type { AppCtx, PageInfo, TabSays } from "../ctx";
import { startPages } from "../remote/pages";
import { keptPage } from "../remote/pure";
import { basename, h } from "../dom";
import { machineName } from "../names";
import { TermTabs, type Fixed, type Front, type FrontTab, type KeptTab, type OpenTab, type Why } from "./tabs";
import { isSubcommand } from "../launch";
import type { MenuItem } from "../ui/menu";
import { asNow } from "../ui/who";
import { overSsh } from "./line";
import type { TermSpec } from "./term";
import { resumeArgs, type TabNote } from "./util";

export { TermView } from "./term";

export interface ClaudeTabMeta {
  key: string;
  title: string;
  subtitle?: string;
  /** the listed session this tab was opened for; null or absent for a new session or a login tab */
  session?: SessionInfo | null;
}

/** What the active Claude tab runs, for the file tree and the session list. */
export interface ClaudeTabInfo {
  machine: string;
  cwd: string;
  session: SessionInfo | null;
}

export interface ClaudeTabsOptions {
  /** Another program runs in the tab's terminal; `moved`: under another account. What the tab says below its title, if that changes. */
  onRuns?(key: string, note: TabNote, moved: boolean): string | undefined;
  /** The active tab changed (or was activated again); null when the last tab closed. */
  onActivate?(key: string | null, info: ClaudeTabInfo | null): void;
  /** A tab's claude process ended: by itself (with its code), or because a running tab was closed (null). */
  onExit?(key: string, code: number | null): void;
  /** What the next page should get back with this tab. */
  extra?(key: string): unknown;
  /** A tab over ssh begins another session: its id. */
  newId?(key: string): string;
  /** See `TermTabsOptions`. */
  focusPage?(): boolean;
  entries?(key: string, spec: TermSpec): MenuItem[];
  /** The session list shows a local tab's process running this session (after /clear or /resume, another one). */
  onSession?(key: string, s: SessionInfo): void;
}

export interface ClaudeTabs {
  open(spec: Omit<PtySpec, "cols" | "rows">, meta: ClaudeTabMeta): void;
  sendText(text: string): void;
  count(): number;
  screenText(): string;
  closeAll(): void;
  has(key: string): boolean;
  /** What `extra` says about this tab has changed. */
  renote(key: string): void;
  setName(key: string, name: string | undefined): void;
  /** Whether only something in the background works there. */
  setLive(key: string, live: SessionInfo["live"], limited: boolean): void;
  /** The backend has found out what the session in this terminal does. */
  setDoing(pty: string, doing: Doing): void;
  says(key: string): TabSays | null;
  /** The tabs whose program says that it waits, or that something broke. */
  asking(): ReturnType<TermTabs["whoAsk"]>;
  isRunning(key: string): boolean;
  /** The same session again in the tab whose program broke, told `say` first. */
  revive(key: string, say: string | null): void;
  /** Show and focus the tab with this key; false when there is none. */
  activate(key: string): boolean;
  /** Key of the tab whose claude process (on this Mac) has this pid, or null. */
  tabForPid(pid: number): string | null;
  /** The session id the list last showed for this local tab's process; null until known. */
  sessionOf(key: string): string | null;
  /** The list of another machine shows this session in the tab. Started again it goes on with that. */
  isSession(key: string, id: string): void;
  /**
   * Close the active tab; a running one asks first. Resolves true once it is closed, false when declined or there is no tab.
   * `end`: a program that another device has taken over ends too, and asks first as well.
   */
  requestCloseActive(end?: boolean): Promise<boolean>;
  /** The next tab, or the one before; the one at a place, from 0; the one that was in front before. */
  step(by: 1 | -1): void;
  goTo(at: number): void;
  goBack(): void;
  canGoBack(): boolean;
  /** See `TermTabs`. */
  backTo(): string | null;
  front(): Front | null;
  news(): ReturnType<TermTabs["news"]>;
  list(): OpenTab[];
  /** The most used stand first by themselves; `to` changes that. */
  sorted(to?: boolean): boolean;
  canStep(): boolean;
  /** Finds in the terminal in front. */
  find(): void;
  runningCount(): number;
  runs(id: string): boolean;
  focus(): void;
  /** Show terminals that already run (kept over a reload or a restart of Tether). */
  restore(kept: KeptTab[], activeKey: string | null): void;
  /** Another reason why one of those does not run yet. */
  setWhy(key: string, why: Why): void;
  /** Show a terminal that already runs, whoever opened it. */
  show(kept: KeptTab): void;
  hasPty(id: string): boolean;
  /** Does something with tabs and leaves the person where they are; with `front` only the keyboard stays. */
  aside(what: () => void, front?: boolean): void;
  /** Brings the tab with this terminal to the front. False: there is none. */
  showPty(id: string): boolean;
  /** The terminal in front, see `FrontTab`. */
  frontTab(): FrontTab | null;
  /** Whether this tab calls the person when it stops, and whether another device shows it now; null when there is none. */
  about(key: string): { calls: boolean; taken: boolean } | null;
  /** The claude.ai pages that were open last time, not loaded yet. */
  restorePages(): void;
  /** Close one tab without asking; its process stops. */
  closeKey(key: string): void;
  /** Web pages in tabs. */
  pageCount(): number;
  pageInFront(): boolean;
  /** A place before the tabs that is none of them, see `Fixed`. */
  setFixed(f: Fixed): void;
  showFixed(name: Fixed["name"]): void;
  /** Back to the tab that was in front before it. */
  leaveFixed(): void;
  /** Without a name: any of them. */
  fixedInFront(name?: Fixed["name"]): boolean;
  /** Take the terminals back from a quit that did not happen. */
  reattach(): void;
}

export interface ShellTabs {
  /** With a `key` the tab can be found again, after a restart of Tether too. */
  open(machine: string, cwd: string, command?: string, key?: string): void;
  isRunning(key: string): boolean;
  closeKey(key: string): void;
  count(): number;
  sendText(text: string): void;
  screenText(): string;
  closeAll(): void;
  requestCloseActive(): Promise<boolean>;
  news(): ReturnType<TermTabs["news"]>;
  list(): OpenTab[];
  /** The most used stand first by themselves; `to` changes that. */
  sorted(to?: boolean): boolean;
  activate(key: string): boolean;
  step(by: 1 | -1): void;
  canStep(): boolean;
  find(): void;
  runningCount(): number;
  runs(id: string): boolean;
  focus(): void;
  /** Show terminals that already run (kept over a reload or a restart of Tether). */
  restore(kept: KeptTab[], activeKey: string | null): void;
  /** Show a terminal that already runs, whoever opened it. */
  show(kept: KeptTab): void;
  hasPty(id: string): boolean;
  /** Take the terminals back from a quit that did not happen. */
  reattach(): void;
}

function reportMountError(ctx: AppCtx, what: string, e: unknown): void {
  try {
    console.error("[terminal] " + what, e);
    ctx.toast(what + ": " + String(e), "error");
  } catch {
    /* ignore */
  }
}

const LS_PAGES = "tether.pages";

/** The page tabs of last time, as far as they can still be read. */
function keptPages(): PageInfo[] {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(LS_PAGES) ?? "[]");
    if (!Array.isArray(v)) return [];
    return v.filter((p: Partial<PageInfo> | null): p is PageInfo => !!p && [p.id, p.configDir, p.name, p.url, p.title, p.site ?? "", p.home ?? ""].every((x) => typeof x === "string")).flatMap((p) => keptPage(p) ?? []).slice(0, 30);
  } catch {
    return [];
  }
}

/** Not more than one session scan per this long for the restart rule below. */
const LEARN_GAP_MS = 5000;

export function mountClaudeTabs(el: HTMLElement, ctx: AppCtx, opts: ClaudeTabsOptions = {}): ClaudeTabs {
  let tabs: TermTabs | null = null;

  // A tab is its process, not the id it was opened with: a new session gets its id from
  // claude, and /clear or /resume change it. Local pids only; over ssh the pid is ssh's own.
  const pidOfKey = new Map<string, number>();
  const keyOfPid = new Map<number, string>();
  // The session the list has last shown for a tab's pid. 'Press Enter to restart' resumes
  // that one, the conversation that just ended; without one the tab runs what it last ran
  // (a new session starts fresh, because a resume fails when no transcript was written).
  const sessionOfKey = new Map<string, string>();
  // ...and its Remote Control id, which claude registers a moment after it starts.
  const bridgeOfKey = new Map<string, string | null>();
  // ...and its folder, which /cd changes.
  const folderOfKey = new Map<string, string>();
  let learning = false;
  let learnedAt = 0;
  let learnTimer: number | null = null;

  const learn = () => {
    learnTimer = null;
    if (learning || !keyOfPid.size) return;
    learning = true;
    learnedAt = Date.now();
    api
      .listSessions("local")
      .then(
        (list) => {
          for (const s of list) {
            const key = s.live ? keyOfPid.get(s.live.pid) : undefined;
            const bridge = s.live?.bridgeSessionId ?? null;
            if (!key || (sessionOfKey.get(key) === s.sessionId && bridgeOfKey.get(key) === bridge && folderOfKey.get(key) === s.cwd)) continue;
            sessionOfKey.set(key, s.sessionId);
            bridgeOfKey.set(key, bridge);
            folderOfKey.set(key, s.cwd);
            try {
              opts.onSession?.(key, s);
            } catch (e) {
              console.error("[terminal] onSession", e);
            }
          }
        },
        () => {},
      )
      .then(() => {
        learning = false;
      });
  };
  const learnSoon = () => {
    if (learnTimer !== null || !keyOfPid.size) return;
    learnTimer = window.setTimeout(learn, Math.max(1500, learnedAt + LEARN_GAP_MS - Date.now()));
  };

  const forgetPid = (key: string) => {
    const pid = pidOfKey.get(key);
    if (pid !== undefined && keyOfPid.get(pid) === key) keyOfPid.delete(pid);
    pidOfKey.delete(key);
  };

  try {
    const newButton = h("button", { class: "btn", type: "button", onClick: () => ctx.command("new-session") }, "New session");
    tabs = new TermTabs(el, ctx, {
      pane: "claude",
      extra: (key) => opts.extra?.(key),
      empty: [h("div", { class: "term-empty-title" }, "No session open"), h("div", null, "Pick a session in the list, or start a new one."), newButton],
      confirmText: "Close this tab? The Claude session stops (it can be resumed later).",
      plusTitle: "New session",
      onPlus: () => {
        ctx.command("new-session");
      },
      onActivate: (key, tab) => {
        opts.onActivate?.(
          key,
          tab && { machine: tab.spec.machine, cwd: tab.spec.cwd, session: (tab.meta as ClaudeTabMeta).session ?? null },
        );
        ctx.emit("tab-front", key);
      },
      onStatus: (key) => ctx.emit("tab-told", key),
      focusPage: () => opts.focusPage?.() ?? false,
      entries: (key, spec) => opts.entries?.(key, spec) ?? [],
      onExit: (key, code) => opts.onExit?.(key, code),
      onRuns: (key, note, moved) => opts.onRuns?.(key, note, moved),
      onBroke: (key, worked, sure, unseen, line) => ctx.emit("tab-broke", { key, worked, sure, unseen, line }),
      onPage: (page) => ctx.emit("page-active", page),
      onPageUrl: (page, url) => ctx.emit("page-url", { page, url }),
      onPageClosed: (page) => ctx.emit("page-closed", page),
      onPages: (all) => {
        try {
          localStorage.setItem(LS_PAGES, JSON.stringify(all.flatMap((p) => keptPage(p) ?? [])));
        } catch {
          /* not there after a restart */
        }
      },
      onPid: (key, pid, spec) => {
        forgetPid(key);
        ctx.emit("tab-told", key);
        if (pid === null || spec.machine !== "local") return;
        pidOfKey.set(key, pid);
        keyOfPid.set(pid, key);
        // Remote Control registers its id a few seconds in: look then, for the header's link
        window.setTimeout(learnSoon, 6000);
      },
      // claude names the terminal once a conversation has a topic, i.e. once it is listed,
      // and renames it after /clear or /resume
      rename: (key) => ctx.emit("rename-tab", key),
      onTitle: (key) => {
        if (pidOfKey.has(key)) learnSoon();
      },
      onClosed: (key) => {
        forgetPid(key);
        sessionOfKey.delete(key);
        bridgeOfKey.delete(key);
        ctx.emit("tab-gone", key);
      },
      restartSpec: (key, spec) => {
        const id = sessionOfKey.get(key);
        if (isSubcommand(spec.args)) return spec;
        if (id) return { ...spec, args: resumeArgs(spec.args, id) };
        // Nobody has seen its conversation, and its id may be used up.
        const at = overSsh(spec.machine) ? (spec.args?.indexOf("--session-id") ?? -1) : -1;
        return at < 0 ? spec : { ...spec, args: spec.args!.map((a, i) => (i === at + 1 ? (opts.newId?.(key) ?? crypto.randomUUID()) : a)) };
      },
    });
    ctx.on("tabs-aside", (ids) => tabs?.setAside(ids));
    ctx.on("talk-says", ({ key, says }) => tabs?.setPage(key, says));
    ctx.on("sessions-changed", learnSoon);
    const strip = tabs;
    ctx.on("page-open", (want) => strip.openPage(want));
    startPages(ctx, (from, url) => strip.openPage({ configDir: from.configDir, name: from.name, site: from.site, url, fresh: true }));
  } catch (e) {
    reportMountError(ctx, "Claude terminal panel failed to mount", e);
  }

  return {
    open(spec, meta) {
      try {
        tabs?.open(spec, meta);
      } catch (e) {
        reportMountError(ctx, "Could not open Claude tab", e);
      }
    },
    sendText(text) {
      try {
        const r = tabs ? tabs.sendText(text) : "none";
        if (r === "none") ctx.toast("No Claude session is open.", "hint");
        else if (r === "exited") ctx.toast("The active Claude tab has exited", "hint");
      } catch (e) {
        reportMountError(ctx, "Could not send text to Claude", e);
      }
    },
    count() {
      return tabs ? tabs.count() : 0;
    },
    screenText() {
      return tabs ? tabs.screenText() : "";
    },
    closeAll() {
      tabs?.closeAll();
    },
    setName: (key, name) => tabs?.setName(key, name),
    setLive: (key, live, limited) => tabs?.setLive(key, live, limited),
    setDoing: (pty, doing) => tabs?.setDoing(pty, doing),
    says: (key) => tabs?.says(key) ?? null,
    asking: () => tabs?.whoAsk() ?? [],
    isRunning: (key) => tabs?.isRunning(key) ?? false,
    isSession: (key, id) => void sessionOfKey.set(key, id),
    revive: (key, say) => tabs?.revive(key, say),
    renote(key) {
      tabs?.renote(key);
    },
    has(key) {
      return tabs ? tabs.has(key) : false;
    },
    activate(key) {
      return tabs ? tabs.activateKey(key) : false;
    },
    tabForPid(pid) {
      return keyOfPid.get(pid) ?? null;
    },
    sessionOf(key) {
      return sessionOfKey.get(key) ?? null;
    },
    step: (by) => tabs?.step(by),
    goTo: (at) => tabs?.goTo(at),
    goBack: () => tabs?.goBack(),
    canGoBack: () => tabs?.canGoBack() ?? false,
    backTo: () => tabs?.backTo() ?? null,
    front: () => tabs?.front() ?? null,
    news: () => tabs?.news() ?? [],
    list: () => tabs?.list() ?? [],
    sorted: (to) => tabs?.sorted(to) ?? false,
    canStep: () => tabs?.canStep() ?? false,
    find: () => tabs?.find(),
    requestCloseActive(end) {
      return tabs ? tabs.requestCloseActive(end) : Promise.resolve(false);
    },
    runs: (id) => tabs?.runs(id) ?? false,
    runningCount() {
      return tabs ? tabs.runningCount() : 0;
    },
    focus() {
      tabs?.focus();
    },
    restore(kept, activeKey) {
      tabs?.restore(kept, activeKey);
    },
    setWhy: (key, why) => tabs?.setWhy(key, why),
    pageCount: () => tabs?.pages().length ?? 0,
    pageInFront: () => tabs?.pageInFront() ?? false,
    setFixed: (f) => tabs?.setFixed(f),
    showFixed: (name) => tabs?.showFixed(name),
    leaveFixed: () => tabs?.leaveFixed(),
    fixedInFront: (name) => tabs?.fixedInFront(name) ?? false,
    closeKey: (key) => tabs?.closeKey(key),
    restorePages() {
      // loaded only when one is looked at: a start never contacts claude.ai by itself
      for (const p of keptPages()) tabs?.openPage(p, p);
      tabs?.remembered();
    },
    show(kept) {
      tabs?.show(kept);
    },
    hasPty: (id) => tabs?.hasPty(id) ?? false,
    aside: (what, front) => (tabs ? tabs.aside(what, front) : what()),
    showPty: (id) => tabs?.showPty(id) ?? false,
    about: (key) => tabs?.about(key) ?? null,
    frontTab: () => tabs?.frontTab() ?? null,
    reattach() {
      tabs?.reattach();
    },
  };
}

export function mountShellTabs(el: HTMLElement, ctx: AppCtx): ShellTabs {
  let tabs: TermTabs | null = null;
  let seq = 0;

  const open = (machine: string, cwd: string, command?: string, key?: string) => {
    try {
      if (!tabs) return;
      const base = basename(cwd.replace(/\/+$/, "")) || cwd || "shell";
      tabs.open(
        { machine, kind: "shell", cwd },
        { key: key ?? "shell-" + ++seq, title: command ?? (base === "~" ? "Home" : base), subtitle: machine !== "local" ? machineName(machine) : undefined },
      );
      // Waits in the view until the shell is there, then in the shell until it reads.
      if (command) tabs.sendText(command + "\r");
    } catch (e) {
      reportMountError(ctx, "Could not open shell", e);
    }
  };

  try {
    tabs = new TermTabs(el, ctx, {
      pane: "shell",
      empty: ["No terminal open. Press + to start a shell."],
      confirmText: "Close this tab? The shell and anything running in it stops.",
      plusTitle: "New terminal",
      onPlus: () => {
        let ws: { machine: string; root: string } | null = null;
        try {
          ws = ctx.getWorkspace();
        } catch {
          ws = null;
        }
        if (ws && ws.root) {
          open(ws.machine, ws.root);
          return;
        }
        const machine = ws ? ws.machine : "local";
        const go = asNow();
        api.fsHome(machine).then(
          (home) => go(() => open(machine, home || "/")),
          () => go(() => open(machine, "/")),
        );
      },
    });
  } catch (e) {
    reportMountError(ctx, "Shell panel failed to mount", e);
  }

  return {
    open,
    isRunning: (key) => tabs?.isRunning(key) ?? false,
    closeKey: (key) => tabs?.closeKey(key),
    count() {
      return tabs ? tabs.count() : 0;
    },
    sendText(text) {
      tabs?.sendText(text);
    },
    screenText() {
      return tabs ? tabs.screenText() : "";
    },
    closeAll() {
      tabs?.closeAll();
    },
    step: (by) => tabs?.step(by),
    canStep: () => tabs?.canStep() ?? false,
    find: () => tabs?.find(),
    news: () => tabs?.news() ?? [],
    list: () => tabs?.list() ?? [],
    sorted: (to) => tabs?.sorted(to) ?? false,
    activate: (key) => tabs?.activateKey(key) ?? false,
    requestCloseActive() {
      return tabs ? tabs.requestCloseActive() : Promise.resolve(false);
    },
    runs: (id) => tabs?.runs(id) ?? false,
    runningCount() {
      return tabs ? tabs.runningCount() : 0;
    },
    focus() {
      tabs?.focus();
    },
    restore(kept, activeKey) {
      for (const k of kept) seq = Math.max(seq, Number(/^shell-(\d+)$/.exec(k.meta.key)?.[1] ?? 0));
      tabs?.restore(kept, activeKey);
    },
    show(kept) {
      tabs?.show(kept);
    },
    hasPty: (id) => tabs?.hasPty(id) ?? false,
    reattach() {
      tabs?.reattach();
    },
  };
}
