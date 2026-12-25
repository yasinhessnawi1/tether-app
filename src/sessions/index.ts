import { mates, nextAccount, parseCombos, Stops } from "./combos";
import "./sessions.css";
import { api } from "../api";
import type { Machine, Profile, SessionInfo } from "../api";
import type { AppCtx } from "../ctx";
import { h, relTime, basename, shortPath } from "../dom";
import { openMenu, openModal, errText } from "./modal";
import type { MenuItem } from "./modal";
import { ideaButton } from "../idea";
import { size, worthShowing } from "../memory/pure";
import { openNewSessionDialog, openManageDialog, startLogin } from "./dialogs";
import type { DialogData } from "./dialogs";
import { mountRemotePane } from "../remote/index";
import { claudeCodeUrl } from "../remote/pure";
import { mountDevicesPane } from "../devices/index";
import { openPairDialog } from "../devices/pair";
import { openMove, showBefore } from "../move/index";
import { machineName, placeText } from "../names";
import {
  ARCHIVE_DAYS,
  accountGroups,
  accountKey,
  archiveWhy,
  byUse,
  limitNow,
  limitText,
  noteLimits,
  parseAccountLimits,
  parseArchiveDays,
  parseMarks,
  parseNames,
  cleanName,
  withName,
  resumeCommand,
  sessionKey,
  sessionsSignature,
  pollDelay,
  sshPromptHint,
  untilText,
} from "./pure";
import type { AccountLimit, ArchiveWhy } from "./pure";
import { Here } from "../platform";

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
  lastAt: number;
  nextAt: number; // earliest unattended scan of an ssh machine
}

const LS_VIEW = "tether.ses.view";
const LS_OPEN = "tether.ses.open";
const LS_NAMES = "tether.ses.names";
const LS_MARKS = "tether.ses.archive";
const LS_ARCHIVE_DAYS = "tether.ses.archiveDays";
const LS_LIMITS = "tether.ses.limits";
const LS_COMBOS = "tether.ses.combos";
/** While the window is hidden the list is not looked at; a session at its limit is all the same. */
const HIDDEN_MS = 30000;
const CARRY_MS = 120_000;
/**
 * Off in this version: whether Anthropic's terms allow an account to be changed by itself at a limit is not
 * settled. Going on once the limit is over does not need it.
 */
const LS_SWITCHING = "tether.ses.switching";
const MAX_MARKS = 5000;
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
const RECENT_N = 60;
const REFRESH_MS = 15000;
const CONNECT_RETRY_MS = [4000, 8000, 15000, 30000];
const PROFILES_MIN_MS = 60000;
const FRESH_MS = 3 * 24 * 3600 * 1000;

const ICON_PLUS = '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M8 3v10M3 8h10"/></svg>';
const ICON_REFRESH = '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M13 8a5 5 0 1 1-1.5-3.55"/><path d="M13 2.5v3h-3"/></svg>';
const ICON_ARCHIVE = '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="3" width="12" height="3" rx="0.6"/><path d="M3 6v7h10V6M6.5 8.7h3"/></svg>';
const ICON_END = '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M4 4l8 8M12 4l-8 8"/></svg>';
const ICON_UNARCHIVE = '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M3 9v4h10V9M8 10V3M5.3 5.5 8 2.8l2.7 2.7"/></svg>';
const ICON_PEOPLE = '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><circle cx="6" cy="5.5" r="2.3"/><path d="M1.8 13c.3-2.4 2-3.8 4.2-3.8s3.9 1.4 4.2 3.8"/><path d="M10.6 3.4a2.2 2.2 0 0 1 0 4.2M12.2 9.6c1.2.5 1.9 1.7 2.1 3.4"/></svg>';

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

