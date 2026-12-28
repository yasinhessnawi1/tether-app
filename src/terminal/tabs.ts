import { api, type SessionInfo } from "../api";
import { keyText, stepped } from "../commands";
import type { AppCtx, PageInfo, TabSays } from "../ctx";
import { PageView } from "../remote/pages";
import { pageFor } from "../remote/pure";
import { openUrl } from "@tauri-apps/plugin-opener";
import { h } from "../dom";
import { PLACES } from "../layout/bar";
import { siteName } from "../look/pure";
import { mine, onOwn, putOwn } from "../own";
import { IS_MAC } from "../platform";
import { icon, setSign, sign, type Sign } from "../ui/icons";
import { openMenu, type MenuItem, type MenuLine } from "../ui/menu";
import { finishedBy, nowOf, programFacts, signOf, sinceOf, wordOf, type Doing } from "../ui/signs";
import { as, who, type Who } from "../ui/who";
import { CAREFUL_MS, standsAt } from "./gate";
import { isNews, pageLabel, programLabel } from "./label";
import { LINE_BROKE, overSsh } from "./line";
import { TermView, type TermSpec } from "./term";
import { Usage, along, inOrder, shifted } from "./usage";
import { broke, cleanTitle, sameSpec, readNote, runsNow, writeNote, type Pane, type ProgramStatus, type TabNote } from "./util";

export interface TabMeta {
  key: string;
  title: string;
  subtitle?: string;
  /** A name the person gave; it wins over the terminal's own title. */
  name?: string;
  /** Tether tells it to the session as it starts, and never again. What the person says to it stands in `args`. */
  say?: string;
  /** The Mac says aloud when it stops. */
  calls?: boolean;
}

/** Why a tab stands there without its program, and whether the person can start it from there. */
export interface Why { says: string; starts: boolean }

/** A terminal that already runs, to be shown in a tab again. */
export interface KeptTab {
  id: string;
  spec: TermSpec;
  meta: TabMeta;
  /** It does not run yet. */
  why?: Why;
}

/**
 * A place in the strip that is no tab: it stands before the others, cannot be closed or moved, and is
 * never what a session, a drag or a restart is about.
 */
export interface Fixed {
  name: "persona" | "agents";
  button: HTMLElement;
  pane: HTMLElement;
  /** It came to the front, or left it. */
  shown(on: boolean): void;
  focus(): void;
}

/** What is in front, for the top bar. */
export type Front =
  | { kind: "tab"; key: string; pty: string | null; title: string; sign: Sign; since: number; beside: boolean }
  /** `opened`: the address its tab was opened for. */
  | { kind: "page"; page: PageInfo; opened: string }
  | { kind: "place"; name: Fixed["name"] };

/** One of the open tabs, for a list of them. `about`: what stands beside its title; of a web page the name of its button and where it is. */
export interface OpenTab { key: string; pty: string | null; title: string; about: string; sign: Sign; front: boolean; /** Back leads to it. */ before: boolean }

/** A terminal in front, for the page that lies in its pane. */
export interface FrontTab {
  key: string;
  view: TermView;
  pane: HTMLElement;
  /** what runs there, and where */
  spec: TermSpec;
  title(): string;
}

export interface TermTabsOptions {
  /** Which strip this is, so that a kept terminal finds its way back. */
  pane: Pane;
  /** What else the next page should get back with a tab. */
  extra?(key: string): unknown;
  /** What stands there without a tab. */
  empty: (Node | string)[];
  confirmText: string;
  plusTitle: string;
  onPlus(): void;
  /** The active tab changed, or was activated again (with what it was opened with); null when the last tab closed. */
  onActivate?(key: string | null, tab: { spec: TermSpec; meta: TabMeta } | null): void;
  /** A page tab came to the front; null when a terminal did, or the last tab closed. */
  onPage?(page: PageInfo | null): void;
  onPageUrl?(page: PageInfo, url: string): void;
  onPageClosed?(page: PageInfo): void;
  /** Pages were opened, closed, or moved on. */
  onPages?(all: PageInfo[]): void;
  /**
   * It ended without anybody wanting that, or, on another machine, for a reason that is not known
   * (`sure` false), or the line of ssh broke (`line`). `worked`: in the middle of something. `unseen`: while that machine could not be reached.
   */
  onBroke?(key: string, worked: boolean, sure: boolean, unseen: boolean, line: boolean): void;
  /** The tab's process ended: by itself (with its code), or because a running tab was closed (null). */
  onExit?(key: string, code: number | null): void;
  /** The pid of the tab's process once known; null when that process is gone. */
  onPid?(key: string, pid: number | null, spec: TermSpec): void;
  /** The program of the tab says that it does something else now. */
  onStatus?(key: string): void;
  /** The page over the terminal in front takes the keyboard. False: there is none. */
  focusPage?(): boolean;
  /** The tab shows a new title taken from the terminal. */
  onTitle?(key: string): void;
  /** The tab is gone. */
  onClosed?(key: string): void;
  /** The person wants to name the session of this tab. */
  rename?(key: string): void;
  /** More entries for the menu of this tab. */
  entries?(key: string, spec: TermSpec): MenuItem[];
  /** Another program runs in the tab's terminal; `moved`: under another account. What the tab says below its title, if that changes. */
  onRuns?(key: string, note: TabNote, moved: boolean): string | undefined;
  /** The spec to use for 'press Enter to restart'. */
  restartSpec?(key: string, spec: TermSpec): TermSpec;
}

interface Tab {
  key: string;
  /** what the tab was opened with (a restart may run something else) */
  spec: TermSpec;
  meta: TabMeta;
  view: TermView | PageView;
  tabEl: HTMLElement;
  titleEl: HTMLElement;
  subEl: HTMLElement;
  badgeEl: HTMLElement;
  signEl: HTMLElement;
  paneEl: HTMLElement;
  termTitle: string;
  titleTimer: number | null;
  status: ProgramStatus | null;
  /** What its page says, while that is in front, and what the registry does. */
  page: Doing | null;
  live: SessionInfo["live"];
  /** Its account is at a limit. */
  limited: boolean;
  /** What it does, from all who say something about it. */
  now: ReturnType<typeof nowOf>;
  /** When that began, in ms; 0 for what is older than this page. */
  statusAt: number;
  /** It was working when its program ended. */
  worked: boolean;
  /** When its program started here; 0 for one that ran before. */
  since: number;
  /** Of a page: the address it was opened for. */
  opened?: string;
  /** Why nothing runs in it. */
  why?: Why;
}

/** A program may animate its title; the tab strip follows at most this often. */
const TITLE_THROTTLE_MS = 300;
const USE_TICK_S = 15;
/** Nobody touched the computer for this long: the tab in front is not being used. */
const IDLE_S = 120;
/** A press that moves less than this is a click. */
const DRAG_FROM = 5;

/** Tab strip + stacked terminals. Used for both Claude tabs and shell tabs. */
export class TermTabs {
  private readonly ctx: AppCtx;
  private readonly opts: TermTabsOptions;
  private readonly tabs: Tab[] = [];
  private active: Tab | null = null;
  private readonly fixed: Fixed[] = [];
  /** The one of them that is in front. No tab is active then. */
  private fixedOn: Fixed | null = null;
  /** The tab that was in front before the fixed place. */
  private before: Tab | null = null;

