import { mine, onOwn, putOwn } from "../own";
import "./sessions.css";
import { api } from "../api";
import type { Machine, Profile, SessionInfo } from "../api";
import type { AppCtx } from "../ctx";
import { h, relTime, basename, shortPath } from "../dom";
import { openModal, errText } from "./modal";
import { drop, icon, iconText, sign, type Icon, type Sign } from "../ui/icons";
import { openMenu, type MenuFacts, type MenuItem, type MenuLine } from "../ui/menu";
import { sessionSays, wordOf } from "../ui/signs";
import { askedIdeas, newButton, openIdea } from "../idea";
import { keyText } from "../commands";
import { mountWaits, type Waits } from "../waits/index";
import { keyOf, ROOM } from "../waits/pure";
import type { Ask } from "../notch/pure";
import { size, worthShowing } from "../memory/pure";
import { openNewSessionDialog, startLogin } from "./dialogs";
import type { DialogData } from "./dialogs";
import { mountRemotePane } from "../remote/index";
import { claudeCodeUrl } from "../remote/pure";
import { mountDevicesPane } from "../devices/index";
import { openPairDialog } from "../devices/pair";
import { openMove, showBefore } from "../move/index";
import { machineName, placeText } from "../names";
import {
  ARCHIVE_DAYS,
  archiveDaysText,
  accountGroups,
  accountKey,
  archiveWhy,
  byUse,
  handOver,
  limitNow,
  limitText,
  noteLimits,
  oldCombos,
  parseAccountLimits,
  parseArchiveDays,
  cleanName,
  withName,
  resumeCommand,
  sessionKey,
  sessionsSignature,
  farDue,
  inTurn,
  pollDelay,
  sshPromptHint,
  stepTo,
  untilText,
} from "./pure";
import type { AccountLimit, ArchiveWhy } from "./pure";
import { FILE_MANAGER, HERE, Here, IS_MAC } from "../platform";
import { asNow, who } from "../ui/who";
import { listen } from "@tauri-apps/api/event";
import { typedAt } from "../terminal/typed";

type View = "account" | "project" | "recent" | "devices" | "remote" | "archive";

interface MachineState {
  sessions: SessionInfo[] | null;
  error: string | null;
  profiles: Profile[] | null;
  home: string | null;
  notes: string[]; // what the last scan left out, e.g. "personal: 327 older sessions not listed"
  loaded: boolean; // the first scan has come back
  sig: string; // what the list shows for this machine; an equal scan is not redrawn
  inflight: Promise<void> | null; // one scan at a time per machine, so a slow host holds back nobody else
  rerun: boolean;
  profInflight: Promise<void> | null;
  profForceAgain: boolean;
  profAt: number;
  failures: number; // failed scans in a row
  okAt: number; // when it last answered
  lastAt: number;
  nextAt: number; // earliest unattended scan of another machine
  changed: boolean; // something happened on this paired machine since its list came
}

/** `away`: its machine does not answer. */
interface RowSays { sign: Sign; since: number; away?: boolean; beside?: boolean }

/** A session of the list. `also`: more words that a search finds it by. */
export interface Known { s: SessionInfo; title: string; account: string; /** its folder, as it is written for the person */ folder: string; archived: boolean; sign: Sign; also: string }

const LS_VIEW = "tether.ses.view";
const LS_OPEN = "tether.ses.open";
const LS_LIMITS = "tether.ses.limits";
const LS_COMBOS = "tether.ses.combos";
const ARCHIVE_N = 40;
const ARCHIVE_GROUPS: [ArchiveWhy, string][] = [
  ["you", "Archived by you"],
  ["folder", "Folder deleted"],
  ["old", "Inactive"],
  ["program", "Started by programs"],
];
const MAX_ROWS = 400;
const PER_PROJECT = 5;
const PER_ACCOUNT = 8;
/** With the lower part of the sidebar folded there is room for more. */
const PER_ACCOUNT_TALL = 16;
const RECENT_N = 60;
const REFRESH_MS = 15000;
/** What several tabs say of themselves within this time is one redraw. */
const SAID_MS = 400;
const CONNECT_RETRY_MS = [4000, 8000, 15000, 30000];
const PROFILES_MIN_MS = 60000;
/** A paired machine that is opened in the list is asked again when its list is older than this. */
const OPENED_MS = 30_000;
/** What the arrow keys go through in the list. */
const STOPS = ".ses-row, .ses-head, .ses-more, .ses-foot";
const FRESH_MS = 3 * 24 * 3600 * 1000;

function lsGet(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}
function lsSet(key: string, v: string): void {
  try {
    localStorage.setItem(key, v);
  } catch {
    /* ignore */
  }
}

async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    return;
  } catch {
    /* fall through to the legacy path */
  }
  const ta = document.createElement("textarea");
  ta.value = text;
  ta.style.position = "fixed";
  ta.style.opacity = "0";
  document.body.appendChild(ta);
  ta.select();
  const ok = document.execCommand("copy");
  ta.remove();
  if (!ok) throw new Error("clipboard unavailable");
}