export function mountSessionsPanel(el: HTMLElement, ctx: AppCtx): { refresh(): Promise<void>; /** Goes on with a session under the account of this name; the person has agreed. */ continueWith(s: SessionInfo, account: string): Promise<void>; /** Those that run on this Mac. */ live(): SessionInfo[] } {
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
  const marks = parseMarks(lsGet(LS_MARKS));
  const names = parseNames(lsGet(LS_NAMES));
  let archiveDays = parseArchiveDays(lsGet(LS_ARCHIVE_DAYS));
  let limits = parseAccountLimits(lsGet(LS_LIMITS));
  const switching = lsGet(LS_SWITCHING) === "1";
  let combos = switching ? parseCombos(lsGet(LS_COMBOS)) : {};
  let limitEnds = Infinity; // when the first limit the list shows is over
  let archivedShown = 0; // how many the last redraw counted
  let filter = "";
  let activeKey: string | null = null;
  let pressed = false;
  let renderPending = false;
  let renderQueued = false;
  let lastToast = "";

  // ---------------------------------------------------------------- skeleton
  const search = h("input", { class: "ses-search", type: "search", placeholder: "Search sessions" });
  for (const a of ["autocomplete", "autocorrect", "autocapitalize"]) search.setAttribute(a, "off");
  search.setAttribute("spellcheck", "false");
  const iconBtn = (svg: string, title: string, action: string) => {
    const b = h("button", { class: "ses-icon-btn", type: "button", title });
    b.innerHTML = svg;
    b.setAttribute("data-action", action);
    b.setAttribute("aria-label", title);
    return b;
  };
  const newBtn = iconBtn(ICON_PLUS, "New session", "new-session");
  const refreshBtn = iconBtn(ICON_REFRESH, "Refresh", "refresh");
  const manageBtn = iconBtn(ICON_PEOPLE, "Accounts & machines", "manage");
  const accountsBtn = h("button", { type: "button", title: "Each account's sessions, on all your machines" }, "Accounts");
  const byProjectBtn = h("button", { type: "button", title: "By machine, account and project" }, "Projects");
  const recentBtn = h("button", { type: "button" }, "Recent");
  const devicesBtn = h("button", { type: "button", title: "Your machines and what runs on them" }, "Devices");
  devicesBtn.setAttribute("data-action", "devices");
  const remoteBtn = h("button", { type: "button", title: "Every Remote Control and cloud session of an account, on claude.ai" }, "Remote");
  remoteBtn.setAttribute("data-action", "remote");
  const countEl = h("span", { class: "ses-count" });
  const list = h("div", { class: "ses-list" });
  const footLabel = h("span", { class: "ses-head-label" });
  const footCount = h("span", { class: "ses-head-count" });
  const footBtn = h("button", { class: "ses-foot", type: "button", "data-agent": "free" }, footLabel, footCount);
  footBtn.setAttribute("data-action", "archive");
  const root = h(
    "div",
    { class: "ses-root" },
    ideaButton(ctx),
    h(
      "div",
      { class: "ses-toolbar", "data-agent": "free" },
      h("div", { class: "ses-toolbar-row" }, search, newBtn, refreshBtn, manageBtn),
      h("div", { class: "ses-toolbar-row" }, h("div", { class: "ses-toggle" }, accountsBtn, byProjectBtn, recentBtn, devicesBtn, remoteBtn), countEl),
    ),
    list,
    footBtn,
  );

  // ---------------------------------------------------------------- helpers
  const st = (id: string): MachineState => {
    let s = state.get(id);
    if (!s) {
      s = {
        sessions: null, error: null, profiles: null, home: null, notes: [], loaded: false, sig: "",
        inflight: null, rerun: false, profInflight: null, profForceAgain: false, profAt: 0, failures: 0, lastAt: 0, nextAt: 0,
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
    return key === activeKey ? null : archiveWhy(s, marks[key], archiveDays, Date.now());
  };
  const archivedCount = () => allSessions().filter((s) => archivedWhy(s) !== null).length;
  /** Only Tether's own list changes; nothing of Claude's is touched. */
  const mark = (ss: SessionInfo[], to: "archive" | "keep") => {
    const at = Date.now();
    for (const s of ss) {
      const key = sessionKey(s);
      delete marks[key]; // so the newest marks are last
      marks[key] = { to, at: Math.max(at, s.updatedAt) };
    }
    const keys = Object.keys(marks);
    for (const k of keys.slice(0, Math.max(0, keys.length - MAX_MARKS))) delete marks[k];
    lsSet(LS_MARKS, JSON.stringify(marks));
    scheduleRender();
  };
  function rename(s: SessionInfo): void {
    const input = h("input", { class: "ses-input", type: "text", maxlength: "80", spellcheck: "false", "aria-label": "Name" });
    input.value = titleOf(s);
    input.placeholder = s.ownTitle ?? s.title;
    const m = openModal({ title: "Rename session", width: 420, agent: "ask" });
    const cancel = h("button", { class: "ses-btn", type: "button" }, "Cancel");
    cancel.addEventListener("click", () => m.close());
    const form = h("form", { class: "idea-form" }, input, h("div", { class: "ses-hint" }, "The name is Tether's own. Empty brings Claude's name back."), h("div", { class: "ses-modal-footer" }, cancel, h("button", { class: "ses-btn ses-primary", type: "submit" }, "Rename")));
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      const name = cleanName(input.value);
      delete names[s.sessionId]; // so the newest names are last
      if (name && name !== (s.ownTitle ?? s.title)) names[s.sessionId] = name;
      const ids = Object.keys(names);
      for (const id of ids.slice(0, Math.max(0, ids.length - MAX_MARKS))) delete names[id];
      lsSet(LS_NAMES, JSON.stringify(names));
      for (const ms of state.values()) if (ms.sessions) ms.sessions = ms.sessions.map((x) => (x.sessionId === s.sessionId ? withName(x, names[x.sessionId]) : x));
      ctx.nameTabs(allSessions().filter((x) => x.sessionId === s.sessionId));
      m.close();
      scheduleRender();
    });
    m.body.appendChild(form);
    m.footer.remove();
    input.focus();
    input.select();
  }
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
  const matches = (s: SessionInfo, q: string): boolean => {
    if (!q) return true;
    const p = profileOf(s.machine, s.configDir);
    const hay = [s.title, s.ownTitle, s.cwd, s.lastPrompt, s.profileName, p?.name, p?.email, p?.org, s.gitBranch, s.sessionId, s.machine]
      .filter(Boolean)
      .join("\n")
      .toLowerCase();
    return q.split(/\s+/).every((w) => hay.includes(w));
  };
  const titleOf = (s: SessionInfo) => (s.title || s.lastPrompt || "").trim() || "Session " + s.sessionId.slice(0, 8);
  const tooltip = (s: SessionInfo): string => {
    const lines: string[] = [];
    if (s.lastPrompt) lines.push(s.lastPrompt.length > 400 ? s.lastPrompt.slice(0, 400) + "..." : s.lastPrompt);
    const lim = limitNow(s, Date.now());
    if (lim) lines.push("Stopped at the " + limitText(lim, Date.now()));
    if (s.live) lines.push(`Running: ${s.live.status === "waiting" ? "waiting for you" : s.live.status} (${s.live.kind}, pid ${s.live.pid})`);
    if (memoryOf(s)) lines.push("Memory: " + size(memoryOf(s)) + ", with everything it started");
    lines.push("Account: " + (s.profileName || accountName(s.machine, s.configDir)));
    const also = (s.reachableFrom ?? []).filter((d) => d !== s.configDir).map((d) => accountName(s.machine, d));
    if (also.length) lines.push("Also reachable from: " + also.join(", "));
    lines.push((s.cwdMissing ? "Folder no longer exists: " : "Folder: ") + shortPath(s.cwd, state.get(s.machine)?.home));
    const why = archivedWhy(s);
    if (why) lines.push("Archived: " + (why === "you" ? "by you" : why === "folder" ? "its folder was deleted" : why === "program" ? "a program started it" : "no activity for " + archiveDays + " days"));
    if (s.gitBranch) lines.push("Branch: " + s.gitBranch);
    lines.push("Session: " + s.sessionId);
    lines.push("Transcript: " + s.transcriptPath);
    return lines.join("\n");
  };

  // ---------------------------------------------------------------- actions
  const dialogData: DialogData = {
    switching,
    combos: () => combos,
    setCombos: (c) => {
      combos = c;
      lsSet(LS_COMBOS, JSON.stringify(c));
      void carryStopped();
    },
    machines: () => machines,
    profiles: (m) => state.get(m)?.profiles ?? null,
    sessions: allSessions,
    refresh: () => refreshAll(true),
  };

  const remote = mountRemotePane(ctx, {
    machines: () => machines,
    profiles: (m) => state.get(m)?.profiles ?? null,
    addMachine: () => openManageDialog(ctx, dialogData, "machines"),
    sessions: allSessions,
    title: titleOf,
    menu: sessionMenu,
  });
  const devices = mountDevicesPane(ctx, {
    machines: () => machines,
    sessions: (m) => state.get(m)?.sessions ?? [],
    newSession: (machine, cwd) => openNewSessionDialog(ctx, dialogData, { machine, cwd }),
    addMachine: () => openPairDialog(ctx, () => void refreshAll(true)),
  });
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
    const no = (why: string, kind: "info" | "error" = "error") => {
      ctx.toast(why, kind);
      return why;
    };
    try {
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
        const why = no(`${t.name} is not logged in. Log in in the tab that opens, then choose "Continue with ${t.name}" again.`, "info");
        await startLogin(ctx, s.machine, t.name, t.envConfigDir);
        return why;
      }
      if (runs) {
        if (!(await ctx.endSession(s, true))) return "It is still running.";
        s = { ...s, live: null };
      }
      // a no-op when the account's folder already resolves to the same file
      const path = await api.switchAccount(s.machine, s.transcriptPath, t.configDir);
      // A local live pid tells openSession whether the process is the tab it closes or a
      // second writer elsewhere. Over ssh the pid cannot be matched to a tab, and the
      // check above already allows only the active tab's own process.
      const live = s.machine === "local" ? s.live : null;
      ctx.openSession({ ...s, configDir: t.configDir, envConfigDir: t.envConfigDir, profileName: t.name, transcriptPath: path || s.transcriptPath, live });
      void refreshAll(false);
      return null;
    } catch (e) {
      return no(`Could not continue with ${target.name}: ${errText(e)}`);
    }
  }

  const stops = new Stops();
  let carrying = false;
  /** Not again before: looking up a sign-in starts Claude, and a session that is typed in stays so for a while. */
  const carryAgain = new Map<string, number>();
  /** Sessions in tabs of this Mac that a limit has stopped go on: under another account of their combination, or when it is over. */
  async function carryStopped(): Promise<void> {
    if (carrying) return;
    carrying = true;
    try {
      const now = Date.now();
      for (const s of state.get("local")?.sessions ?? []) {
        if (!s.live || now < (carryAgain.get(s.sessionId) ?? 0)) continue;
        const what = stops.look(s, now);
        if (!what) continue;
        let to: Profile | null = null;
        if (what === "again") to = profileOf("local", s.configDir);
        else if (mates(combos, "local", s.configDir).length) {
          const limited = (dir: string) => stops.isFull("local", dir, now) || accountLimit("local", dir) !== null;
          const pick = (all: readonly Profile[]) => nextAccount(combos, s, all, limited);
          if (!pick(state.get("local")?.profiles ?? [])) continue; // none is free, by what is known
          carryAgain.set(s.sessionId, now + CARRY_MS);
          // the login state as it is now
          to = pick(await api.listProfiles("local", true));
        }
        if (!to) continue; // none is free now; it is looked at again
        const from = accountName("local", s.configDir);
        let end: "done" | "later" | "gone";
        try {
          end = await ctx.carryOn(s, to, what === "again" ? "The limit is over." : "It goes on under another account of the person, who has allowed this switch.");
        } catch (e) {
          stops.settled(s, what); // not again and again
          throw e;
        }
        if (end === "later") {
          carryAgain.set(s.sessionId, now + CARRY_MS);
          continue;
        }
        stops.settled(s, what);
        if (end === "done") {
          ctx.toast(what === "again" ? `The limit of ${from} is over: "${titleOf(s)}" goes on.` : `"${titleOf(s)}" met the ${s.limit?.label ?? "limit"} of ${from} and goes on with ${to.name}.`);
          void loadSessions(machines.find((m) => m.id === "local") ?? ({ id: "local" } as Machine));
        }
      }
    } catch (e) {
      ctx.toast("A session at its limit could not go on by itself: " + errText(e), "error");
    } finally {
      carrying = false;
    }
  }

  const othersOf = (s: SessionInfo): Profile[] => (state.get(s.machine)?.profiles ?? []).filter((p) => p.configDir !== s.configDir);
  const continueItem = (s: SessionInfo, p: Profile, separatorBefore: boolean): MenuItem => {
    const l = accountLimit(s.machine, p.configDir);
    return {
      label: "Continue with " + p.name + (!p.loggedIn ? " (not logged in)" : l ? " (" + limitText(l, Date.now()) + ")" : ""),
      separatorBefore,
      disabled: !s.transcriptPath, // nothing written yet, so nothing to continue
      action: () => void continueWith(s, p),
    };
  };
  /** From a session's limit: straight on when only one account can take it, else a choice. */
  function continueElsewhere(s: SessionInfo, x: number, y: number): void {
    const others = othersOf(s);
    const free = others.filter((p) => p.loggedIn && !accountLimit(s.machine, p.configDir));
    if (free.length === 1) void continueWith(s, free[0]);
    else openMenu(x, y, others.map((p) => continueItem(s, p, false)), "ask");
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
    const dir = await ctx.pickPath("folder", { title: "Move the session to" });
    if (dir && dir !== s.cwd) await ctx.moveSession(s, dir);
  }

  /** To another machine. One that runs has to end first, so that nothing is written while it travels. */
  async function moveAway(s: SessionInfo, to: Machine): Promise<void> {
    if (s.live && !(await ctx.endSession(s))) return;
    await openMove(ctx, { ...s, live: null }, to, () => mark([s], "archive"));
  }

  function sessionMenu(s: SessionInfo, x: number, y: number): void {
    const items: MenuItem[] = [
      { label: "Open", action: () => ctx.openSession(s) },
      { label: "Rename...", action: () => rename(s) },
      ...(s.live ? [{ label: "End session...", action: () => void ctx.endSession(s) }] : []),
      archivedWhy(s)
        ? { label: "Move out of the archive", action: () => mark([s], "keep") }
        : { label: s.live ? "Archive (it is running)" : "Archive", action: () => mark([s], "archive"), disabled: !!s.live },
      { label: "Open folder in Files", action: () => ctx.setWorkspace({ machine: s.machine, root: s.cwd }), disabled: !s.cwd || !!s.cwdMissing },
      { label: "Terminal in folder", action: () => ctx.openShell(s.machine, s.cwd), disabled: !s.cwd || !!s.cwdMissing },
      { label: "Move to another folder...", action: () => void moveTo(s), disabled: s.machine !== "local" || !s.transcriptPath },
      ...machines
        .filter((m) => m.id !== s.machine && m.kind !== "ssh" && machines.find((x) => x.id === s.machine)?.kind !== "ssh")
        .map((m) => ({
          label: "Move to " + (m.label || m.id) + "..." + (s.live ? " (ends it here first)" : ""),
          action: () => void moveAway(s, m).catch((e: unknown) => ctx.toast("Could not start: " + errText(e), "error")),
          disabled: !s.transcriptPath || !s.cwd,
        })),
      {
        label: "Files from before the move",
        action: () => void showBefore(ctx, s).catch((e: unknown) => ctx.toast("Could not get them: " + errText(e), "error")),
        disabled: !s.cwd || !!s.cwdMissing || machines.find((m) => m.id === s.machine)?.kind === "ssh",
      },
      {
        label: "New session in this folder",
        action: () => openNewSessionDialog(ctx, dialogData, { machine: s.machine, configDir: s.configDir, cwd: s.cwd }),
      },
      {
        label: "Copy session id",
        separatorBefore: true,
        action: () => {
          copyText(s.sessionId).then(
            () => ctx.toast("Session id copied"),
            (e) => ctx.toast("Could not copy: " + errText(e), "error"),
          );
        },
      },
      {
        label: "Copy resume command",
        action: () => {
          copyText(resumeCommand(s)).then(
            () => ctx.toast("Resume command copied"),
            (e) => ctx.toast("Could not copy: " + errText(e), "error"),
          );
        },
      },
    ];
    othersOf(s).forEach((p, i) => items.push(continueItem(s, p, i === 0)));
    if (s.machine === "local") {
      items.push({
        label: "Reveal transcript in Finder",
        separatorBefore: true,
        disabled: !s.transcriptPath,
        action: () => {
          import("@tauri-apps/plugin-opener")
            .then((m) => m.revealItemInDir(s.transcriptPath))
            .catch((e) => ctx.toast("Could not reveal the transcript: " + errText(e), "error"));
        },
      });
    }
    openMenu(x, y, items, "ask");
  }

  // ---------------------------------------------------------------- rendering

  /** `under`: the header above it, so that the row does not say it again. */
  function sessionRow(s: SessionInfo, under: "project" | "account" | null): HTMLElement {
    const status = s.live ? s.live.status : null;
    const dot = h("span", { class: "ses-dot" + (status == null ? "" : status === "busy" ? " ses-busy" : status === "waiting" ? " ses-wait" : " ses-idle") });
    const archived = archivedWhy(s) !== null;
    const cls = "ses-row" + (under === null ? " ses-flat" : under === "account" ? " ses-under" : "") + (s.cwdMissing ? " ses-missing" : "") + (archived ? " ses-archived" : "");
    const row = h("div", { class: cls, title: tooltip(s), "data-agent": "free" }, dot, h("span", { class: "ses-title" }, titleOf(s)));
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
      b.disabled = !can;
      b.addEventListener("click", (e) => {
        e.stopPropagation(); // the row opens the session
        continueElsewhere(s, e.clientX, e.clientY);
      });
      row.appendChild(b);
    }
    if (worthShowing(memoryOf(s))) row.appendChild(h("span", { class: "ses-badge ses-mem" }, size(memoryOf(s))));
    row.appendChild(timeEl("ses-time", s.updatedAt, ""));
    if (!s.live && sessionKey(s) !== activeKey) {
      const b = iconBtn(archived ? ICON_UNARCHIVE : ICON_ARCHIVE, archived ? "Move out of the archive" : "Archive", archived ? "unarchive" : "archive-row");
      b.classList.add("ses-row-act");
      b.dataset.agent = "ask";
      b.addEventListener("click", (e) => {
        e.stopPropagation(); // the row opens the session
        mark([s], archived ? "keep" : "archive");
      });
      row.appendChild(b);
    }
    if (s.live) {
      const b = iconBtn(ICON_END, "End session", "end-row");
      b.classList.add("ses-row-act", "ses-row-end");
      b.dataset.agent = "each";
      b.addEventListener("click", (e) => {
        e.stopPropagation(); // the row opens the session
        void ctx.endSession(s);
      });
      row.appendChild(b);
    }
    const key = sessionKey(s);
    row.setAttribute("data-key", key);
    row.setAttribute("data-session-id", s.sessionId);
    if (key === activeKey) row.classList.add("ses-active");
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

  /** A relative time that updateTimes() can advance in place, without a redraw of the list. */
  function timeEl(cls: string, at: number, prefix: string): HTMLElement {
    const el = h("span", { class: cls }, prefix + relTime(at));
    el.setAttribute("data-t", String(at));
    if (prefix) el.setAttribute("data-pre", prefix);
    return el;
  }
  function updateTimes(): void {
    list.querySelectorAll<HTMLElement>("[data-t]").forEach((el) => {
      const text = (el.getAttribute("data-pre") ?? "") + relTime(Number(el.getAttribute("data-t")));
      const node = el.firstChild;
      if (node && node.nodeValue !== text) node.nodeValue = text;
    });
  }

  function header(cls: string, key: string, open: boolean, parts: (Node | string | null)[], title?: string, onToggle?: (open: boolean) => void): HTMLElement {
    const head = h("div", { class: "ses-head " + cls, "data-agent": "free" }, h("span", { class: "ses-chev" }, open ? "▾" : "▸"), ...parts);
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
  /** "● 3" for running sessions; in the warn colour when one of them waits for the user. */
  function liveMark(ss: SessionInfo[], withCount: boolean): HTMLElement | null {
    const liveN = ss.filter((s) => s.live).length;
    if (!liveN) return null;
    const waitN = ss.filter((s) => s.live?.status === "waiting").length;
    const title = liveN + " running" + (waitN ? ", " + waitN + " waiting for you" : "");
    return h("span", { class: "ses-live-n" + (waitN ? " ses-wait-n" : ""), title }, withCount ? "● " + liveN : "●");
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
          p?.plan ? h("span", { class: "ses-badge" }, p.plan) : null,
          lim ? h("span", { class: "ses-badge ses-badge-warn" }, "until " + untilText(lim.resetsAt, now)) : null,
          h("span", { class: "ses-head-sub" }, p ? (p.loggedIn ? (p.email ?? "") : "not logged in") : ""),
          liveMark(g.sessions, true),
          h("span", { class: "ses-head-count" }, String(g.sessions.length)),
        ],
        [name, p ? (p.loggedIn ? [p.email, p.org, p.plan].filter(Boolean).join(" · ") || "logged in" : "not logged in") : null, lim ? limitText(lim, now) : null, ...where]
          .filter(Boolean)
          .join("\n"),
      );
      head.addEventListener("contextmenu", (e) => {
        e.preventDefault();
        openMenu(e.clientX, e.clientY, [
          ...g.places.map((x) => ({
            label: "New session" + (g.places.length > 1 || x.machine !== "local" ? " on " + (x.machine === "local" ? "this computer" : machineName(x.machine)) : " with this account"),
            action: () => openNewSessionDialog(ctx, dialogData, { machine: x.machine, configDir: x.configDir }),
          })),
          ...(p ? [{ label: "Log in", action: () => void startLogin(ctx, p.machine, name, p.envConfigDir) }] : []),
          { label: "Accounts & machines...", separatorBefore: true, action: () => openManageDialog(ctx, dialogData) },
        ]);
      });
      frag.appendChild(head);
      if (!open) continue;
      const ss = g.sessions.slice().sort(byUse);
      const all = q !== "" || showAll.has(key);
      let n = Math.min(all ? MAX_ROWS : PER_ACCOUNT, ss.length);
      // what runs, and the session that is open, are never behind "Show more"
      if (!all) ss.forEach((s, i) => (s.live || sessionKey(s) === activeKey) && i >= n && (n = i + 1));
      for (const s of ss.slice(0, n)) frag.appendChild(sessionRow(s, "account"));
      const rest = ss.length - n;
      if (all && rest > 0) frag.appendChild(h("div", { class: "ses-note" }, `${rest} older sessions not shown. Search to find them.`));
      else if (rest > 0 || (!q && all && ss.length > PER_ACCOUNT)) {
        const more = h("div", { class: "ses-more ses-under" }, rest > 0 ? `Show ${rest} more` : "Show fewer");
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
    else if (!groups.length) frag.appendChild(h("div", { class: "ses-empty" }, q ? "No sessions match." : "No sessions yet."));
    for (const m of machines) for (const n of st(m.id).notes) frag.appendChild(h("div", { class: "ses-note" }, (machines.length > 1 ? (m.label || m.id) + ": " : "") + n));
  }

  /** Every archived session, grouped by why it is there. */
  function renderArchive(frag: DocumentFragment, archived: SessionInfo[], q: string): void {
    const days = h("select", { class: "ses-select" });
    for (const d of ARCHIVE_DAYS) {
      const o = h("option", null, d === 0 ? "Never" : d === 7 ? "After 1 week" : d === 14 ? "After 2 weeks" : "After " + d + " days");
      o.value = String(d);
      days.appendChild(o);
    }
    days.value = String(archiveDays);
    days.setAttribute("aria-label", "Archive inactive sessions");
    days.addEventListener("change", () => {
      pressed = false; // the native menu may have swallowed the release
      archiveDays = parseArchiveDays(days.value);
      lsSet(LS_ARCHIVE_DAYS, String(archiveDays));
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
      const more = h("div", { class: "ses-more" }, `Show ${Math.min(MAX_ROWS, ss.length) - n} more`);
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
    accountsBtn.classList.toggle("ses-on", view === "account");
    byProjectBtn.classList.toggle("ses-on", view === "project");
    recentBtn.classList.toggle("ses-on", view === "recent");
    remoteBtn.classList.toggle("ses-on", view === "remote");
    devicesBtn.classList.toggle("ses-on", view === "devices");
    footBtn.style.display = view === "remote" || view === "devices" ? "none" : "";
    if (view === "devices") {
      devices.update();
      countEl.textContent = "";
      if (list.firstChild !== devices.el || list.childNodes.length !== 1) list.replaceChildren(devices.el);
      return;
    }
    if (view === "remote") {
      remote.update();
      countEl.textContent = "";
      // kept in place across redraws, so an open account picker stays open
      if (list.firstChild !== remote.el || list.childNodes.length !== 1) list.replaceChildren(remote.el);
      return;
    }
    const q = filter.trim().toLowerCase();
    const frag = document.createDocumentFragment();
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
        if (s.live?.status === "waiting") waiting++;
      }
    };
    const loading = !machinesLoaded || machines.some((m) => !state.get(m.id)?.loaded);
    const everything = allSessions();
    const archived = everything.filter((s) => archivedWhy(s) !== null);
    const away = new Set(archived);
    archivedShown = archived.length;
    footLabel.textContent = view === "archive" ? "‹ Back to sessions" : "Archive";
    footCount.textContent = view === "archive" ? "" : String(archived.length);
    footBtn.title = view === "archive" ? "" : "Sessions you archived, whose folder was deleted, or that were quiet for long";
    // a search looks everywhere, so an archived session is never out of reach
    const listed = (s: SessionInfo) => (q !== "" ? matches(s, q) : !away.has(s));

    if (topError) frag.appendChild(h("div", { class: "ses-error" }, topError));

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
      else if (!shown.length) frag.appendChild(h("div", { class: "ses-empty" }, q ? "No sessions match." : "No sessions yet."));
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
              if (nowOpen && m.kind !== "local" && !ms.inflight && Date.now() >= ms.nextAt) void loadSessions(m);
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
          frag.appendChild(h("div", { class: "ses-empty" }, q ? "No sessions match." : "No sessions yet."));
        }

        for (const dir of order) {
          const list0 = byAcc.get(dir) ?? [];
          const prof = profileOf(m.id, dir);
          const name = prof?.name ?? list0[0]?.profileName ?? basename(dir);
          const aKey = `a:${m.id}:${dir}`;
          const aOpen = q !== "" || isOpen(aKey, true);
          const lim = accountLimit(m.id, dir);
          const sub = prof ? (prof.loggedIn ? (prof.email ?? "") : "not logged in") : "";
          const head = header(
            "ses-account",
            aKey,
            aOpen,
            [
              h("span", { class: "ses-head-label" }, name),
              prof?.plan ? h("span", { class: "ses-badge" }, prof.plan) : null,
              lim ? h("span", { class: "ses-badge ses-badge-warn" }, "until " + untilText(lim.resetsAt, now)) : null,
              h("span", { class: "ses-head-sub" }, sub),
              liveMark(list0, true),
              h("span", { class: "ses-head-count" }, String(list0.length)),
            ],
            [name, prof ? (prof.loggedIn ? [prof.email, prof.org, prof.plan].filter(Boolean).join(" · ") || "logged in" : "not logged in") : null, lim ? limitText(lim, now) : null, dir]
              .filter(Boolean)
              .join("\n"),
          );
          head.addEventListener("contextmenu", (e) => {
            e.preventDefault();
            const env = prof ? prof.envConfigDir : (list0[0]?.envConfigDir ?? null);
            openMenu(e.clientX, e.clientY, [
              { label: "New session with this account", action: () => openNewSessionDialog(ctx, dialogData, { machine: m.id, configDir: dir }) },
              { label: "Log in", action: () => void startLogin(ctx, m.id, name, env) },
              { label: "Accounts & machines...", separatorBefore: true, action: () => openManageDialog(ctx, dialogData) },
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
              const moreRow = h("div", { class: "ses-more" }, `Show ${more} more`);
              moreRow.addEventListener("click", () => {
                showAll.add(pKey);
                render();
              });
              frag.appendChild(moreRow);
            } else if (showAll.has(pKey) && p.ss.length > PER_PROJECT && q === "") {
              const lessRow = h("div", { class: "ses-more" }, "Show fewer");
              lessRow.addEventListener("click", () => {
                showAll.delete(pKey);
                render();
              });
              frag.appendChild(lessRow);
            }
          }
        }
      }
      if (!machines.length && !topError) frag.appendChild(h("div", { class: "ses-note" }, machinesLoaded ? "No machines." : "Loading sessions..."));
      if (hidden > 0) frag.appendChild(h("div", { class: "ses-note" }, `${hidden} more rows not shown. Collapse a group or search to narrow the list.`));
    }

    const top = list.scrollTop;
    list.replaceChildren(frag);
    list.scrollTop = top;
    countEl.setAttribute("data-total", String(everything.length));
    countEl.textContent = everything.length ? (waiting ? `${waiting} waiting · ` : "") + (live ? `${live} running · ${total}` : String(total)) : "";
    countEl.title = countEl.textContent;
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
    const run = async (): Promise<void> => {
      let sessions: SessionInfo[] | null = null;
      let error: string | null = null;
      let notes: string[] = [];
      try {
        const r = await api.listSessions(m.id);
        sessions = (Array.isArray(r) ? r : []).map((s) => withName(s, names[s.sessionId]));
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
      if (sessions && m.id === "local") void carryStopped();
      ms.error = error;
      if (!error) ms.notes = notes;
      const sig = (error ? "E" + error : "") + "\u0003" + ms.notes.join("\u0003") + "\u0003" + sessionsSignature(ms.sessions ?? []);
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

  /** Asked for by the user or by a change in the app: every machine, at once. */
  function refreshAll(force: boolean): Promise<void> {
    spinning++;
    refreshBtn.classList.add("ses-spin");
    return loadMachines()
      .then(() =>
        Promise.all(
          machines.map((m) => {
            void loadProfiles(m, force);
            return loadSessions(m);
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
          refreshBtn.classList.remove("ses-spin");
        }
      });
  }

  /**
   * Unattended refresh. This Mac every 15 s. An ssh machine only while the
   * window has focus, every 2 minutes (longer after errors), and not while its
   * group is collapsed: a poll keeps the connection, and maybe the machine, awake.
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
        // coming back to the window is a reason to look again, but not at a host that keeps failing
        const due = onFocus && ms.failures === 0 ? ms.lastAt + REFRESH_MS : ms.nextAt;
        // collapsed only hides the machine in the project view; the recent view lists it all the same
        if (!document.hasFocus() || now < due || (view === "project" && machineCollapsed(m))) continue;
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
      if (e.key === "Escape" && search.value) {
        search.value = "";
        filter = "";
        scheduleRender();
      }
    });
    newBtn.addEventListener("click", () => openNewSessionDialog(ctx, dialogData));
    refreshBtn.addEventListener("click", () => void refreshAll(true));
    manageBtn.addEventListener("click", () => openManageDialog(ctx, dialogData));
    accountsBtn.addEventListener("click", () => setView("account"));
    byProjectBtn.addEventListener("click", () => setView("project"));
    recentBtn.addEventListener("click", () => setView("recent"));
    devicesBtn.addEventListener("click", () => setView("devices"));
    remoteBtn.addEventListener("click", () => setView("remote"));
    footBtn.addEventListener("click", () => setView(view === "archive" ? listView : "archive"));
    ctx.on("artifact-open", (p) => void openArtifact(p.url).catch((e) => ctx.toast("Could not open the dashboard: " + errText(e), "error")));
    ctx.on("remote-open", (p) => openOnClaude(p.session, p.bridgeSessionId));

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
    ctx.on("sessions-changed", (p) => void refreshAll(p?.accounts === true));
    ctx.on("memory", (m) => {
      const shown = (x: Record<string, number>) => Object.entries(x).filter(([, b]) => worthShowing(b)).map(([p, b]) => p + size(b)).sort().join();
      const changed = shown(m) !== shown(memory);
      memory = m;
      if (changed) scheduleRender();
    });
    ctx.on("rename-session", (s) => rename(s));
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
        r.classList.toggle("ses-active", on);
        if (on) found = true;
      });
      if (reopened || (activeKey && !found)) scheduleRender(); // it may sit past the first few rows of its project
    });

    window.setInterval(() => autoRefresh(false), REFRESH_MS);
    window.setInterval(() => {
      const here = machines.find((m) => m.id === "local");
      if (document.visibilityState !== "visible" && here && !st("local").inflight) void loadSessions(here);
    }, HIDDEN_MS);
    window.addEventListener("focus", () => autoRefresh(true));
    document.addEventListener("visibilitychange", () => autoRefresh(true));

    render();
    void refreshAll(false);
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
    refresh: () => refreshAll(true), live: () => (state.get("local")?.sessions ?? []).filter((s) => s.live),
  };
}