  private readonly strip: HTMLElement;
  private readonly stripTabs: HTMLElement;
  private readonly body: HTMLElement;
  private readonly empty: HTMLElement;
  /** tabs with a question on screen, so a second Cmd+W does not stack another */
  private readonly asking = new Set<Tab>();
  private readonly usage: Usage;
  private readonly store: string;
  /** A line over the terminal: that it does not listen yet, or who brought it to the front. */
  private readonly line = h("div", { class: "term-line", role: "status" });
  private lineFor: "moment" | "hands" | "ended" | null = null;
  private lineTimer = 0;
  private bySelf: boolean;
  private dragged = false;
  /** What was in front, the newest first. */
  private recent: (Tab | Fixed)[] = [];

  constructor(el: HTMLElement, ctx: AppCtx, opts: TermTabsOptions) {
    this.ctx = ctx;
    this.opts = opts;
    this.store = "tether.tabs." + opts.pane;
    this.usage = new Usage(localStorage.getItem(this.store + ".use"));
    this.bySelf = mine().here[`sorted-${opts.pane}`];
    onOwn(() => {
      const to = mine().here[`sorted-${opts.pane}`];
      if (to !== this.bySelf) this.sortSelf(to);
    });
    window.setInterval(() => void this.used().catch(() => undefined), USE_TICK_S * 1000);

    this.stripTabs = h("div", { class: "term-tabs", role: "tablist", "aria-label": opts.pane === "shell" ? "Terminals" : "Sessions and pages" });
    this.stripTabs.addEventListener(
      "wheel",
      (ev) => {
        if (ev.deltaY && !ev.deltaX) this.stripTabs.scrollLeft += ev.deltaY;
      },
      { passive: true },
    );
    // Less room, by a smaller window or a file beside it: the tab in front stays in sight.
    new ResizeObserver(() => {
      if (!this.fixedOn) this.active?.tabEl.scrollIntoView({ block: "nearest", inline: "nearest" });
    }).observe(this.stripTabs);
    // Another tab in front, one more or one less.
    new MutationObserver(() => ctx.emit("menu-moved", undefined)).observe(this.stripTabs, { childList: true, subtree: true, attributeFilter: ["aria-selected"] });
    const plus = h(
      "button",
      {
        class: "term-plus",
        type: "button",
        title: opts.plusTitle,
        "aria-label": opts.plusTitle,
        onClick: () => {
          try {
            this.opts.onPlus();
          } catch (e) {
            this.toast(String(e));
          }
        },
      },
      icon("plus"),
    );
    this.strip = h("div", { class: "term-strip", "data-part": opts.pane === "shell" ? "terminals" : "tabs", "data-agent": "free" }, this.stripTabs, plus, this.allTabs());
    this.strip.addEventListener("keydown", (e) => this.keyIn(e));
    // A press on a tab takes the keyboard from nobody; what comes to the front then gets it.
    this.strip.addEventListener("mousedown", (e) => e.preventDefault());
    this.strip.addEventListener("focusout", (e) => !this.strip.contains(e.relatedTarget as Node | null) && this.setStop());
    this.empty = h("div", { class: "term-empty" }, opts.empty);
    this.body = h("div", { class: "term-body" }, this.empty, this.line);
    this.line.hidden = true;
    // This one stays with the person: a press by a session is not trusted.
    this.line.addEventListener("click", (e) => {
      const t = this.active;
      if (!e.isTrusted || !t) return;
      if (this.lineFor === "ended" && t.view instanceof TermView) t.view.revive(null);
      this.take(t);
    });
    this.body.addEventListener("focusin", (e) => {
      if (this.lineFor === "hands" && this.active?.paneEl.contains(e.target as Node)) this.say(null);
    });
    el.appendChild(h("div", { class: "term-root" }, this.strip, this.body));
    window.addEventListener("focus", () => {
      if (this.active) this.seen(this.active);
    });
  }

  count(): number {
    return this.tabs.length;
  }

  setFixed(f: Fixed): void {
    this.fixed.push(f);
    f.pane.style.display = "none";
    f.button.setAttribute("aria-selected", "false");
    f.button.tabIndex = -1;
    f.button.addEventListener("click", () => this.showFixed(f.name));
    this.strip.insertBefore(h("div", { class: "term-fixed", role: "tablist" }, f.button), this.stripTabs);
    this.body.appendChild(f.pane);
    this.setStop();
  }

  /** Every place of the strip that the arrows reach. */
  private stops(): HTMLElement[] {
    return [...this.fixed.map((f) => f.button), ...this.tabs.map((t) => t.tabEl)];
  }

  /** The strip is one stop for Tab: what is in front, or where the arrows are. */
  private setStop(at: HTMLElement | undefined = this.fixedOn?.button ?? this.active?.tabEl ?? this.stops()[0]): void {
    for (const el of this.stops()) el.tabIndex = el === at ? 0 : -1;
  }