/** `showQuestion`: its card under Questions. */
export function mountSessionsPanel(el: HTMLElement, ctx: AppCtx, showQuestion: (a: Ask) => void): { /** The dialog for an empty session. */ newSession(): void; /** Claude's questions, as Questions has them. */ asks(all: Ask[]): void; /** Opens the room of the agents that waits for the person, or null. */ room(open: (() => void) | null): void; /** The lower part of the sidebar is folded, so there is room. */ tall(on: boolean): void; refresh(): Promise<void>; /** Goes on with a session under the account of this name; the person has agreed. */ continueWith(s: SessionInfo, account: string): Promise<void>; /** Those that run on this Mac. */ live(): SessionInfo[]; /** Who needs the person now. */ needs: Waits["now"]; addMachine(): void; /** All that are loaded, as the list calls them. */ all(): Known[]; /** What can be done with one, as its menu has it. */ lines(s: SessionInfo): MenuLine[]; newSessionIn(at: { machine: string; cwd: string }): void; /** What the settings show of accounts and machines. */ data: DialogData } {
  let memory: Record<string, number> = {};
  const memoryOf = (s: SessionInfo) => (s.live && s.machine === "local" ? (memory[s.live.pid] ?? 0) : 0);
  let machines: Machine[] = [];
  const state = new Map<string, MachineState>();
  let topError: string | null = null;
  let machinesLoaded = false;
  let machinesSig = "";
  let machinesInflight: Promise<void> | null = null;
  let machinesRerun = false;
  let spinning = 0;
  const kept = lsGet(LS_VIEW);
  // "project" is what versions before 0.10 kept without being asked
  let view: View = kept === "recent" ? "recent" : kept === "projects" ? "project" : "account";
  let openState: Record<string, boolean> = {};
  try {
    const raw = lsGet(LS_OPEN);
    if (raw) openState = JSON.parse(raw) ?? {};
  } catch {
    openState = {};
  }
  const showAll = new Set<string>();
  let perAccount = PER_ACCOUNT;
  let limits = parseAccountLimits(lsGet(LS_LIMITS));
  let limitEnds = Infinity; // when the first limit the list shows is over
  let archivedShown = 0; // how many the last redraw counted
  let filter = "";
  let activeKey: string | null = null;
  let pressed = false;
  let renderPending = false;
  let renderQueued = false;
  let lastToast = "";
  let stopId = ""; // the row that Tab reaches
  /** The sign each session had when it was last drawn. */
  const signs = new Map<string, Sign>();
  /** Those of all that run, as the last redraw had them. */
  let drawnSigns = "";
  const liveSigns = () => allSessions().map(saysOf).filter((x) => x.sign !== "closed").map((x) => x.sign + (x.beside ? "+" : "")).join();
  /** The words that say more than when a session was used, and what each is by now. */
  let words: [HTMLElement, () => string][] = [];

  // ---------------------------------------------------------------- skeleton
  const search = h("input", { class: "ses-search", type: "search", placeholder: "Search sessions", "aria-label": "Search sessions" });
  for (const a of ["autocomplete", "autocorrect", "autocapitalize"]) search.setAttribute(a, "off");
  search.setAttribute("spellcheck", "false");
  const iconBtn = (of: Icon, title: string, action: string) => {
    const b = h("button", { class: "ses-icon-btn", type: "button", title });
    b.innerHTML = iconText(of);
    b.setAttribute("data-action", action);
    b.setAttribute("aria-label", title);
    return b;
  };
  const findBtn = iconBtn("find", "Search sessions", "search");
  const moreBtn = iconBtn("more", "More of the sidebar: refresh, accounts, machines, messages", "more");
  moreBtn.setAttribute("aria-label", "More of the sidebar");
  moreBtn.setAttribute("aria-haspopup", "menu");
  const findEnd = iconBtn("x", "End the search (Esc)", "search-end");
  const accountsBtn = h("button", { type: "button", title: "Each account's sessions, on all your machines" }, "Accounts");
  const byProjectBtn = h("button", { type: "button", title: "By machine, account and project" }, "Projects");
  const recentBtn = h("button", { type: "button" }, "Recent");
  const devicesBtn = h("button", { type: "button", title: "Your machines and what runs on them" }, "Devices");
  devicesBtn.setAttribute("data-action", "devices");
  const remoteBtn = h("button", { type: "button", title: "Every Remote Control and cloud session of an account, on claude.ai" }, "Remote");
  remoteBtn.setAttribute("data-action", "remote");
  const views: [View, HTMLButtonElement, string][] = [["account", accountsBtn, accountsBtn.title], ["project", byProjectBtn, byProjectBtn.title], ["recent", recentBtn, "The sessions you used last"], ["devices", devicesBtn, devicesBtn.title], ["remote", remoteBtn, remoteBtn.title]];
  const list = h("div", { class: "ses-list", "aria-label": "Sessions" });
  /** The archive: the last line of the list. In the archive the first one leads back. */
  function footLine(archived: number): HTMLElement {
    const back = view === "archive";
    const b = h(
      "div",
      { class: "ses-foot", "data-agent": "free", "data-action": "archive", title: back ? "" : "Sessions you archived, whose folder was deleted, or that were quiet for long" },
      icon(back ? "back" : "closed"),
      h("span", { class: "ses-head-label" }, back ? "Back to sessions" : "Archive"),
      h("span", { class: "ses-head-count" }, back ? "" : String(archived)),
    );
    b.addEventListener("click", () => setView(back ? listView : "archive"));
    line(b, "archive").setAttribute("aria-level", "1");
    return b;
  }
  const toolLine = h("div", { class: "ses-toolbar-row" }, newButton(ctx, keyText("new", IS_MAC)), findBtn, moreBtn, search, findEnd);
  let openRoom: (() => void) | null = null;
  const waits = mountWaits({
    list: () =>
      allSessions().flatMap((s) => {
        if (!s.live) return [];
        const says = rawSays(s);
        if (says.sign !== "needs" && says.sign !== "error") return [];
        const p = profileOf(s.machine, s.configDir);
        return [{ machine: s.machine, id: s.sessionId, title: titleOf(s), error: says.sign === "error", since: s.live.status === "waiting" ? (s.live.statusAt ?? 0) : 0, signedOut: p && !p.loggedIn ? p.name : null }];
      }),
    tabs: () => ctx.asking(),
    known(keys) {
      const want = new Set(keys);
      return allSessions().filter((s) => want.has(keyOf(s.machine, s.sessionId)) && !silent(s.machine)).map((s) => keyOf(s.machine, s.sessionId));
    },
    open(w) {
      if (w.key === ROOM) return openRoom?.();
      // The tab that asks, where there is one; else the session, which gets a tab.
      if (w.tab !== null && ctx.showTab(w.tab)) return;
      const s = allSessions().find((x) => x.machine === w.session?.machine && x.sessionId === w.session.id && x.live) ?? allSessions().find((x) => x.machine === w.session?.machine && x.sessionId === w.session.id);
      if (s) ctx.openSession(s);
      else ctx.toast("This session is not in the list any more.", "hint");
    },
    showQuestion,
    moved(tabs) {
      ctx.emit("tabs-aside", tabs);
      scheduleRender();
    },
    changed: () => ctx.emit("needs-you", undefined),
    below: () => (lines().find((r) => r.tabIndex === 0) ?? lines()[0])?.focus(),
  });
  const root = h(
    "div",
    { class: "ses-root" },
    h(
      "div",
      { class: "ses-toolbar", "data-agent": "free" },
      toolLine,
      h("div", { class: "ses-toggle", role: "group", "aria-label": "View" }, views.map(([, b]) => b)),
    ),
    askedIdeas(ctx),
    waits.el,
    list,
  );

  // ---------------------------------------------------------------- helpers
  const st = (id: string): MachineState => {
    let s = state.get(id);
    if (!s) {
      s = {
        sessions: null, error: null, profiles: null, home: null, notes: [], loaded: false, sig: "",
        inflight: null, rerun: false, profInflight: null, profForceAgain: false, profAt: 0, failures: 0, okAt: 0, lastAt: 0, nextAt: 0, changed: false,
      };
      state.set(id, s);
    }
    return s;
  };
  const allSessions = (): SessionInfo[] => {
    const out: SessionInfo[] = [];
    for (const m of machines) {
      const s = state.get(m.id)?.sessions;
      if (s) for (const x of s) out.push(x);
    }
    return out;
  };
  /** Null for a session that belongs in the lists. The one open in the active tab always does. */
  const archivedWhy = (s: SessionInfo): ArchiveWhy | null => {
    const key = sessionKey(s);
    return key === activeKey ? null : archiveWhy(s, mine().marks.get(key), mine().archiveDays, Date.now());
  };
  const archivedCount = () => allSessions().filter((s) => archivedWhy(s) !== null).length;
  /** Only Tether's own list changes; nothing of Claude's is touched. */
  const mark = (ss: SessionInfo[], to: "archive" | "keep") => {
    const at = Date.now();
    putOwn(ss.map((s) => ({ kind: "mark", key: sessionKey(s), value: { to, at: Math.max(at, s.updatedAt) } })));
    scheduleRender();
  };
  function rename(s: SessionInfo): void {
    const input = h("input", { class: "ses-input", type: "text", maxlength: "80", spellcheck: "false", "aria-label": "Name" });
    input.value = titleOf(s);
    input.placeholder = s.ownTitle ?? s.title;
    const m = openModal({ title: "Rename session", width: 440, agent: "ask" });
    const cancel = h("button", { class: "ses-btn", type: "button" }, "Cancel");
    cancel.addEventListener("click", () => m.close());
    const form = h("form", { class: "idea-form" }, input, h("div", { class: "ses-hint" }, "The name is Tether's own. Empty brings Claude's name back."), h("div", { class: "ses-modal-footer" }, cancel, h("button", { class: "ses-btn ses-primary", type: "submit" }, "Rename")));
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      const name = cleanName(input.value);
      putOwn([{ kind: "name", key: s.sessionId, value: name && name !== (s.ownTitle ?? s.title) ? name : null }]);
      nameAll();
      m.close();
      scheduleRender();
    });
    m.body.appendChild(form);
    m.footer.remove();
    input.focus();
    input.select();
  }
  /** The person's names, on what is listed now. */
  const nameAll = () => {
    for (const ms of state.values()) if (ms.sessions) ms.sessions = ms.sessions.map((s) => withName(s, mine().names.get(s.sessionId)));
    ctx.nameTabs(allSessions());
  };
  const profileOf = (machine: string, configDir: string): Profile | null =>
    state.get(machine)?.profiles?.find((p) => p.configDir === configDir) ?? null;
  const accountName = (machine: string, configDir: string): string => profileOf(machine, configDir)?.name ?? basename(configDir);
  /** The account's own limit, when Tether has seen one. */
  const accountLimit = (machine: string, configDir: string): AccountLimit | null => {
    const a = limits[accountKey(machine, configDir)];
    if (!a || Date.now() >= a.resetsAt) return null;
    limitEnds = Math.min(limitEnds, a.resetsAt);
    return a;
  };
  const isOpen = (key: string, dflt: boolean) => (key in openState ? openState[key] : dflt);
  const machineCollapsed = (m: Machine) => machines.length > 1 && !isOpen("m:" + m.id, true);
  const setOpen = (key: string, v: boolean) => {
    openState[key] = v;
    const keys = Object.keys(openState);
    if (keys.length > 2000) for (const k of keys.slice(0, keys.length - 1500)) delete openState[k];
    lsSet(LS_OPEN, JSON.stringify(openState));
  };
  /** Everything that a search finds a session by. */
  const wordsOf = (s: SessionInfo): string => {
    const p = profileOf(s.machine, s.configDir);
    return [s.title, s.ownTitle, s.cwd, s.lastPrompt, s.profileName, p?.name, p?.email, p?.org, s.gitBranch, s.sessionId, s.machine].filter(Boolean).join("\n");
  };
  const matches = (s: SessionInfo, q: string): boolean => {
    if (!q) return true;
    const hay = wordsOf(s).toLowerCase();
    return q.split(/\s+/).every((w) => hay.includes(w));
  };
  const titleOf = (s: SessionInfo) => (s.title || s.lastPrompt || "").trim() || "Session " + s.sessionId.slice(0, 8);
  /** What the menu of a session begins with. */
  const about = (s: SessionInfo): MenuFacts["facts"] => {
    const out: MenuFacts["facts"] = [];
    const add = (name: string, text: string | null | undefined, more = {}) => text && out.push({ name, text, ...more });
    const also = (s.reachableFrom ?? []).filter((d) => d !== s.configDir).map((d) => accountName(s.machine, d));
    add("Account", (s.profileName || accountName(s.machine, s.configDir)) + (also.length ? ", also reachable from " + also.join(", ") : ""));
    add("Machine", s.machine === "local" ? Here : machineName(s.machine));
    add("Folder", shortPath(s.cwd, state.get(s.machine)?.home) + (s.cwdMissing ? " (it is gone)" : ""));
    add("Branch", s.gitBranch);
    const lim = limitNow(s, Date.now());
    add("Limit", lim && "Stopped at the " + limitText(lim, Date.now()));
    add("Memory", memoryOf(s) > 0 ? size(memoryOf(s)) + ", with everything it started" : null);
    const why = archivedWhy(s);
    add("Archived", why && (why === "you" ? "by you" : why === "folder" ? "its folder was deleted" : why === "program" ? "a program started it" : "no activity for " + mine().archiveDays + " days"));
    add("Last prompt", s.lastPrompt && (s.lastPrompt.length > 400 ? s.lastPrompt.slice(0, 400) + "…" : s.lastPrompt), { private: true });
    add("Session", s.sessionId);
    return out;
  };

  // ---------------------------------------------------------------- actions
  const dialogData: DialogData = {
    machines: () => machines,
    profiles: (m) => state.get(m)?.profiles ?? null,
    sessions: allSessions,
    refresh: () => refreshAll(true),
  };

  const remote = mountRemotePane(ctx, {
    machines: () => machines,
    profiles: (m) => state.get(m)?.profiles ?? null,
    addMachine: () => ctx.settings("machines"),
    sessions: allSessions,
    title: titleOf,
    menu: sessionMenu,
  });
  const addMachine = () => openPairDialog(ctx, () => void refreshAll(true));
  const devices = mountDevicesPane(ctx, {
    machines: () => machines,
    sessions: (m) => state.get(m)?.sessions ?? [],
    newSession: (machine, cwd) => openNewSessionDialog(ctx, dialogData, { machine, cwd }),
    addMachine,
  });
  /** The field takes the place of the line of New. What was typed in the list is its first letter. */
  function startSearch(first: string): void {
    toolLine.classList.add("is-search");
    if (first.trim()) {
      search.value += first;
      search.dispatchEvent(new Event("input"));
    }
    // The person types somewhere else when a session opens it.
    if (who().person) search.focus();
  }
  function endSearch(): void {
    const had = toolLine.contains(document.activeElement);
    toolLine.classList.remove("is-search");
    if (search.value) {
      search.value = "";
      delete search.dataset.filledBy;
      search.dispatchEvent(new Event("input"));
    }
    if (had) findBtn.focus();
  }
  let listView: View = view; // where "back from Remote" goes
  const setView = (v: View) => {
    if (v === view) return;
    if (view === "remote") remote.leave();
    if (view === "devices") devices.leave();
    view = v;
    if (v !== "remote" && v !== "archive" && v !== "devices") {
      listView = v;
      lsSet(LS_VIEW, v === "project" ? "projects" : v); // Remote and the archive are not remembered: a start never loads claude.ai by itself
    }
    list.scrollTop = 0;
    render();
    if (v === "remote") remote.enter();
    if (v === "devices") devices.enter();
  };

  /** A session's claude.ai page: in its account's Remote view when that is signed in, else the browser. */
  function openOnClaude(s: SessionInfo, bridgeSessionId: string): void {
    const account = remote.accountFor(s);
    if (account) {
      remote.open(account, bridgeSessionId);
      return;
    }
    import("@tauri-apps/plugin-opener")
      .then((m) => m.openUrl(claudeCodeUrl(bridgeSessionId)))
      .then(
        () => ctx.toast("Opened in the browser. Sign in under Remote to see it here."),
        (e) => ctx.toast("Could not open claude.ai: " + errText(e), "error"),
      );
  }

  /** An artifact is private to accounts, and nothing tells which: asked once, then remembered. */
  async function openArtifact(url: string): Promise<void> {
    const LS = "tether.artifact.account";
    let known: Record<string, string> = {};
    try {
      known = JSON.parse(localStorage.getItem(LS) ?? "{}") as Record<string, string>;
    } catch {
      /* ask again */
    }
    const all = remote.signedIn();
    let account = all.find((p) => p.configDir === known[url]) ?? null;
    if (!account && all.length === 1) account = all[0];
    if (!account && all.length > 1) {
      const pick = await ctx.choose("Which account can see this dashboard? Tether remembers it.", {
        title: "Open the dashboard",
        choices: all.map((p) => ({ id: p.configDir, label: p.name })),
      });
      account = all.find((p) => p.configDir === pick) ?? null;
      if (!account) return;
      localStorage.setItem(LS, JSON.stringify({ ...known, [url]: account.configDir }));
    }
    if (account) {
      remote.openPage(account, url);
      return;
    }
    await (await import("@tauri-apps/plugin-opener")).openUrl(url);
    ctx.toast("Opened in the browser. Sign in under Remote to see it here.");
  }

  /**
   * Continue a session under another account. Two processes must never write
   * one transcript, so a session that runs outside the active tab stops here;
   * the active tab's own process is closed by openSession before the new one starts.
   * Resolves with why it did not, or null. `agreed`: the person has said yes to it already.
   */
  async function continueWith(s: SessionInfo, target: Profile, agreed = false): Promise<string | null> {
    const no = (why: string, kind: "hint" | "error" = "error") => {
      ctx.toast(why, kind);
      return why;
    };
    try {
      const go = asNow();
      const runs = !!s.live && sessionKey(s) !== activeKey;
      const ok = agreed || (await ctx.confirm(
        `Continue this session with ${target.name}?\n\n` +
          `The whole conversation becomes part of that account's history. Remote control has to be started again, ` +
          `and per-session permissions and rewind of earlier edits do not carry over.` +
          (runs ? " It is running now, and ends first." : ""),
        { title: "Continue with " + target.name, okLabel: "Continue", cancelLabel: "Cancel" },
      ));
      if (!ok) return "The person said no.";
      // the login state as it is now, not as it was cached
      const ps = await api.listProfiles(s.machine, true);
      const ms = state.get(s.machine);
      if (ms) {
        ms.profiles = ps;
        scheduleRender();
      }
      const t = ps.find((p) => p.configDir === target.configDir);
      if (!t) {
        return no(`The account ${target.name} is no longer listed.`);
      }
      if (!t.loggedIn) {
        const why = no(`${t.name} is not logged in. Log in in the tab that opens, then choose "Continue with ${t.name}" again.`, "hint");
        await go(() => startLogin(ctx, s.machine, t.name, t.envConfigDir));
        return why;
      }
      // The link is a no-op when the account's folder already resolves to the same file.
      const was = s;
      const path = await handOver(() => api.switchAccount(was.machine, was.transcriptPath, t.configDir), runs ? () => ctx.endSession(was, true) : null);
      if (path === null) return "It is still running.";
      if (runs) s = { ...s, live: null };
      // A local live pid tells openSession whether the process is the tab it closes or a
      // second writer elsewhere. Over ssh the pid cannot be matched to a tab, and the
      // check above already allows only the active tab's own process.
      const live = s.machine === "local" ? s.live : null;
      go(() => ctx.openSession({ ...s, configDir: t.configDir, envConfigDir: t.envConfigDir, profileName: t.name, transcriptPath: path || s.transcriptPath, live }));
      void refreshAll(false, s.machine);
      return null;
    } catch (e) {
      return no(`Could not continue with ${target.name}: ${errText(e)}`);
    }
  }

  /** Until 0.16.0 this page kept them and acted on them. Now the machine does; they go there once. */
  async function handOverCombos(): Promise<void> {
    const raw = lsGet(LS_COMBOS);
    if (raw === null) return;
    const sets = oldCombos(raw);
    if (sets.length && !(await api.switchSets("local")).length) await api.setSwitchSets("local", sets);
    localStorage.removeItem(LS_COMBOS);
  }

  const othersOf = (s: SessionInfo): Profile[] => (state.get(s.machine)?.profiles ?? []).filter((p) => p.configDir !== s.configDir);
  const continueItem = (s: SessionInfo, p: Profile): MenuItem => {
    const l = accountLimit(s.machine, p.configDir);
    return {
      label: "Continue with " + p.name + (!p.loggedIn ? " (not logged in)" : l ? " (" + limitText(l, Date.now()) + ")" : ""),
      disabled: !s.transcriptPath, // nothing written yet, so nothing to continue
      action: () => void continueWith(s, p),
    };
  };
  /** From a session's limit: straight on when only one account can take it, else a choice. */
  function continueElsewhere(s: SessionInfo, x: number, y: number): void {
    const others = othersOf(s);
    const free = others.filter((p) => p.loggedIn && !accountLimit(s.machine, p.configDir));
    if (free.length === 1) void continueWith(s, free[0]);
    else openMenu(x, y, others.map((p) => continueItem(s, p)), "ask");
  }

  /** Open an interactive ssh tab, where ssh can ask its questions; the scans then reuse that connection. */
  function connect(m: Machine): void {
    try {
      ctx.openShell(m.id, "~");
    } catch (e) {
      ctx.toast("Could not open a terminal on " + (m.label || m.id) + ": " + errText(e), "error");
      return;
    }
    let n = 0;
    const again = (): void => {
      if (n >= CONNECT_RETRY_MS.length) return;
      window.setTimeout(() => {
        const ms = state.get(m.id);
        if (!ms || !ms.error) return;
        void loadProfiles(m, false);
        void loadSessions(m).then(again);
      }, CONNECT_RETRY_MS[n++]);
    };
    again();
  }

  async function moveTo(s: SessionInfo): Promise<void> {
    const go = asNow();
    const dir = await ctx.pickPath("folder", { title: "Move the session to" });
    if (dir && dir !== s.cwd) await go(() => ctx.moveSession(s, dir));
  }

  /** To another machine. One that runs has to end first, so that nothing is written while it travels. */
  async function moveAway(s: SessionInfo, to: Machine): Promise<void> {
    if (s.live && !(await ctx.endSession(s))) return;
    await openMove(ctx, { ...s, live: null }, to, () => mark([s], "archive"));
  }

  function sessionMenu(s: SessionInfo, x: number, y: number): void {
    openMenu(x, y, sessionLines(s), "ask");
  }
  function sessionLines(s: SessionInfo): MenuLine[] {
    const kindOf = (id: string) => machines.find((m) => m.id === id)?.kind;
    const noFolder = !s.cwd ? "it has none" : s.cwdMissing ? "it is gone" : null;
    const unwritten = s.transcriptPath ? null : "nothing is written yet";
    /** One that cannot be used now says why. */
    const item = (label: string, not: string | null | false, action: () => void, more: Partial<MenuItem> = {}): MenuItem => ({ label: label + (not ? ` (${not})` : ""), disabled: !!not, action, ...more });
    const copy = (what: string, text: string) =>
      copyText(text).then(
        () => ctx.toast(what + " copied"),
        (e) => ctx.toast("Could not copy: " + errText(e), "error"),
      );
    const others = othersOf(s);
    const away = machines.filter((m) => m.id !== s.machine && m.kind !== "ssh" && kindOf(s.machine) !== "ssh");
    const items: MenuLine[] = [
      { facts: about(s) },
      { heading: "This session" },
      { label: "Open", action: () => ctx.openSession(s), agent: s.live ? undefined : "each" },
      item("Show as page", kindOf(s.machine) === "ssh" && "not over ssh", () => void ctx.showPage(s), { agent: s.live ? undefined : "each" }),
      { label: "Rename...", action: () => rename(s) },
      ...(s.live ? [{ label: "End session...", action: () => void ctx.endSession(s) }] : []),
      archivedWhy(s) ? { label: "Move out of the archive", action: () => mark([s], "keep") } : item("Archive", s.live && "it is running", () => mark([s], "archive")),
      { heading: "Its folder" },
      item("Open folder in Files", noFolder, () => ctx.setWorkspace({ machine: s.machine, root: s.cwd })),
      item("Terminal in folder", noFolder, () => ctx.openShell(s.machine, s.cwd)),
      { label: "New session in this folder", action: () => openNewSessionDialog(ctx, dialogData, { machine: s.machine, configDir: s.configDir, cwd: s.cwd }) },
      item("Move to another folder...", s.machine !== "local" ? "only on " + HERE : unwritten, () => void moveTo(s)),
      item("Files from before the move", noFolder ?? (kindOf(s.machine) === "ssh" && "not over ssh"), () => void showBefore(ctx, s).catch((e: unknown) => ctx.toast("Could not get them: " + errText(e), "error"))),
      ...(others.length + away.length ? [{ heading: "Go on with" }] : []),
      ...others.map((p) => continueItem(s, p)),
      ...away.map((m) =>
        item("Move to " + (m.label || m.id) + "..." + (s.live ? " (ends it here first)" : ""), noFolder === "it has none" ? "it has no folder" : unwritten, () => void moveAway(s, m).catch((e: unknown) => ctx.toast("Could not start: " + errText(e), "error"))),
      ),
      { heading: "Copy" },
      { label: "Copy session id", action: () => void copy("Session id", s.sessionId) },
      { label: "Copy resume command", action: () => void copy("Resume command" + (s.machine === "local" ? "" : " for " + machineName(s.machine)), resumeCommand(s)) },
    ];
    if (s.machine === "local") {
      items.push(
        item(
          "Show transcript in " + FILE_MANAGER,
          unwritten,
          () => {
            import("@tauri-apps/plugin-opener")
              .then((m) => m.revealItemInDir(s.transcriptPath))
              .catch((e) => ctx.toast("Could not show the transcript: " + errText(e), "error"));
          },
          { separatorBefore: true },
        ),
      );
    }
    return items;
  }

  // ---------------------------------------------------------------- rendering

  /** A line of the list that the keyboard reaches. `id` finds it again after a redraw. */
  function line(el: HTMLElement, id: string): HTMLElement {
    el.tabIndex = -1;
    el.setAttribute("role", "treeitem");
    el.dataset.line = id;
    el.setAttribute("aria-level", String(level + 1));
    return el;
  }
  const lines = () => Array.from(list.querySelectorAll<HTMLElement>(STOPS)).filter((r) => r.dataset.line);
  /** One line only is a stop for Tab; the arrow keys go on from there. */
  function setStop(): void {
    const all = lines();
    const stop = all.find((r) => r.dataset.line === stopId) ?? all.find((r) => r.classList.contains("ses-active")) ?? all[0];
    for (const r of all) if (r.tabIndex !== (r === stop ? 0 : -1)) r.tabIndex = r === stop ? 0 : -1;
  }
  /** The line that a row stands under. */
  const headOf = (all: HTMLElement[], i: number): HTMLElement | undefined => {
    const level = Number(all[i].getAttribute("aria-level"));
    return all.slice(0, i).reverse().find((r) => Number(r.getAttribute("aria-level")) < level);
  };
  const menuOf = (at: HTMLElement) => {
    const r = at.getBoundingClientRect();
    at.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.left + 24, clientY: r.bottom }));
  };
  function onListKey(e: KeyboardEvent): void {
    const at = e.target;
    // a button in a line has keys of its own
    if (!(at instanceof HTMLElement) || !at.dataset.line || e.metaKey || e.ctrlKey || e.altKey || e.isComposing) return;
    const all = lines();
    const i = all.indexOf(at);
    const to = stepTo(all.length, i, e.key);
    const open = at.getAttribute("aria-expanded");
    if (e.key === "ArrowUp" && i === 0 && waits.fromBelow()) {
      /* it is in the queue above */
    } else if (to !== null) all[to].focus();
    else if (e.key === "Enter" || e.key === " " || (e.key === "ArrowRight" && open === "false") || (e.key === "ArrowLeft" && open === "true")) at.click();
    else if (e.key === "ArrowLeft") headOf(all, i)?.focus();
    else if (e.key === "ArrowRight" && open === "true") all[i + 1]?.focus();
    else if ((e.key === "ArrowRight" && at.matches(".ses-row")) || (e.shiftKey && e.key === "F10")) menuOf(at);
    else if (e.key.length === 1) startSearch(e.key);
    else return;
    e.preventDefault();
  }

  /** `under`: the header above it, so that the row does not say it again. */
  function sessionRow(s: SessionInfo, under: "project" | "account" | null): HTMLElement {
    const key = sessionKey(s);
    const said = saysOf(s);
    const signEl = sign(said.sign);
    if (said.sign === "later") signEl.title = "Put aside with Later";
    const was = signs.get(key);
    if (said.sign === "needs" && was !== undefined && was !== "needs") drop(signEl);
    signs.set(key, said.sign);
    const archived = archivedWhy(s) !== null;
    const cls = "ses-row" + (under === null ? " ses-flat" : under === "account" ? " ses-under" : "") + (s.cwdMissing ? " ses-missing" : "") + (archived ? " ses-archived" : "") + (said.sign === "needs" ? " is-asking" : "");
    const row = h("div", { class: cls, "data-agent": s.live ? "free" : "each" }, signEl, h("span", { class: "ses-title" }, titleOf(s)));
    if (under === "account") row.appendChild(h("span", { class: "ses-row-sub" }, placeText(s)));
    // the flat list has no account header, so the row names the account itself
    else if (under === null) {
      const where = (machines.length > 1 && s.machine !== "local" ? machineName(s.machine) + ": " : "") + (basename(s.cwd) || s.cwd);
      row.appendChild(h("span", { class: "ses-row-sub" }, where + " · " + (s.profileName || accountName(s.machine, s.configDir))));
    }
    const lim = limitNow(s, Date.now());
    if (lim) {
      if (lim.resetsAt !== null) limitEnds = Math.min(limitEnds, lim.resetsAt);
      const can = othersOf(s).length > 0;
      const text = lim.resetsAt === null ? "limit" : "until " + untilText(lim.resetsAt, Date.now());
      const title = limitText(lim, Date.now()) + (can ? "\nClick to continue with another account" : "");
      const b = h("button", { class: "ses-badge ses-badge-warn ses-limit", type: "button", title }, text);
      b.setAttribute("data-action", "limit");
      b.dataset.agent = "ask";
      b.tabIndex = -1; // the menu of the row has all of its buttons
      b.disabled = !can;
      b.addEventListener("click", (e) => {
        e.stopPropagation(); // the row opens the session
        continueElsewhere(s, e.clientX, e.clientY);
      });
      row.appendChild(b);
    }
    if (worthShowing(memoryOf(s))) row.appendChild(h("span", { class: "ses-badge ses-mem" }, size(memoryOf(s))));
    // at a limit the button beside it says until when
    if (said.sign !== "limit") row.appendChild(wordEl(said, s.updatedAt));
    acts.set(row, () => rowButtons(s, archived));
    row.setAttribute("data-key", key);
    line(row, "s:" + key);
    row.setAttribute("data-session-id", s.sessionId);
    if (key === activeKey) front(row, true);
    row.addEventListener("click", () => {
      try {
        ctx.openSession(s);
      } catch (e) {
        ctx.toast("Could not open the session: " + errText(e), "error");
      }
    });
    row.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      sessionMenu(s, e.clientX, e.clientY);
    });
    return row;
  }

  function front(row: HTMLElement, on: boolean): void {
    row.classList.toggle("ses-active", on);
    if (on) row.setAttribute("aria-selected", "true");
    else row.removeAttribute("aria-selected");
  }

  /** The buttons of a row, only once the pointer or the keyboard is on it: hundreds that nobody sees would cost each redraw. */
  function rowButtons(s: SessionInfo, archived: boolean): HTMLElement[] {
    const button = (of: Icon, title: string, action: string, agent: string, run: () => void) => {
      const b = iconBtn(of, title, action);
      b.classList.add("ses-row-act");
      b.dataset.agent = agent;
      b.tabIndex = -1;
      b.addEventListener("click", (e) => {
        e.stopPropagation(); // the row opens the session
        run();
      });
      return b;
    };
    const more = button("more", "Actions", "row-menu", "free", () => {
      const r = more.getBoundingClientRect();
      sessionMenu(s, r.left, r.bottom + 2);
    });
    if (s.live) {
      const b = button("x", "End session", "end-row", "each", () => void ctx.endSession(s));
      b.classList.add("ses-row-end");
      return [b, more];
    }
    if (sessionKey(s) === activeKey) return [more];
    return [button(archived ? "unarchive" : "archive", archived ? "Move out of the archive" : "Archive", archived ? "unarchive" : "archive-row", "ask", () => mark([s], archived ? "keep" : "archive")), more];
  }
  const acts = new WeakMap<Element, () => HTMLElement[]>();
  /** The line under the pointer. A redraw puts another element there. */
  let pointed = "";
  function giveButton(row: HTMLElement | null | undefined): void {
    const all = row && acts.get(row)?.();
    if (!all) return;
    acts.delete(row);
    row.append(...all);
  }
  list.addEventListener("mouseover", (e) => {
    const row = (e.target as Element).closest<HTMLElement>(".ses-row");
    pointed = row?.dataset.line ?? "";
    giveButton(row);
  });
  list.addEventListener("mouseleave", () => (pointed = ""));

  /** What a row says of its session now. A machine that has been silent for longer than its usual round is not taken at its last word. */
  function saysOf(s: SessionInfo): RowSays {
    const says = rawSays(s);
    return says.sign === "needs" && waits.aside(keyOf(s.machine, s.sessionId)) ? { ...says, sign: "later" } : says;
  }
  function rawSays(s: SessionInfo): RowSays {
    const tab = ctx.tabSays(s); // one that has just started is not in the registry yet
    if (s.live && !tab && silent(s.machine)) return { sign: "closed", since: 0, away: true };
    return sessionSays(s.live, tab, limitNow(s, Date.now()) !== null);
  }
  const silent = (machine: string): boolean => {
    const m = machines.find((x) => x.id === machine);
    const ms = state.get(machine);
    return !!m && !!ms?.error && m.kind !== "local" && Date.now() - ms.okAt > (m.kind === "peer" ? REFRESH_MS : pollDelay(m.kind, 0));
  };
  const wordFor = (said: RowSays, used: number) => (said.away ? "not reachable" : wordOf(said.sign, { since: said.since, used, beside: said.beside }));
  /** The word of a row; updateTimes() keeps its time true. */
  function wordEl(said: RowSays, used: number): HTMLElement {
    if (said.sign === "closed" && !said.away) return timeEl("ses-time", used, "");
    const el = h("span", { class: "ses-time" }, wordFor(said, used));
    words.push([el, () => wordFor(said, used)]);
    return el;
  }

  /** A relative time that updateTimes() can advance in place, without a redraw of the list. */
  function timeEl(cls: string, at: number, prefix: string): HTMLElement {
    const el = h("span", { class: cls }, prefix + relTime(at));
    el.setAttribute("data-t", String(at));
    if (prefix) el.setAttribute("data-pre", prefix);
    return el;
  }
  function updateTimes(): void {
    waits.times();
    list.querySelectorAll<HTMLElement>("[data-t]").forEach((el) => {
      const text = (el.getAttribute("data-pre") ?? "") + relTime(Number(el.getAttribute("data-t")));
      const node = el.firstChild;
      if (node && node.nodeValue !== text) node.nodeValue = text;
    });
    for (const [el, word] of words) {
      const text = word();
      if (el.textContent !== text) el.textContent = text;
    }
  }

  /** How deep the heading above the next rows stands; the rows are one deeper. */
  let level = 0;
  function header(cls: string, key: string, open: boolean, parts: (Node | string | null)[], title?: string, onToggle?: (open: boolean) => void): HTMLElement {
    const head = h("div", { class: "ses-head " + cls, "data-agent": "free" }, icon(open ? "open" : "closed"), ...parts);
    level = cls === "ses-machine" ? 1 : cls.startsWith("ses-project") ? 3 : 2;
    if (machines.length < 2 || view !== "project") level = Math.max(1, level - 1);
    line(head, key).setAttribute("aria-expanded", String(open));
    head.setAttribute("aria-level", String(level));
    if (title) head.title = title;
    head.addEventListener("click", () => {
      // a search forces every group open; a click then must not store a collapse that only shows later
      if (filter.trim() !== "") return;
      setOpen(key, !open);
      onToggle?.(!open);
      render();
    });
    return head;
  }

  function machineError(m: Machine, error: string, withLabel: boolean): HTMLElement {
    const hint = m.kind === "ssh" ? sshPromptHint(error) : null;
    const row = h("div", { class: "ses-error", title: error }, h("span", { class: "ses-error-text" }, (withLabel ? (m.label || m.id) + ": " : "") + (hint ?? error)));
    if (m.kind === "ssh") {
      const btn = h("button", { class: "ses-btn ses-small", type: "button", title: "Open a terminal on this machine" }, "Connect");
      btn.setAttribute("data-action", "connect");
      btn.addEventListener("click", () => connect(m));
      row.appendChild(btn);
    }
    return row;
  }
  /** What the menu of an account begins with. */
  const accountFacts = (p: Profile | null | undefined, lim: AccountLimit | null, where: string[]): MenuFacts["facts"] =>
    ([["Address", p?.email], ["Organisation", p?.org], ["Plan", p?.plan], ["Signed in", p && !p.loggedIn && "no"], ["Limit", lim && limitText(lim, Date.now())], ["Folder", where.join("\n")]] as const).flatMap(([name, text]) => (text ? [{ name, text }] : []));
  /** How many run, with the sign that matters most among them; in the warn colour when one waits for the person. */
  function liveMark(ss: SessionInfo[], withCount: boolean): HTMLElement | null {
    const liveN = ss.filter((s) => s.live).length;
    if (!liveN) return null;
    const all = ss.filter((s) => s.live).map((s) => saysOf(s).sign);
    const waitN = all.filter((x) => x === "needs").length; // not those put aside
    const title = liveN + " running" + (waitN ? ", " + waitN + " waiting for you" : "");
    return h("span", { class: "ses-live-n" + (waitN ? " ses-wait-n" : ""), title }, sign(waitN ? "needs" : all.includes("work") ? "work" : "ready"), withCount ? String(liveN) : null);
  }

  /** An empty list says what could be done. The words of a search that finds nothing are kept as they were typed. */
  function nothing(q: string): HTMLElement {
    const words = filter.trim();
    const b = h("button", { class: "ses-btn ses-small", type: "button", "data-agent": "free" }, q ? "New with these words" : "New");
    b.addEventListener("click", () => void openIdea(ctx, q ? { text: words, by: search.dataset.filledBy ?? null } : undefined).catch((e: unknown) => ctx.toast("Could not start: " + errText(e), "error")));
    return h("div", { class: "ses-empty" }, h("span", null, q ? "No sessions match." : "No sessions yet."), b);
  }

  const groupsOf = (listed: (s: SessionInfo) => boolean) =>
    accountGroups(machines.map((m) => ({ id: m.id, profiles: st(m.id).profiles, sessions: (st(m.id).sessions ?? []).filter(listed) })));

  /** Each account with its sessions, wherever they are. */
  function renderAccounts(frag: DocumentFragment, listed: (s: SessionInfo) => boolean, q: string): void {
    for (const m of machines) {
      const ms = st(m.id);
      if (ms.error) frag.appendChild(machineError(m, ms.error, machines.length > 1));
    }
    const now = Date.now();
    const groups = groupsOf(listed).filter((g) => !q || g.sessions.length > 0);
    for (const g of groups) {
      const p = g.places[0];
      const first = g.sessions[0];
      const name = p?.name ?? first.profileName ?? basename(first.configDir);
      const key = "acc:" + g.key;
      const open = q !== "" || isOpen(key, true);
      const lims = g.places.map((x) => accountLimit(x.machine, x.configDir)).filter((l): l is AccountLimit => l !== null);
      const lim = lims.sort((a, b) => b.resetsAt - a.resetsAt)[0] ?? null;
      const where = g.places.map((x) => (x.machine === "local" ? Here : machineName(x.machine)) + ": " + x.configDir);
      const head = header(
        "ses-account",
        key,
        open,
        [
          h("span", { class: "ses-head-label" }, name),
          lim ? h("span", { class: "ses-badge ses-badge-warn", title: limitText(lim, now) }, "until " + untilText(lim.resetsAt, now)) : null,
          p && !p.loggedIn ? h("span", { class: "ses-head-sub" }, "not logged in") : null,
          open ? null : liveMark(g.sessions, true),
          h("span", { class: "ses-head-count" }, String(g.sessions.length)),
        ],
      );
      head.addEventListener("contextmenu", (e) => {
        e.preventDefault();
        openMenu(e.clientX, e.clientY, [
          { facts: accountFacts(p, lim, where) },
          ...g.places.map((x) => ({
            label: "New session" + (g.places.length > 1 || x.machine !== "local" ? " on " + (x.machine === "local" ? "this computer" : machineName(x.machine)) : " with this account"),
            action: () => openNewSessionDialog(ctx, dialogData, { machine: x.machine, configDir: x.configDir }),
          })),
          ...(p ? [{ label: "Log in", action: () => void startLogin(ctx, p.machine, name, p.envConfigDir) }] : []),
          { label: "Accounts & machines...", separatorBefore: true, action: () => ctx.settings("accounts") },
        ]);
      });
      frag.appendChild(head);
      if (!open) continue;
      const ss = g.sessions.slice().sort(byUse);
      const all = q !== "" || showAll.has(key);
      let n = Math.min(all ? MAX_ROWS : perAccount, ss.length);
      // what runs, and the session that is open, are never behind "Show more"
      if (!all) ss.forEach((s, i) => (s.live || sessionKey(s) === activeKey) && i >= n && (n = i + 1));
      for (const s of ss.slice(0, n)) frag.appendChild(sessionRow(s, "account"));
      const rest = ss.length - n;
      if (all && rest > 0) frag.appendChild(h("div", { class: "ses-note" }, `${rest} older sessions not shown. Search to find them.`));
      else if (rest > 0 || (!q && all && ss.length > perAccount)) {
        const more = line(h("div", { class: "ses-more ses-under" }, rest > 0 ? `Show ${rest} more` : "Show fewer"), "more:" + key);
        more.addEventListener("click", () => {
          if (rest > 0) showAll.add(key);
          else showAll.delete(key);
          render();
        });
        frag.appendChild(more);
      }
    }
    const loading = !machinesLoaded || machines.some((m) => !st(m.id).loaded);
    if (loading && !topError) frag.appendChild(h("div", { class: "ses-note" }, "Loading sessions..."));
    else if (!groups.length) frag.appendChild(nothing(q));
    for (const m of machines) for (const n of st(m.id).notes) frag.appendChild(h("div", { class: "ses-note" }, (machines.length > 1 ? (m.label || m.id) + ": " : "") + n));
  }

  /** Every archived session, grouped by why it is there. */
  function renderArchive(frag: DocumentFragment, archived: SessionInfo[], q: string): void {
    const days = h("select", { class: "ses-select" });
    for (const d of ARCHIVE_DAYS) {
      const o = h("option", null, archiveDaysText(d));
      o.value = String(d);
      days.appendChild(o);
    }
    days.value = String(mine().archiveDays);
    days.setAttribute("aria-label", "Archive inactive sessions");
    days.addEventListener("change", () => {
      pressed = false; // the native menu may have swallowed the release
      putOwn([{ kind: "choice", key: "archiveDays", value: parseArchiveDays(days.value) }]);
      scheduleRender();
    });
    frag.appendChild(h("div", { class: "ses-arch-set" }, h("span", null, "Archive inactive"), days));
    let any = false;
    for (const [why, label] of ARCHIVE_GROUPS) {
      const ss = archived.filter((s) => archivedWhy(s) === why && matches(s, q)).sort((a, b) => b.updatedAt - a.updatedAt);
      if (!ss.length) continue;
      any = true;
      const key = "r:" + why;
      const open = q !== "" || isOpen(key, true);
      frag.appendChild(header("ses-account", key, open, [h("span", { class: "ses-head-label" }, label), h("span", { class: "ses-head-count" }, String(ss.length))]));
      if (!open) continue;
      const n = showAll.has(key) ? MAX_ROWS : ARCHIVE_N;
      for (const s of ss.slice(0, n)) frag.appendChild(sessionRow(s, null));
      if (ss.length <= n) continue;
      if (n === MAX_ROWS) {
        frag.appendChild(h("div", { class: "ses-note" }, `${ss.length - n} older sessions not shown. Search to find them.`));
        continue;
      }
      const more = line(h("div", { class: "ses-more" }, `Show ${Math.min(MAX_ROWS, ss.length) - n} more`), "more:" + key);
      more.addEventListener("click", () => {
        showAll.add(key);
        render();
      });
      frag.appendChild(more);
    }
    if (!any) frag.appendChild(h("div", { class: "ses-empty" }, q ? "No archived sessions match." : "The archive is empty."));
  }

  function render(): void {
    renderQueued = false;
    if (pressed) {
      renderPending = true;
      return;
    }
    renderPending = false;
    for (const [v, b] of views) {
      b.classList.toggle("ses-on", view === v);
      b.setAttribute("aria-pressed", String(view === v));
    }
    list.setAttribute("role", view === "remote" || view === "devices" ? "group" : "tree");
    if (view === "devices") {
      waits.look();
      devices.update();
      if (list.firstChild !== devices.el || list.childNodes.length !== 1) list.replaceChildren(devices.el);
      return;
    }
    if (view === "remote") {
      waits.look();
      remote.update();
      // kept in place across redraws, so an open account picker stays open
      if (list.firstChild !== remote.el || list.childNodes.length !== 1) list.replaceChildren(remote.el);
      return;
    }
    const q = filter.trim().toLowerCase();
    const frag = document.createDocumentFragment();
    drawnSigns = liveSigns();
    level = 0;
    words = [];
    limitEnds = Infinity;
    let rows = 0;
    let hidden = 0;
    let total = 0;
    let live = 0;
    let waiting = 0;
    const now = Date.now();
    const count = (ss: SessionInfo[]) => {
      total += ss.length;
      for (const s of ss) {
        if (s.live) live++;
        if (s.live && saysOf(s).sign === "needs") waiting++;
      }
    };
    const loading = !machinesLoaded || machines.some((m) => !state.get(m.id)?.loaded);
    const everything = allSessions();
    const archived = everything.filter((s) => archivedWhy(s) !== null);
    const away = new Set(archived);
    archivedShown = archived.length;
    // a search looks everywhere, so an archived session is never out of reach
    const listed = (s: SessionInfo) => (q !== "" ? matches(s, q) : !away.has(s));

    if (topError) frag.appendChild(h("div", { class: "ses-error" }, topError));
    if (view === "archive") frag.appendChild(footLine(0));

    if (view === "account") {
      count(everything.filter((s) => !away.has(s)));
      renderAccounts(frag, listed, q);
    } else if (view === "archive") {
      count(everything.filter((s) => !away.has(s)));
      renderArchive(frag, archived, q);
    } else if (view === "recent") {
      for (const m of machines) {
        const ms = state.get(m.id);
        if (ms?.error) frag.appendChild(machineError(m, ms.error, true));
        for (const n of ms?.notes ?? []) frag.appendChild(h("div", { class: "ses-note" }, (machines.length > 1 ? (m.label || m.id) + ": " : "") + n));
      }
      count(everything.filter((s) => !away.has(s)));
      const shown = everything.filter(listed).sort((a, b) => b.updatedAt - a.updatedAt);
      for (const s of shown.slice(0, RECENT_N)) frag.appendChild(sessionRow(s, null));
      if (!shown.length && loading && !topError) frag.appendChild(h("div", { class: "ses-note" }, "Loading sessions..."));
      else if (!shown.length) frag.appendChild(nothing(q));
      else if (shown.length > RECENT_N) frag.appendChild(h("div", { class: "ses-note" }, `${shown.length - RECENT_N} older sessions not shown. Search or switch to Accounts.`));
    } else {
      const multi = machines.length > 1;
      for (const m of machines) {
        const ms = st(m.id);
        const sessions = ms.sessions ?? [];
        const current = sessions.filter((s) => !away.has(s));
        count(current);
        const mKey = "m:" + m.id;
        const mOpen = !multi || q !== "" || isOpen(mKey, true);
        if (multi) {
          frag.appendChild(
            header("ses-machine", mKey, mOpen, [
              h("span", { class: "ses-head-label" }, m.label || m.id),
              !mOpen ? liveMark(sessions, true) : null,
              h("span", { class: "ses-head-count" }, ms.sessions ? String(current.length) : ""),
            ], m.kind === "ssh" ? "ssh " + m.id : m.kind === "peer" ? "Paired machine" : Here, (nowOpen) => {
              // a collapsed ssh machine is not polled; catch up when it is opened
              if (nowOpen && m.kind !== "local" && !ms.inflight && Date.now() >= (m.kind === "peer" ? ms.lastAt + OPENED_MS : ms.nextAt)) void loadSessions(m);
            }),
          );
        }
        if (!mOpen) continue;
        if (ms.error) frag.appendChild(machineError(m, ms.error, false));
        else if (!ms.sessions) frag.appendChild(h("div", { class: "ses-note" }, "Loading sessions..."));
        for (const n of ms.notes) frag.appendChild(h("div", { class: "ses-note" }, n));

        // accounts: profile order first, then config dirs only seen in sessions
        const byAcc = new Map<string, SessionInfo[]>();
        for (const s of sessions) {
          if (!listed(s)) continue;
          let a = byAcc.get(s.configDir);
          if (!a) byAcc.set(s.configDir, (a = []));
          a.push(s);
        }
        const order: string[] = [];
        for (const p of ms.profiles ?? []) if (!q || byAcc.has(p.configDir)) order.push(p.configDir);
        const rest = Array.from(byAcc.keys()).filter((k) => !order.includes(k));
        const newest = (k: string) => (byAcc.get(k) ?? []).reduce((mx, s) => Math.max(mx, s.updatedAt), 0);
        rest.sort((a, b) => newest(b) - newest(a));
        order.push(...rest);
        if (ms.sessions && !ms.error && !order.length) {
          // each machine for itself, so what could be done stands below them all
          if (!q) frag.appendChild(nothing(q));
        }

        for (const dir of order) {
          const list0 = byAcc.get(dir) ?? [];
          const prof = profileOf(m.id, dir);
          const name = prof?.name ?? list0[0]?.profileName ?? basename(dir);
          const aKey = `a:${m.id}:${dir}`;
          const aOpen = q !== "" || isOpen(aKey, true);
          const lim = accountLimit(m.id, dir);
          const head = header(
            "ses-account",
            aKey,
            aOpen,
            [
              h("span", { class: "ses-head-label" }, name),
              lim ? h("span", { class: "ses-badge ses-badge-warn", title: limitText(lim, now) }, "until " + untilText(lim.resetsAt, now)) : null,
              prof && !prof.loggedIn ? h("span", { class: "ses-head-sub" }, "not logged in") : null,
              aOpen ? null : liveMark(list0, true),
              h("span", { class: "ses-head-count" }, String(list0.length)),
            ],
          );
          head.addEventListener("contextmenu", (e) => {
            e.preventDefault();
            const env = prof ? prof.envConfigDir : (list0[0]?.envConfigDir ?? null);
            openMenu(e.clientX, e.clientY, [
              { facts: accountFacts(prof, lim, [dir]) },
              { label: "New session with this account", action: () => openNewSessionDialog(ctx, dialogData, { machine: m.id, configDir: dir }) },
              { label: "Log in", action: () => void startLogin(ctx, m.id, name, env) },
              { label: "Accounts & machines...", separatorBefore: true, action: () => ctx.settings("accounts") },
            ]);
          });
          frag.appendChild(head);
          if (!aOpen) continue;

          const byProj = new Map<string, SessionInfo[]>();
          for (const s of list0) {
            let a = byProj.get(s.cwd);
            if (!a) byProj.set(s.cwd, (a = []));
            a.push(s);
          }
          const projs = Array.from(byProj.entries()).map(([cwd, ss]) => {
            ss.sort((a, b) => b.updatedAt - a.updatedAt);
            return { cwd, ss, newest: ss[0].updatedAt, live: ss.some((s) => s.live), missing: ss.every((s) => s.cwdMissing) };
          });
          projs.sort((a, b) => b.newest - a.newest);
          for (const p of projs) {
            const pKey = `p:${m.id}:${dir}:${p.cwd}`;
            const hasActive = activeKey != null && p.ss.some((s) => sessionKey(s) === activeKey);
            const pOpen = q !== "" || isOpen(pKey, p.live || hasActive || now - p.newest < FRESH_MS);
            const pHead = header(
              "ses-project" + (p.missing ? " ses-missing" : ""),
              pKey,
              pOpen,
              [
                h("span", { class: "ses-head-label" }, basename(p.cwd) || p.cwd || "(no folder)"),
                !pOpen ? liveMark(p.ss, false) : null,
                pOpen ? h("span", { class: "ses-head-count" }, String(p.ss.length)) : timeEl("ses-head-count", p.newest, p.ss.length + " · "),
              ],
              shortPath(p.cwd, ms.home) + (p.missing ? "\nThis folder no longer exists." : ""),
            );
            pHead.addEventListener("contextmenu", (e) => {
              e.preventDefault();
              openMenu(e.clientX, e.clientY, [
                { label: "New session here", action: () => openNewSessionDialog(ctx, dialogData, { machine: m.id, configDir: dir, cwd: p.cwd }) },
                { label: "Open folder in Files", action: () => ctx.setWorkspace({ machine: m.id, root: p.cwd }), disabled: !p.cwd || p.missing },
                { label: "Terminal in folder", action: () => ctx.openShell(m.id, p.cwd), disabled: !p.cwd || p.missing },
                {
                  label: "Archive the sessions here",
                  separatorBefore: true,
                  action: () => mark(p.ss.filter((s) => !s.live), "archive"),
                  disabled: p.ss.every((s) => s.live),
                },
              ]);
            });
            frag.appendChild(pHead);
            if (!pOpen) continue;
            const expanded = showAll.has(pKey) || q !== "";
            let n = expanded ? p.ss.length : Math.min(PER_PROJECT, p.ss.length);
            // keep the active session visible even when it is past the first few
            if (!expanded && hasActive) {
              const idx = p.ss.findIndex((s) => sessionKey(s) === activeKey);
              if (idx >= n) n = idx + 1;
            }
            for (let i = 0; i < n; i++) {
              if (rows >= MAX_ROWS) {
                hidden += n - i;
                break;
              }
              frag.appendChild(sessionRow(p.ss[i], "project"));
              rows++;
            }
            const more = p.ss.length - n;
            if (more > 0) {
              const moreRow = line(h("div", { class: "ses-more" }, `Show ${more} more`), "more:" + pKey);
              moreRow.addEventListener("click", () => {
                showAll.add(pKey);
                render();
              });
              frag.appendChild(moreRow);
            } else if (showAll.has(pKey) && p.ss.length > PER_PROJECT && q === "") {
              const lessRow = line(h("div", { class: "ses-more" }, "Show fewer"), "more:" + pKey);
              lessRow.addEventListener("click", () => {
                showAll.delete(pKey);
                render();
              });
              frag.appendChild(lessRow);
            }
          }
        }
      }
      if (q && !loading && !everything.some(listed)) frag.appendChild(nothing(q));
      if (!machines.length && !topError) frag.appendChild(h("div", { class: "ses-note" }, machinesLoaded ? "No machines." : "Loading sessions..."));
      if (hidden > 0) frag.appendChild(h("div", { class: "ses-note" }, `${hidden} more rows not shown. Collapse a group or search to narrow the list.`));
    }

    // Also while one machine is still silent: what the others have is within reach.
    if (view !== "archive" && (!loading || everything.length)) frag.appendChild(footLine(archived.length));

    const top = list.scrollTop;
    const row = list.contains(document.activeElement) ? document.activeElement?.closest<HTMLElement>(STOPS) : null;
    const had = row?.dataset.line;
    const place = row ? lines().indexOf(row) : -1;
    list.replaceChildren(frag);
    if (pointed) giveButton(lines().find((r) => r.dataset.line === pointed));
    // Before the scroll, which has the browser find all places: what changes after it is found twice.
    setStop();
    list.scrollTop = top;
    if (had !== undefined) {
      const now = lines();
      // One that is gone leaves the keyboard to the line that took its place.
      (now.find((r) => r.dataset.line === had) ?? now[Math.min(place, now.length - 1)])?.focus({ preventScroll: true });
    }
    list.setAttribute("data-total", String(everything.length));
    const counts = everything.length ? (waiting ? `${waiting} waiting · ` : "") + (live ? `${live} running · ` : "") + total + (total === 1 ? " session" : " sessions") : "";
    for (const [v, b, title] of views) b.title = title + (counts && (v === view || (view === "archive" && v === listView)) ? "\n" + counts : "");
    waits.look();
  }

  function scheduleRender(): void {
    if (renderQueued) return;
    renderQueued = true;
    requestAnimationFrame(() => {
      try {
        render();
      } catch (e) {
        renderQueued = false;
        console.error("sessions render failed", e);
      }
    });
  }

  // ---------------------------------------------------------------- data
  // Each machine has its own scan in flight, so a slow or unreachable ssh host
  // never holds back the local list or the Refresh button.

  function loadProfiles(m: Machine, force: boolean): Promise<void> {
    const ms = st(m.id);
    if (ms.profInflight) {
      // a forced check asked for during a run must not be answered by that older run
      if (force) ms.profForceAgain = true;
      return ms.profInflight;
    }
    ms.profAt = Date.now();
    if (ms.home == null) {
      api.fsHome(m.id).then(
        (home) => {
          ms.home = home;
          scheduleRender();
        },
        () => undefined,
      );
    }
    const p: Promise<void> = api
      .listProfiles(m.id, force)
      .then(
        (ps) => {
          const changed = JSON.stringify(ps) !== JSON.stringify(ms.profiles);
          ms.profiles = ps;
          if (changed) scheduleRender();
        },
        (e) => {
          void api.log("warn", `list_profiles(${m.id}) failed: ${errText(e)}`).catch(() => undefined);
        },
      )
      .then(() => {
        ms.profInflight = null;
        if (ms.profForceAgain && state.get(m.id) === ms) {
          ms.profForceAgain = false;
          return loadProfiles(m, true);
        }
      });
    ms.profInflight = p;
    return p;
  }

  function loadSessions(m: Machine): Promise<void> {
    const ms = st(m.id);
    if (ms.inflight) {
      ms.rerun = true;
      return ms.inflight;
    }
    ms.changed = false;
    const run = async (): Promise<void> => {
      let sessions: SessionInfo[] | null = null;
      let error: string | null = null;
      let notes: string[] = [];
      try {
        const r = await api.listSessions(m.id);
        sessions = (Array.isArray(r) ? r : []).map((s) => withName(s, mine().names.get(s.sessionId)));
        try {
          const n = await api.sessionScanNotes(m.id);
          if (Array.isArray(n)) notes = n.filter((x) => typeof x === "string" && x !== "");
        } catch {
          /* the notes are an extra; the list stands without them */
        }
      } catch (e) {
        error = errText(e) || "Could not list sessions";
      }
      if (state.get(m.id) !== ms) return; // the machine was removed meanwhile
      ms.lastAt = Date.now();
      ms.failures = error ? ms.failures + 1 : 0;
      ms.nextAt = ms.lastAt + pollDelay(m.kind, ms.failures);
      if (sessions) {
        ms.okAt = Date.now();
        ms.sessions = sessions; // after an error the last good list stays
        ctx.nameTabs(sessions);
        const next = noteLimits(limits, sessions, Date.now());
        const raw = JSON.stringify(next);
        if (raw !== JSON.stringify(limits)) {
          limits = next;
          lsSet(LS_LIMITS, raw);
          scheduleRender();
        }
      }
      ms.error = error;
      if (!error) ms.notes = notes;
      const sig = (error ? "E" + error : "") + (silent(m.id) ? "S" : "") + "\u0003" + ms.notes.join("\u0003") + "\u0003" + sessionsSignature(ms.sessions ?? []);
      const first = !ms.loaded;
      ms.loaded = true;
      if (first || sig !== ms.sig) {
        ms.sig = sig;
        scheduleRender();
      }
    };
    const p: Promise<void> = run()
      .catch((e) => {
        console.error("sessions refresh failed", e);
      })
      .then(() => {
        ms.inflight = null;
        if (ms.rerun && state.get(m.id) === ms) {
          ms.rerun = false;
          return loadSessions(m);
        }
      });
    ms.inflight = p;
    return p;
  }

  function loadMachines(): Promise<void> {
    if (machinesInflight) {
      machinesRerun = true; // a machine added or removed during the run
      return machinesInflight;
    }
    const run = async (): Promise<void> => {
      const hadError = topError;
      try {
        const next = await api.listMachines();
        const sig = JSON.stringify(next);
        topError = null;
        lastToast = "";
        const first = !machinesLoaded;
        machinesLoaded = true;
        if (first || sig !== machinesSig || hadError) {
          machines = next;
          machinesSig = sig;
          for (const id of Array.from(state.keys())) if (!machines.some((m) => m.id === id)) state.delete(id);
          scheduleRender();
        }
      } catch (e) {
        topError = "Could not list machines: " + errText(e);
        if (topError !== lastToast) {
          lastToast = topError;
          ctx.toast(topError, "error");
        }
        if (topError !== hadError) scheduleRender();
      }
    };
    const p: Promise<void> = run().then(() => {
      machinesInflight = null;
      if (machinesRerun) {
        machinesRerun = false;
        return loadMachines();
      }
    });
    machinesInflight = p;
    return p;
  }

  /** One paired machine after the other: their lists are long, and a relay passes on little. */
  const farTurn = inTurn();
  const loadInTurn = (m: Machine): Promise<void> => (m.kind === "peer" ? farTurn("far", () => loadSessions(m)) : loadSessions(m));

  /** Asked for by the user or by a change in the app: every machine. `only`: the change is about this one, and no other paired machine is asked. */
  function refreshAll(force: boolean, only?: string): Promise<void> {
    spinning++;
    moreBtn.classList.add("ses-spin");
    return loadMachines()
      .then(() =>
        Promise.all(
          machines
            .filter((m) => m.kind !== "peer" || only === undefined || only === m.id)
            .map((m) => {
              void loadProfiles(m, force && (only === undefined || only === m.id));
              return loadInTurn(m);
            }),
        ),
      )
      .then(
        () => undefined,
        (e) => {
          console.error("sessions refresh failed", e);
        },
      )
      .then(() => {
        if (--spinning <= 0) {
          spinning = 0;
          moreBtn.classList.remove("ses-spin");
        }
      });
  }

  /**
   * Unattended refresh. This Mac every 15 s. Another machine only while the window has focus and
   * its group is not collapsed: an ssh one every 2 minutes (longer after errors), since a poll
   * keeps the connection, and maybe the machine, awake; a paired one as farDue says, and never
   * two at once.
   */
  const autoRefresh = (onFocus: boolean) => {
    if (document.visibilityState !== "visible") return;
    updateTimes();
    if (view !== "remote" && view !== "devices" && archivedCount() !== archivedShown) scheduleRender(); // one has become old enough
    if (view !== "remote" && view !== "devices" && Date.now() >= limitEnds) scheduleRender(); // a limit is over
    void loadMachines();
    const now = Date.now();
    for (const m of machines) {
      const ms = st(m.id);
      if (m.kind !== "local") {
        // collapsed only hides the machine in the project view; the recent view lists it all the same
        if (!document.hasFocus() || (view === "project" && machineCollapsed(m))) continue;
        if (m.kind === "peer") {
          if (machines.some((x) => x.kind === "peer" && st(x.id).inflight) || !farDue(now, { ...ms, typed: typedAt(m.id) })) continue;
        } else {
          // coming back to the window is a reason to look again, but not at a host that keeps failing
          const due = onFocus && ms.failures === 0 ? ms.lastAt + REFRESH_MS : ms.nextAt;
          if (now < due) continue;
        }
      }
      if (now - ms.profAt > PROFILES_MIN_MS) void loadProfiles(m, false);
      if (!ms.inflight) void loadSessions(m);
    }
  };

  // ---------------------------------------------------------------- wiring
  try {
    el.replaceChildren(root);

    search.addEventListener("input", () => {
      if (view === "remote" || view === "devices") setView(listView); // the search is for the lists
      filter = search.value;
      scheduleRender();
    });
    search.addEventListener("keydown", (e) => {
      if (e.isComposing) return;
      if (e.key === "Escape") endSearch();
      else if (e.key === "ArrowDown") lines()[0]?.focus();
      else return;
      e.preventDefault();
    });
    // Nothing was looked for, and the person is elsewhere.
    search.addEventListener("blur", () => window.setTimeout(() => search.value === "" && document.hasFocus() && !toolLine.contains(document.activeElement) && endSearch(), 0));
    findBtn.addEventListener("click", () => startSearch(""));
    findEnd.addEventListener("click", endSearch);
    moreBtn.addEventListener("click", () => {
      const r = moreBtn.getBoundingClientRect();
      openMenu(r.left, r.bottom + 2, [
        { label: "Refresh", agent: "free", action: () => void refreshAll(true) },
        { label: "Accounts & machines...", agent: "free", action: () => ctx.settings("accounts") },
        // The person's alone, here as in the menu bar.
        { label: "Messages", agent: "never", action: () => document.querySelector<HTMLElement>(".msg-open")?.click(), separatorBefore: true },
        ...(IS_MAC ? [{ label: "Your phone...", agent: "never" as const, action: () => ctx.command("phone") }] : []),
        { label: "Agents", agent: "never", action: () => ctx.command("room") },
        { label: "Memory map...", agent: "never", action: () => ctx.command("memory-map") },
      ]);
    });
    accountsBtn.addEventListener("click", () => setView("account"));
    byProjectBtn.addEventListener("click", () => setView("project"));
    recentBtn.addEventListener("click", () => setView("recent"));
    devicesBtn.addEventListener("click", () => setView("devices"));
    remoteBtn.addEventListener("click", () => setView("remote"));
    ctx.on("artifact-open", (p) => void openArtifact(p.url).catch((e) => ctx.toast("Could not open the dashboard: " + errText(e), "error")));
    ctx.on("remote-open", (p) => openOnClaude(p.session, p.bridgeSessionId));

    list.addEventListener("keydown", onListKey);
    // A title that is cut can be read whole; the rest is in the menu of the row.
    list.addEventListener("pointerover", (e) => {
      const title = (e.target as Element).closest?.<HTMLElement>(".ses-row > .ses-title");
      if (title) title.title = title.scrollWidth > title.clientWidth ? (title.textContent ?? "") : "";
    });
    list.addEventListener("focusin", (e) => {
      const id = (e.target as HTMLElement).dataset.line;
      if (!id) return;
      stopId = id;
      setStop();
      giveButton((e.target as HTMLElement).closest<HTMLElement>(".ses-row"));
    });

    // never rebuild the list between a press and its click
    // (a press on the list itself is its scrollbar, which may never report the release)
    list.addEventListener("pointerdown", (e) => {
      if (e.target !== list) pressed = true;
    });
    const release = () => {
      if (!pressed) return;
      pressed = false;
      if (renderPending) window.setTimeout(scheduleRender, 40);
    };
    window.addEventListener("pointerup", release, true);
    window.addEventListener("pointercancel", release, true);
    window.addEventListener("blur", release);

    // a login or logout ends with this event, so the login state is asked again, not taken from the cache
    // Its shelf, or a question of one of its sessions: told by a small request that waits there.
    void listen<string>("tether://shelf", (e) => {
      const ms = state.get(e.payload);
      if (ms) ms.changed = true;
    }).catch((e: unknown) => void api.log("error", "listen shelf: " + errText(e)));
    ctx.on("sessions-changed", (p) => void refreshAll(p?.accounts === true, p?.machine));
    ctx.on("memory", (m) => {
      const shown = (x: Record<string, number>) => Object.entries(x).filter(([, b]) => worthShowing(b)).map(([p, b]) => p + size(b)).sort().join();
      const changed = shown(m) !== shown(memory);
      memory = m;
      if (changed) scheduleRender();
    });
    let saying = 0;
    const says = () => {
      saying ||= window.setTimeout(() => {
        saying = 0;
        waits.look(); // its words may be others, though the sign is the same
        // Many tabs say something every minute; only another sign is worth a redraw.
        if (liveSigns() !== drawnSigns) scheduleRender();
      }, SAID_MS);
    };
    for (const ev of ["tab-says", "tab-told", "tab-gone"] as const) ctx.on(ev, says);
    ctx.on("rename-session", (s) => rename(s));
    onOwn(() => {
      nameAll();
      scheduleRender();
    });
    ctx.on("active-session", (s) => {
      const key = s ? sessionKey(s) : null;
      let reopened = false;
      if (s && key !== activeKey) {
        // a group the user once collapsed would hide the row that just became active
        const group = groupsOf((x) => x.machine === s.machine && x.sessionId === s.sessionId && x.configDir === s.configDir).find((g) => g.sessions.length > 0);
        for (const k of ["acc:" + (group?.key ?? ""), "m:" + s.machine, `a:${s.machine}:${s.configDir}`, `p:${s.machine}:${s.configDir}:${s.cwd}`]) {
          if (openState[k] === false) {
            setOpen(k, true);
            reopened = true;
          }
        }
      }
      const changed = key !== activeKey;
      activeKey = key;
      if (changed && archivedCount() !== archivedShown) scheduleRender();
      let found = false;
      list.querySelectorAll<HTMLElement>(".ses-row").forEach((r) => {
        const on = r.getAttribute("data-key") === activeKey;
        front(r, on);
        if (on) found = true;
      });
      if (reopened || (activeKey && !found)) scheduleRender(); // it may sit past the first few rows of its project
    });

    window.setInterval(() => autoRefresh(false), REFRESH_MS);
    window.addEventListener("focus", () => autoRefresh(true));
    document.addEventListener("visibilitychange", () => autoRefresh(true));

    render();
    void refreshAll(false);
    void handOverCombos().catch((e: unknown) => ctx.toast("Could not hand over the accounts to switch between: " + errText(e), "error"));
  } catch (e) {
    console.error("sessions panel failed to mount", e);
  }

  return {
    async continueWith(s, account) {
      const others = othersOf(s);
      const p = others.find((x) => x.name.toLowerCase() === account.trim().toLowerCase());
      if (!p) throw new Error(`No other account there is called "${account}". There is: ${others.map((x) => x.name).join(", ") || "none"}.`);
      if (!s.transcriptPath) throw new Error("Nothing is written in this session yet.");
      const why = await continueWith(s, p, true);
      if (why) throw new Error(why);
    },
    addMachine,
    all: () =>
      allSessions().map((s) => ({
        s,
        title: titleOf(s),
        account: s.profileName || accountName(s.machine, s.configDir),
        folder: shortPath(s.cwd, state.get(s.machine)?.home),
        archived: archivedWhy(s) !== null,
        sign: saysOf(s).sign,
        also: wordsOf(s),
      })),
    lines: sessionLines,
    newSessionIn: (at) => openNewSessionDialog(ctx, dialogData, at),
    data: dialogData,
    newSession: () => openNewSessionDialog(ctx, dialogData),
    asks: waits.asks,
    needs: waits.now,
    room(open) {
      openRoom = open;
      waits.room(!!open);
    },
    tall(on) {
      const n = on ? PER_ACCOUNT_TALL : PER_ACCOUNT;
      if (n === perAccount) return;
      perAccount = n;
      scheduleRender();
    },
    refresh: () => refreshAll(true), live: () => (state.get("local")?.sessions ?? []).filter((s) => s.live),
  };
}