  private keyIn(e: KeyboardEvent): void {
    const all = this.stops();
    const at = all.indexOf(e.target as HTMLElement);
    if (at < 0 || e.metaKey || e.ctrlKey || e.altKey) return;
    const tab = this.tabs.find((t) => t.tabEl === e.target);
    const to = e.shiftKey ? null : along(all.length, at, e.key);
    if (to !== null) {
      this.setStop(all[to]);
      all[to].focus();
      all[to].scrollIntoView({ block: "nearest", inline: "nearest" });
    } else if (!tab) return; // a button of its own
    else if (e.key === "Enter" || e.key === " ") this.activate(tab);
    else if (e.key === "Delete" || e.key === "Backspace") void this.requestClose(tab);
    else if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
      const r = tab.tabEl.getBoundingClientRect();
      this.menu(tab, r.left, r.bottom);
    } else return;
    e.preventDefault();
    e.stopPropagation();
  }

  /** At the end of the strip: all of them by name, also those that are scrolled away. */
  private allTabs(): HTMLElement {
    const b = h("button", { class: "term-plus term-all", type: "button", title: "All tabs", "aria-label": "All tabs", "aria-haspopup": "menu" }, icon("open"));
    b.addEventListener("click", () => {
      const r = b.getBoundingClientRect();
      const lines: MenuLine[] = this.tabs.map((t) => {
        const word = this.wordFor(t);
        return { label: (t.titleEl.textContent ?? "") + (word ? " · " + word : ""), on: t === this.active, agent: "free", action: () => this.activate(t) };
      });
      openMenu(r.right, r.bottom + 4, lines.length ? lines : [{ heading: "No tab is open" }]);
    });
    return b;
  }

  /** The next tab, or the one before, round and round. */
  step(by: 1 | -1): void {
    this.goTo(stepped(this.tabs.length, this.active ? this.tabs.indexOf(this.active) : -1, by));
  }

  /** The tab at this place, from 0. */
  goTo(at: number): void {
    const tab = this.tabs[at];
    if (tab && tab !== this.active) this.activate(tab);
    else if (tab) this.take(tab);
  }

  /** What was in front before this, whoever changed it; undefined when there was nothing. */
  private get last(): Tab | Fixed | undefined {
    return this.recent.find((t) => t !== this.active && t !== this.fixedOn && this.there(t));
  }

  private there(t: Tab | Fixed): boolean {
    return "name" in t || this.tabs.includes(t);
  }

  goBack(): void {
    const to = this.last;
    if (to && "name" in to) this.showFixed(to.name);
    else if (to) this.activate(to);
  }

  canGoBack(): boolean {
    return this.last !== undefined;
  }

  /** What `goBack` leads to, by its name. */
  backTo(): string | null {
    const to = this.last;
    return to ? ("name" in to ? PLACES[to.name] : (to.titleEl.textContent ?? "")) : null;
  }

  front(): Front | null {
    if (this.fixedOn) return { kind: "place", name: this.fixedOn.name };
    const t = this.active;
    if (!t) return null;
    if (t.view instanceof PageView) return { kind: "page", page: t.view.info, opened: t.opened ?? "" };
    return { kind: "tab", key: t.key, pty: t.view.ptyId, title: t.titleEl.textContent ?? "", sign: t.signEl.dataset.sign as Sign, since: this.sinceOf(t), beside: t.now.beside };
  }

  /** The other tabs that stopped, rang or have news, and were not looked at since. Whether a session needs the person is known elsewhere; of a terminal only here. */
  news(): { key: string; title: string; finished: boolean }[] {
    return this.tabs.flatMap((t) => {
      const has = (cls: string) => t.tabEl.classList.contains(cls);
      if (t === this.active || !this.hasNews(t) || this.isAside(t) || (this.opts.pane === "claude" && has("term-tab-waits"))) return [];
      return [{ key: t.key, title: t.titleEl.textContent ?? "", finished: has("term-tab-done") }];
    });
  }

  /** All of them, the one that was in front last first. */
  list(): OpenTab[] {
    const last = this.last;
    const order = [...this.recent.filter((t): t is Tab => !("name" in t) && this.there(t))];
    return [...order, ...this.tabs.filter((t) => !order.includes(t))].map((t) => ({
      key: t.key,
      pty: t.view.ptyId,
      title: t.titleEl.textContent ?? "",
      // A page calls itself what it likes; where it is cannot be made up.
      about: t.view instanceof PageView ? [...new Set([t.view.info.name, siteName(t.view.info.url)])].filter(Boolean).join(", ") : [this.wordFor(t), t.subEl.textContent].filter(Boolean).join(", "),
      sign: t.signEl.dataset.sign as Sign,
      front: t === this.active,
      before: t === last,
    }));
  }

  canStep(): boolean {
    return this.tabs.length > (this.active ? 1 : 0);
  }

  /** The find bar of the terminal in front. A web page has none. */
  find(): void {
    this.activeView()?.openFind();
  }

  private cameUp(what: Tab | Fixed): void {
    this.recent = [what, ...this.recent.filter((t) => t !== what && this.there(t))];
  }

  /** Without a name: any of them. */
  fixedInFront(name?: Fixed["name"]): boolean {
    return !!this.fixedOn && (!name || this.fixedOn.name === name);
  }

  /** Brings a fixed place to the front. No tab is active then. */
  showFixed(name: Fixed["name"]): void {
    const f = this.fixed.find((x) => x.name === name);
    if (!f) return;
    if (this.fixedOn !== f) {
      // From one to the other: back still leads to the tab.
      const before = this.fixedOn ? this.before : this.active;
      this.hideFixed();
      this.before = before;
      this.active = null;
      this.cameUp(f);
      this.fixedOn = f;
      for (const t of this.tabs) {
        this.markFront(t, false);
        if (t.view instanceof PageView) t.view.hide();
      }
      this.empty.style.display = "none";
      this.markFixed(f, true);
      this.setStop();
      this.say(null);
      this.moved();
      this.call(() => this.opts.onPage?.(null));
      this.call(() => this.opts.onActivate?.(null, null));
      this.call(() => f.shown(true));
    }
    if (who().person) this.call(() => f.focus());
    else this.leaveHidden(f.pane);
  }

  /** Back to the tab that was in front before. */
  leaveFixed(): void {
    if (!this.fixedOn) return;
    const back = this.before && this.tabs.includes(this.before) ? this.before : this.tabs[this.tabs.length - 1];
    if (back) return this.activate(back);
    this.hideFixed();
    this.empty.style.display = "";
    this.moved();
  }

  private hideFixed(): void {
    const f = this.fixedOn;
    if (!f) return;
    this.fixedOn = null;
    this.before = null;
    this.markFixed(f, false);
    this.call(() => f.shown(false));
  }

  private markFixed(f: Fixed, on: boolean): void {
    f.pane.style.display = on ? "" : "none";
    f.button.classList.toggle("term-tab-active", on);
    f.button.setAttribute("aria-selected", String(on));
  }

  private markFront(t: Tab, on: boolean): void {
    t.paneEl.style.display = on ? "" : "none";
    t.tabEl.classList.toggle("term-tab-active", on);
    t.tabEl.setAttribute("aria-selected", String(on));
  }

  /** Tabs whose process is running (or starting). */
  runningCount(): number {
    return this.tabs.filter((t) => t.view.running).length;
  }

  activeView(): TermView | null {
    const v = this.active?.view;
    return v instanceof TermView ? v : null;
  }

  has(key: string): boolean {
    return this.tabs.some((t) => t.key === key);
  }

  /** Show and focus the tab with this key. */
  activateKey(key: string): boolean {
    const tab = this.tabs.find((t) => t.key === key);
    if (!tab) return false;
    this.activate(tab);
    return true;
  }

  open(spec: TermSpec, meta: TabMeta): void {
    const existing = this.tabs.find((t) => t.key === meta.key);
    if (!existing) {
      this.create(spec, meta);
      return;
    }
    if (sameSpec(existing.spec, spec)) {
      this.activate(existing);
      return;
    }
    // Same key, another account or other arguments: showing the old tab would run nothing
    // of what was asked for. A dead tab is replaced; a running one only with consent.
    if (!existing.view.running) {
      this.close(existing);
      this.create(spec, meta);
      return;
    }
    void this.ask(
      existing,
      "This session is running in a tab under another account or with other options. Close that tab and open the session again as requested? The running process stops.",
      "Close and reopen",
      () => {
        this.close(existing);
        this.create(spec, meta);
      },
    );
  }

  /** Open a page, or bring the one that is there to the front. `quiet` adds the tab without loading it. */
  openPage(want: { configDir: string; name: string; url?: string; fresh?: boolean; site?: string }, quiet?: PageInfo): void {
    const pages = this.pages();
    const had = quiet ? null : pageFor(pages, want);
    if (had) {
      this.activateKey("page:" + had.id);
      return;
    }
    const info: PageInfo = quiet ?? { id: crypto.randomUUID(), configDir: want.configDir, name: want.name, url: want.url ?? "https://claude.ai/code", title: want.site ? want.name : "Claude" };
    if (!quiet && want.site) {
      info.site = want.site;
      if (!want.fresh) info.home = want.url;
    }
    const host = h("div", { class: "term-page" });
    const paneEl = h("div", { class: "term-pane term-pane-page" }, host);
    paneEl.style.display = "none";
    this.body.appendChild(paneEl);
    const meta: TabMeta = { key: "page:" + info.id, title: info.title };
    const { closeBtn, ...els } = this.tabButton(meta);
    const { tabEl } = els;
    tabEl.classList.add("term-tab-page");
    const tab: Tab = {
      key: meta.key,
      spec: { machine: "local", kind: "claude", cwd: "" } as TermSpec,
      meta,
      view: new PageView(host, info, {
        onTitle: (t) => {
          info.title = tab.meta.title = t;
          const was = tab.badgeEl.textContent ?? "";
          if (this.showTitle(tab)) this.pagesChanged();
          if (this.active !== tab && isNews(was, tab.badgeEl.textContent ?? "")) tabEl.classList.add("term-tab-bell");
          this.paint(tab);
          this.moved();
        },
        onUrl: (url) => {
          if (info.url !== url) {
            info.url = url;
            this.showTitle(tab);
            this.pagesChanged();
          }
          this.call(() => this.opts.onPageUrl?.(info, url));
        },
      }),
      ...els,
      paneEl,
      termTitle: "",
      titleTimer: null,
      status: null,
      page: null,
      live: null,
      limited: false,
      now: nowOf({}),
      statusAt: 0,
      worked: false,
      since: 0,
      opened: info.home ?? info.url,
    };
    this.tabs.push(tab);
    this.showTitle(tab);
    this.paint(tab);
    this.wire(tab, closeBtn);
    if (!quiet) {
      this.save(".order", JSON.stringify(this.keys()));
      this.activate(tab);
      this.pagesChanged();
    }
  }

  pages(): PageInfo[] {
    return this.tabs.flatMap((t) => (t.view instanceof PageView ? [t.view.info] : []));
  }

  pageInFront(): boolean {
    return this.active?.view instanceof PageView;
  }

  private pagesChanged(): void {
    this.call(() => this.opts.onPages?.(this.pages()));
  }

  /** Show terminals that already run, in their old order; `activeKey` (else the last) comes to the front. */
  restore(kept: KeptTab[], activeKey: string | null): void {
    for (const k of kept) if (!this.has(k.meta.key)) this.create(k.spec, k.meta, k.id, k.why);
    this.remembered();
    const front = this.tabs.find((t) => t.key === activeKey) ?? this.tabs[this.tabs.length - 1];
    // The person may have gone to the fixed place while the tabs were being read.
    if (this.fixedOn) this.before ??= front ?? null;
    else if (front) this.activate(front);
  }

  /** Another reason why nothing runs in it. */
  setWhy(key: string, why: Why): void {
    const tab = this.tabs.find((t) => t.key === key);
    if (!tab?.why) return;
    tab.why = why;
    if (tab === this.active && this.lineFor === "ended") this.say(null);
  }

  /** Does something with tabs without taking the person away from where they are, or from what they type. */
  aside(what: () => void, front = false): void {
    const was = this.active;
    const fixed = this.fixedOn;
    const before = this.before;
    const at = document.activeElement;
    const line = this.lineFor;
    what();
    if (fixed && !this.fixedOn) {
      this.showFixed(fixed.name);
      if (before && this.tabs.includes(before)) this.before = before;
    }
    if (!front && was && this.active !== was && this.tabs.includes(was)) {
      this.activate(was, { back: true });
      if (line === "hands") this.say(line);
    }
    // One that is not in front any more does not take it.
    if (at instanceof HTMLElement && at !== document.body && at.isConnected && at !== document.activeElement) at.focus();
  }

  /** The terminals that run in a tab here. */
  runs(id: string): boolean {
    return this.tabs.some((t) => t.view.running && t.view.ptyId === id);
  }

  /** Show a running terminal: in the tab that already has it, or in a new one. */
  show(k: KeptTab): void {
    const tab = this.tabs.find((t) => t.view.ptyId === k.id);
    if (!tab) {
      this.create(k.spec, k.meta, k.id);
      this.activateKey(k.meta.key);
      return;
    }
    if (tab.view.taken) tab.view.reattach();
    this.activate(tab);
  }

  /** Puts the tabs in the order they were left in. */
  remembered(): void {
    try {
      const saved: unknown = JSON.parse(localStorage.getItem(this.store + ".order") ?? "[]");
      if (Array.isArray(saved)) this.arrange(inOrder(this.keys(), saved.filter((k): k is string => typeof k === "string")), false);
    } catch {
      /* the order they are in */
    }
  }

  /** Whether this tab calls the person when it stops, and whether another device shows it now; null when there is none. */
  about(key: string): { calls: boolean; taken: boolean } | null {
    const t = this.tabs.find((x) => x.key === key);
    return t ? { calls: !!t.meta.calls, taken: t.view.taken } : null;
  }

  /** Brings the tab with this terminal to the front. False: there is none. */
  showPty(id: string): boolean {
    const t = this.tabs.find((x) => x.view.ptyId === id);
    if (t) this.activate(t);
    return !!t;
  }

  hasPty(id: string): boolean {
    return this.tabs.some((t) => t.view.ptyId === id);
  }

  /** A quit that would have kept the terminals running failed: show them here again. */
  reattach(): void {
    for (const t of this.tabs) t.view.reattach();
  }

  /** What `extra` says about this tab has changed. */
  renote(key: string): void {
    this.tabs.find((t) => t.key === key)?.view.renote();
  }

  /** The same session again in the tab whose program broke. */
  revive(key: string, say: string | null): void {
    const v = this.tabs.find((t) => t.key === key)?.view;
    if (v instanceof TermView) v.revive(say);
  }

  setName(key: string, name: string | undefined): void {
    const tab = this.tabs.find((t) => t.key === key);
    if (!tab || tab.meta.name === name) return;
    tab.meta = { ...tab.meta, name };
    this.showTitle(tab);
    tab.view.renote();
  }

  /** "sent", or why not: no tab ("none"), or the active tab's process has ended ("exited"). */
  sendText(text: string): "sent" | "none" | "exited" {
    const t = this.active;
    if (!t || t.view instanceof PageView) return "none";
    if (!t.view.running) return "exited";
    t.view.sendText(text);
    this.take(t);
    return "sent";
  }

  /** Keyboard focus to the active terminal. */
  focus(): void {
    if (!this.fixedOn) this.active && this.take(this.active);
    else if (who().person) this.fixedOn.focus();
  }

  frontTab(): FrontTab | null {
    const t = this.active;
    if (!t || !(t.view instanceof TermView)) return null;
    return { key: t.key, view: t.view, pane: t.paneEl, spec: t.spec, title: () => t.titleEl.textContent ?? "" };
  }

  /** The keyboard goes to this terminal when the person did this, and nowhere when somebody else did. */
  private take(tab: Tab): void {
    if (who().person && !(tab === this.active && this.opts.focusPage?.())) tab.view.focus();
  }

  /** What is not in front any more must not go on getting what is typed. */
  private leaveHidden(front: HTMLElement): void {
    const at = document.activeElement;
    if (at instanceof HTMLElement && this.body.contains(at) && !front.contains(at)) at.blur();
  }

  private say(what: "moment" | "hands" | null, by?: Who): void {
    clearTimeout(this.lineTimer);
    const v = this.activeView();
    if (!what && v?.ended && !v.taken) {
      this.lineFor = "ended";
      this.line.hidden = false;
      const why = this.active?.why;
      this.line.classList.toggle("is-why", !!why);
      this.line.classList.toggle("is-hands", !why || why.starts);
      this.line.textContent = why ? why.says + (why.starts ? " Click here to go on with it now." : "") : v.resumes() ? "Ended. Click here to resume." : "Ended. Click here to start again.";
      return;
    }
    this.lineFor = what;
    this.line.hidden = !what;
    this.line.classList.toggle("is-hands", what === "hands");
    this.line.classList.toggle("is-why", false);
    if (what) this.line.textContent = what === "moment" ? "Listens in a moment" : (by?.name ? `Opened by "${by.name}". ` : "") + "Click here to type" + (this.last !== undefined && this.opts.pane === "claude" ? `, or go back with ${keyText("back", IS_MAC)}.` : ".");
    if (what === "moment") this.lineTimer = window.setTimeout(() => this.say(null), CAREFUL_MS);
  }

  /**
   * Close the active tab; a running one asks first. Resolves true once it is closed, false when declined or there is no tab.
   * `end`: a program that another device has taken over ends too, and asks first as well.
   */
  requestCloseActive(end = false): Promise<boolean> {
    if (!this.active) return Promise.resolve(false);
    return this.requestClose(this.active, end);
  }

  /** The visible screen of the active terminal as plain text (used by the in-app checks). */
  screenText(): string {
    const view = this.activeView();
    if (!view) return "";
    const buf = view.term.buffer.active;
    const lines: string[] = [];
    for (let i = 0; i < view.term.rows; i++) {
      lines.push(buf.getLine(buf.viewportY + i)?.translateToString(true) ?? "");
    }
    return lines.join("\n");
  }

  isRunning(key: string): boolean {
    return this.tabs.some((t) => t.key === key && t.view.running);
  }

  /** Close one tab without asking; its process stops, also when another device shows it now. */
  closeKey(key: string): void {
    const tab = this.tabs.find((t) => t.key === key);
    if (tab) this.close(tab, true);
  }

  /** Close every tab without asking; their processes stop. */
  closeAll(): void {
    for (const t of [...this.tabs]) this.close(t);
  }

  // --------------------------------------------------------------- private

  /** The top bar may have to say something else. */
  private moved(): void {
    this.ctx.emit("front-says", undefined);
  }

  private keys(): string[] {
    return this.tabs.map((t) => t.key);
  }

  private save(name: string, text: string): void {
    try {
      localStorage.setItem(this.store + name, text);
    } catch {
      /* not remembered */
    }
  }

  private arrange(keys: string[], keep = true): void {
    if (keys.join("\n") !== this.keys().join("\n")) {
      this.tabs.sort((a, b) => keys.indexOf(a.key) - keys.indexOf(b.key));
      for (const t of this.tabs) this.stripTabs.appendChild(t.tabEl);
      if (keep) this.pagesChanged();
    }
    if (keep) this.save(".order", JSON.stringify(this.keys()));
  }

  private sortByUse(): void {
    this.arrange(this.usage.sorted(this.keys()));
  }

  /** The tab in front was used for one more tick, when somebody is there. */
  private async used(): Promise<void> {
    const tab = this.active;
    if (!tab) return;
    const s = await api.updateState();
    if (!s.focused || s.idleS > IDLE_S || this.active !== tab) return;
    this.usage.spend(tab.key, USE_TICK_S);
    this.usage.keep(this.keys());
    this.save(".use", this.usage.text());
    // never under the pointer: a click would hit another tab
    if (this.bySelf && !this.dragged && !this.stripTabs.matches(":hover")) this.sortByUse();
  }

  private menu(tab: Tab, x: number, y: number): void {
    const page = tab.view instanceof PageView ? tab.view : null;
    const info = page?.info;
    openMenu(x, y, [
      ...(page && info?.site
        ? [
            { label: "Reload", action: () => page.go(info.url) },
            ...(info.home ? [{ label: "Back to " + info.name, action: () => page.go(info.home!) }] : []),
            { label: "Open in browser", action: () => void openUrl(info.url).catch((e) => this.ctx.toast("Could not open the browser: " + String(e), "error")) },
          ]
        : []),
      ...(page?.sizes() ?? []),
      ...((!page && tab.spec && this.opts.entries?.(tab.key, tab.spec)) || []),
      { label: "Move to the start", separatorBefore: !!page, disabled: this.tabs[0] === tab, action: () => (this.sortSelf(false), this.arrange([tab.key, ...this.keys().filter((k) => k !== tab.key)])) },
      { label: "Move left", disabled: this.tabs[0] === tab, action: () => this.shift(tab, -1) },
      { label: "Move right", disabled: this.tabs[this.tabs.length - 1] === tab, action: () => this.shift(tab, 1) },
      { label: "Sort by use now", disabled: this.tabs.length < 2, action: () => this.sortByUse() },
      { label: "Keep sorted by use", on: this.bySelf, action: () => this.sortSelf(!this.bySelf) },
      ...(this.canCall(tab) ? [{ label: "Call me when it stops", on: !!tab.meta.calls, action: () => this.setCalls(tab, !tab.meta.calls) }] : []),
      ...(this.opts.rename && !page && tab.spec?.args?.[0] !== "auth" ? [{ label: "Rename...", action: () => this.opts.rename?.(tab.key) }] : []),
      { label: "Close", action: () => void this.requestClose(tab) },
    ]);
  }

  /** Sessions whose program runs on this Mac. */
  private canCall(tab: Tab): boolean {
    return IS_MAC && this.opts.pane === "claude" && tab.view instanceof TermView && tab.spec?.machine === "local" && tab.spec.args?.[0] !== "auth";
  }

  private setCalls(tab: Tab, on: boolean): void {
    tab.meta = { ...tab.meta, calls: on || undefined };
    tab.tabEl.classList.toggle("term-tab-calls", on);
    tab.view.renote();
    if (on) this.ctx.toast(`You hear it when "${tab.meta.name || tab.termTitle || tab.meta.title}" stops or asks something.`);
  }

  private shift(tab: Tab, by: 1 | -1): void {
    this.sortSelf(false);
    this.arrange(shifted(this.keys(), tab.key, by));
    tab.tabEl.scrollIntoView({ block: "nearest", inline: "nearest" });
  }

  sorted(to?: boolean): boolean {
    if (to !== undefined) this.sortSelf(to);
    return this.bySelf;
  }

  private sortSelf(on: boolean): void {
    if (this.bySelf === on) return;
    this.bySelf = on;
    putOwn([{ kind: "here", key: `sorted-${this.opts.pane}`, value: on }]);
    if (on) this.sortByUse();
  }

  /**
   * Dragging along the strip. With pointer events, because the page gets no drop events here.
   * The neighbours move around the dragged tab: moved itself, it would lose the pointer.
   */
  private drag(tab: Tab, down: PointerEvent): void {
    const { tabEl } = tab;
    const strip = this.stripTabs;
    const at = (e: PointerEvent) => e.clientX + strip.scrollLeft;
    let from = at(down);
    let on = false;
    const move = (e: PointerEvent) => {
      if (!on) {
        if (Math.abs(at(e) - from) < DRAG_FROM) return;
        on = this.dragged = true;
        tabEl.setPointerCapture(e.pointerId);
        tabEl.classList.add("term-tab-drag");
      }
      const r = strip.getBoundingClientRect();
      if (e.clientX < r.left + 24) strip.scrollLeft -= 12;
      else if (e.clientX > r.right - 24) strip.scrollLeft += 12;
      for (;;) {
        const left = tabEl.offsetLeft + at(e) - from;
        const prev = tabEl.previousElementSibling as HTMLElement | null;
        const next = tabEl.nextElementSibling as HTMLElement | null;
        if (prev && left < prev.offsetLeft + prev.offsetWidth / 2) {
          tabEl.after(prev);
          from -= prev.offsetWidth;
        } else if (next && left + tabEl.offsetWidth > next.offsetLeft + next.offsetWidth / 2) {
          tabEl.before(next);
          from += next.offsetWidth;
        } else break;
      }
      tabEl.style.transform = `translateX(${at(e) - from}px)`;
    };
    const end = (e: PointerEvent) => {
      for (const [n, f] of [["pointermove", move], ["pointerup", end], ["pointercancel", end]] as const) tabEl.removeEventListener(n, f);
      if (!on) return;
      tabEl.classList.remove("term-tab-drag");
      tabEl.style.transform = "";
      const els = Array.from(strip.children);
      this.sortSelf(false);
      this.arrange([...this.tabs].sort((a, b) => els.indexOf(a.tabEl) - els.indexOf(b.tabEl)).map((t) => t.key));
      // the click that ends the drag comes after this
      window.setTimeout(() => (this.dragged = false), 0);
    };
    tabEl.addEventListener("pointermove", move);
    tabEl.addEventListener("pointerup", end);
    tabEl.addEventListener("pointercancel", end);
  }

  /** Something went wrong. */
  private toast(msg: string): void {
    try {
      this.ctx.toast(msg, "error");
    } catch {
      /* ignore */
    }
  }

  private call(fn: () => void): void {
    try {
      fn();
    } catch (e) {
      try {
        console.warn("[terminal]", e);
      } catch {
        /* ignore */
      }
    }
  }

  private tabButton(meta: TabMeta): Pick<Tab, "tabEl" | "titleEl" | "subEl" | "badgeEl" | "signEl"> & { closeBtn: HTMLElement } {
    const closeBtn = h("button", { class: "term-tab-close", type: "button", title: "Close", "aria-label": "Close tab", tabIndex: -1, "data-agent": "each" }, icon("x"));
    const titleEl = h("span", { class: "term-tab-title" }, meta.title);
    const subEl = h("span", { class: "term-tab-sub" });
    const badgeEl = h("span", { class: "term-tab-badge" });
    const signEl = sign("ready");
    const sound = icon("sound");
    sound.classList.add("term-tab-sound");
    const tabEl = h(
      "div",
      { class: "term-tab" + (meta.calls ? " term-tab-calls" : ""), role: "tab", "aria-selected": "false", tabIndex: -1 },
      signEl,
      titleEl,
      sound,
      subEl,
      badgeEl,
      closeBtn,
    );
    this.stripTabs.appendChild(tabEl);
    return { tabEl, titleEl, subEl, badgeEl, signEl, closeBtn };
  }

  private wire(tab: Tab, closeBtn: HTMLElement): void {
    const { tabEl } = tab;
    tabEl.addEventListener("pointerdown", (ev) => {
      if (ev.button === 0 && !ev.ctrlKey && !closeBtn.contains(ev.target as Node) && this.tabs.length > 1) this.drag(tab, ev);
    });
    tabEl.addEventListener("pointerenter", () => this.showTitle(tab));
    tabEl.addEventListener("contextmenu", (ev) => {
      ev.preventDefault();
      this.menu(tab, ev.clientX, ev.clientY);
    });
    tabEl.addEventListener("click", (ev) => {
      if (closeBtn.contains(ev.target as Node) || this.dragged) return;
      this.activate(tab);
    });
    tabEl.addEventListener("auxclick", (ev) => {
      if (ev.button === 1) {
        ev.preventDefault();
        void this.requestClose(tab);
      }
    });
    closeBtn.addEventListener("click", (ev) => {
      ev.stopPropagation();
      void this.requestClose(tab);
    });
  }

  private create(spec: TermSpec, meta: TabMeta, attachTo: string | null = null, why?: Why): void {
    const host = h("div", { class: "term-host" });
    const paneEl = h("div", { class: "term-pane" }, host);
    // The pane is laid out (not display:none) while xterm opens in it, so the
    // first cell measurement and fit are real; activate() below hides the others.
    this.body.appendChild(paneEl);

    const { closeBtn, ...els } = this.tabButton(meta);
    const { tabEl } = els;

    // the hooks only run once the process is started, after `tab` is assigned
    let tab: Tab;
    let view: TermView;
    try {
      view = new TermView(host, this.ctx, {
        onState: (running) => {
          tabEl.classList.toggle("term-tab-exited", !running);
          if (!running) {
            if (tab) tab.worked = tab.status?.state === "working";
            this.statusChanged(tab, null);
          } else if (tab) {
            tab.since = Date.now();
            delete tab.why;
            this.paint(tab);
            this.showTitle(tab);
          }
          if (tab && tab === this.active && (!running || this.lineFor === "ended")) this.say(null);
        },
        onStatus: (s, old) => this.statusChanged(tab, s, old),
        onTitle: (raw) => this.titleChanged(tab, raw),
        onBell: () => {
          // a waiting session in a background tab would otherwise look like an idle one
          if (this.active !== tab) tabEl.classList.add("term-tab-bell");
          this.paint(tab);
          this.moved();
        },
        onExit: (code, unseen) => {
          this.call(() => this.opts.onExit?.(tab.key, code));
          const sure = !unseen && broke(code, tab.worked, Date.now() - tab.since);
          if (sure || (code === null && tab.spec.machine !== "local") || (code === LINE_BROKE && overSsh(tab.spec.machine))) this.call(() => this.opts.onBroke?.(tab.key, tab.worked, sure, unseen, overSsh(tab.spec.machine) && (code === LINE_BROKE || (code === null && tab.worked))));
        },
        onPid: (pid) => {
          if (tab) this.look(tab);
          this.call(() => this.opts.onPid?.(tab.key, pid, tab.spec));
        },
        mayStart: () => tab.why?.starts !== false,
        stands: () => standsAt(this.opts.pane, !view.ended, tab.status?.state ?? null),
        restartSpec: (s) => this.opts.restartSpec?.(tab.key, s) ?? s,
        onRuns: (raw, anew, was) => {
          const n = readNote(raw);
          const now = runsNow(was, n, anew);
          if (!n || !now) return null;
          tab.spec = now.spec;
          if (anew) tab.since = Date.now();
          this.call(() => {
            const subtitle = this.opts.onRuns?.(tab.key, n, now.moved);
            if (subtitle) tab.meta = { ...tab.meta, subtitle };
          });
          this.showTitle(tab);
          return now.spec;
        },
        note: (s) =>
          writeNote({
            pane: this.opts.pane,
            key: tab.key,
            title: tab.meta.name || tab.termTitle || tab.meta.title,
            subtitle: tab.meta.subtitle,
            calls: tab.meta.calls,
            spec: s,
            extra: this.opts.extra?.(tab.key),
          }),
      });
    } catch (e) {
      paneEl.remove();
      tabEl.remove();
      this.toast("Could not create terminal: " + String(e));
      return;
    }
    tab = { key: meta.key, spec, meta, view, ...els, paneEl, termTitle: "", titleTimer: null, status: null, page: null, live: null, limited: false, now: nowOf({}), statusAt: 0, worked: false, since: attachTo === null ? Date.now() : 0 };
    this.showTitle(tab);
    this.tabs.push(tab);

    this.wire(tab, closeBtn);

    if (attachTo !== null) {
      // restore() brings one of them to the front once all are there
      paneEl.style.display = "none";
      if (why) {
        tab.why = why;
        view.stand(spec);
        return;
      }
      view.attach(spec, attachTo).catch(() => {});
      return;
    }
    this.save(".order", JSON.stringify(this.keys()));
    this.activate(tab);
    view.start(spec, meta.say ?? null, meta.say ? "nobody" : "owner").catch(() => {
      /* start never rejects; belt and braces */
    });
  }

  /** The tab is in front of the person: nothing about it is news any more. */
  private seen(tab: Tab): void {
    tab.tabEl.classList.remove("term-tab-bell", "term-tab-done");
    this.paint(tab);
    tab.view.markSeen();
    this.moved();
  }

  /** What the tab with this key says of itself, for the list. */
  says(key: string): TabSays | null {
    const tab = this.tabs.find((t) => t.key === key);
    if (!tab || !(tab.view instanceof TermView) || !tab.view.running) return null;
    return { state: tab.now.state, since: this.sinceOf(tab), news: this.hasNews(tab), beside: tab.now.beside };
  }

  /** Those whose program says that it waits, or that something broke. */
  whoAsk(): { key: string; tab: string; title: string; error: boolean; msg: string; since: number }[] {
    return this.tabs.flatMap((t) => {
      const state = t.view instanceof TermView && t.view.running ? (t.status?.state ?? null) : null;
      if ((state !== "blocked" && state !== "error") || t.view.ptyId === null) return [];
      return [{ key: t.key, tab: t.view.ptyId, title: t.titleEl.textContent ?? "", error: state === "error", msg: t.status?.msg ?? "", since: t.statusAt }];
    });
  }

  /** The terminals that the person has put aside: they do not count as waiting, and their diamond is empty. */
  private later: ReadonlySet<string> = new Set();
  setAside(ids: readonly string[]): void {
    this.later = new Set(ids);
    for (const t of this.tabs) this.paint(t);
    this.moved();
  }
  private isAside = (tab: Tab): boolean => tab.view.ptyId !== null && this.later.has(tab.view.ptyId);

  private sinceOf = (tab: Tab): number => sinceOf(tab.now.state, tab.statusAt, tab.live);

  /** By terminal: the backend may speak before the tab knows which one it has. */
  private readonly doing = new Map<string, Doing>();
  setDoing(pty: string, doing: Doing): void {
    this.doing.set(pty, doing);
    for (const t of this.tabs) if (t.view.ptyId === pty) this.look(t);
  }
  /** As the list of sessions knows it. */
  setLive(key: string, live: SessionInfo["live"], limited: boolean): void {
    const tab = this.tabs.find((t) => t.key === key);
    if (!tab || (tab.limited === limited && tab.live?.status === live?.status && tab.live?.statusAt === live?.statusAt)) return;
    [tab.live, tab.limited] = [live, limited];
    this.look(tab);
  }
  setPage(key: string, page: Doing | null): void {
    const tab = this.tabs.find((t) => t.key === key);
    if (!tab) return;
    tab.page = page;
    this.look(tab);
  }

  /** What it does now. `old`: that has begun before this page was there. */
  private judge(tab: Tab, old = false): void {
    const { ptyId } = tab.view;
    const now = nowOf({ page: tab.page, own: tab.status?.state, doing: ptyId === null ? null : this.doing.get(ptyId), live: tab.live });
    // Known for the first time, and not by the terminal itself: it may have begun long ago.
    if (now.state !== tab.now.state) tab.statusAt = old || now.state === null || (tab.now.state === null && !tab.status) ? 0 : Date.now();
    tab.now = now;
    tab.tabEl.classList.toggle("term-tab-busy", now.state === "working");
    tab.tabEl.classList.toggle("term-tab-waits", now.state === "blocked" || now.state === "error");
  }
  private look(tab: Tab): void {
    if (!(tab.view instanceof TermView) || !tab.view.running) return;
    const was = tab.now;
    this.judge(tab);
    const news = finishedBy(tab.status?.state, was, tab.now);
    if (news !== null) tab.tabEl.classList.toggle("term-tab-done", news);
    if (news && this.active === tab && document.hasFocus()) this.seen(tab);
    else this.paint(tab);
    this.showTitle(tab);
    if (JSON.stringify(tab.now) !== JSON.stringify(was)) this.ctx.emit("tab-says", undefined);
    this.moved();
  }

  private hasNews(tab: Tab): boolean {
    return tab.tabEl.classList.contains("term-tab-done") || tab.tabEl.classList.contains("term-tab-bell");
  }

  /** The sign shows what the program does as long as it does it. A bell and "finished" are news, and go once the tab is looked at. */
  private paint(tab: Tab): void {
    const page = tab.view instanceof PageView;
    const ended = tab.tabEl.classList.contains("term-tab-exited");
    const was = tab.signEl.dataset.sign;
    const is = signOf({ ...programFacts(tab.now.state), finished: this.hasNews(tab), limited: tab.limited, page, ended, runs: !page && !ended });
    setSign(tab.signEl, is === "needs" && this.isAside(tab) ? "later" : is, tab.statusAt > 0);
    if (was !== tab.signEl.dataset.sign && this.opts.pane === "claude") this.ctx.emit("tab-says", undefined);
  }

  /** `old`: read again from what the terminal said before this page was there. */
  private statusChanged(tab: Tab, s: ProgramStatus | null, old = false): void {
    // the first onState comes before `tab` is assigned
    if (!tab) return;
    // A turn begins: what the registry has said was before that. The backend hears of it by itself.
    if (s?.state === "working" && s.state !== tab.status?.state && !old) tab.live = null;
    if (!s) {
      if (tab.view.ptyId !== null) this.doing.delete(tab.view.ptyId);
      tab.live = tab.page = null;
    }
    tab.status = s;
    this.judge(tab, old);
    const cls = tab.tabEl.classList;
    const waits = s?.state === "blocked" || s?.state === "error";
    cls.toggle("term-tab-done", s?.state === "done");
    if (waits) cls.add("term-tab-bell");
    else if (s) cls.remove("term-tab-bell");
    if (this.active === tab && document.hasFocus()) this.seen(tab);
    else this.paint(tab);
    this.showTitle(tab);
    this.call(() => this.opts.onStatus?.(tab.key));
    this.moved();
  }

  private titleChanged(tab: Tab, raw: string): void {
    tab.termTitle = cleanTitle(raw);
    if (tab.titleTimer !== null) return;
    tab.titleTimer = window.setTimeout(() => {
      tab.titleTimer = null;
      if (this.tabs.indexOf(tab) < 0 || !this.showTitle(tab)) return;
      tab.view.renote();
      this.call(() => this.opts.onTitle?.(tab.key));
    }, TITLE_THROTTLE_MS);
  }

  /** What it does, in words. */
  private wordFor(tab: Tab): string {
    if (tab.tabEl.classList.contains("term-tab-exited")) return "ended";
    const { state, beside } = tab.now;
    const said = state === "done" ? "done" : signOf(programFacts(state));
    return beside ? "ready, more in the background" : said === "closed" ? "" : wordOf(said, { since: this.sinceOf(tab) });
  }

  /** The terminal's own title when it has one, else the title the tab was opened with. */
  private showTitle(tab: Tab): boolean {
    const st = tab.status;
    const page = tab.view instanceof PageView ? tab.view.info : null;
    const { title, sub, badge } = page ? pageLabel(page) : programLabel(tab.meta.name || tab.termTitle || tab.meta.title, tab.meta.subtitle, st, tab.tabEl.classList.contains("term-tab-exited"));
    const changed = tab.titleEl.textContent !== title;
    if (changed) {
      tab.titleEl.textContent = title;
      if (tab === this.active) this.moved();
    }
    if (tab.subEl.textContent !== sub) tab.subEl.textContent = sub;
    if (tab.badgeEl.textContent !== badge) tab.badgeEl.textContent = badge;
    const doing = this.wordFor(tab);
    tab.tabEl.title =
      (page ? [title, sub].filter(Boolean).join(" — ") + "\n" + page.url.slice(0, 300) : tab.meta.subtitle ? title + " — " + tab.meta.subtitle : title) + (this.usage.share(tab.key, this.keys()) >= 0.01 ? "\n" + Math.round(this.usage.share(tab.key, this.keys()) * 100) + "% of your time in these tabs" : "") + (doing ? "\n" + doing[0].toUpperCase() + doing.slice(1) + (st?.msg ? ": " + st.msg : "") : "");
    return changed;
  }

  /** `quiet`: a question about it comes next and has the keyboard. `back`: it was in front all along, for the person. */
  private activate(tab: Tab, how: { quiet?: boolean; back?: boolean } = {}): void {
    const by = who();
    const other = this.active !== tab;
    this.hideFixed();
    this.active = tab;
    this.cameUp(tab);
    this.setStop();
    for (const t of this.tabs) {
      const on = t === tab;
      this.markFront(t, on);
      if (!on && t.view instanceof PageView) t.view.hide();
    }
    this.seen(tab);
    this.empty.style.display = "none";
    try {
      tab.tabEl.scrollIntoView({ block: "nearest", inline: "nearest" });
    } catch {
      /* ignore */
    }
    if (other && !how.back && tab.view instanceof TermView) tab.view.cameToFront();
    tab.view.show(by.person && !how.quiet);
    if (!by.person) this.leaveHidden(tab.paneEl);
    if (tab.view instanceof PageView || how.quiet || how.back) this.say(null);
    else if (!by.person && !tab.paneEl.contains(document.activeElement)) this.say("hands", by);
    else if (tab.view.careful) this.say("moment");
    else this.say(null);
    if (tab.view instanceof PageView) {
      const page = tab.view.info;
      this.call(() => this.opts.onActivate?.(null, null));
      this.call(() => this.opts.onPage?.(page));
      return;
    }
    this.call(() => this.opts.onPage?.(null));
    this.call(() => this.opts.onActivate?.(tab.key, { spec: tab.spec, meta: tab.meta }));
    if (by.person && !how.quiet) this.call(() => this.opts.focusPage?.());
  }

  private requestClose(tab: Tab, end = false): Promise<boolean> {
    const taken = end && tab.view.taken;
    if (!tab.view.running && !taken) {
      this.close(tab);
      const { view } = tab;
      if (view instanceof PageView) this.call(() => this.opts.onPageClosed?.(view.info));
      return Promise.resolve(true);
    }
    return this.ask(tab, (taken ? "Another device shows this terminal now.\n\n" : "") + this.opts.confirmText, "Close tab", () => this.close(tab, end)).then(
      () => this.tabs.indexOf(tab) < 0,
    );
  }

  /**
   * Show the tab and ask about it through the app's one confirm path. The terminal is not
   * focused meanwhile: Enter and Escape answer the question and must not reach the program.
   */
  private ask(tab: Tab, text: string, okLabel: string, onYes: () => void): Promise<void> {
    if (this.asking.has(tab)) return Promise.resolve();
    this.asking.add(tab);
    const by = who();
    this.activate(tab, { quiet: true });
    let answer: Promise<boolean>;
    try {
      answer = this.ctx.confirm(text, { okLabel, kind: "warning" });
    } catch {
      answer = Promise.resolve(false);
    }
    return answer
      .catch(() => false)
      .then((ok) => {
        this.asking.delete(tab);
        if (this.tabs.indexOf(tab) < 0) return; // closed meanwhile
        // What comes to the front now is still the work of whoever asked.
        as(by, () => {
          if (ok) onYes();
          else if (this.active === tab) this.take(tab);
        });
      });
  }

  /** `end`: also a program that another device has taken over. */
  private close(tab: Tab, end = false): void {
    const idx = this.tabs.indexOf(tab);
    if (idx < 0) return;
    this.tabs.splice(idx, 1);
    if (tab.view.ptyId !== null) this.doing.delete(tab.view.ptyId);
    const wasRunning = tab.view.running;
    if (tab.titleTimer !== null) clearTimeout(tab.titleTimer);
    try {
      if (tab.view instanceof TermView) tab.view.dispose(end);
      else tab.view.dispose();
    } catch {
      /* ignore */
    }
    tab.tabEl.remove();
    tab.paneEl.remove();
    this.setStop();
    if (wasRunning) {
      this.call(() => this.opts.onPid?.(tab.key, null, tab.spec));
      this.call(() => this.opts.onExit?.(tab.key, null));
    }
    this.call(() => this.opts.onClosed?.(tab.key));
    this.moved();
    if (this.active === tab) {
      this.active = null;
      this.say(null);
      const next = this.tabs[idx] ?? this.tabs[idx - 1] ?? null;
      if (next) this.activate(next);
      else {
        this.call(() => this.opts.onPage?.(null));
        this.call(() => this.opts.onActivate?.(null, null));
      }
    }
    if (tab.view instanceof PageView) this.pagesChanged();
    if (!this.tabs.length && !this.fixedOn) this.empty.style.display = "";
  }
}
