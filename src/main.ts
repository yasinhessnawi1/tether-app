import "./styles/tokens.css";
import "./styles/base.css";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { api } from "./api";
import type { PtyInfo, PtySpec, SessionInfo } from "./api";
import { createBus } from "./ctx";
import type {
  AppCtx,
  AppEvents,
  ChooseOpts,
  ConfirmOpts,
  DialogScript,
  NewSessionOpts,
  PickPathKind,
  PickPathOpts,
  Workspace,
} from "./ctx";
import { h, basename, shortPath, slashes } from "./dom";
import { IDS, commandOf, isCommand, nextPart, type CommandId, type Part } from "./commands";
import { mountMenuBar } from "./menubar";
import { farRow, overSsh, startedId, startsNew, untilFree } from "./terminal/line";
import { asksAccounts, closeOrder, elsewhereText, isBackground, isSubcommand, openPlan, quitQuestion, rowIsAll, runBy, tabSubtitle } from "./launch";
import type { Pane } from "./launch";
import { buildLayout } from "./layout/layout";
import { mountTop } from "./layout/top";
import { mountSessionsPanel } from "./sessions/index";
import { openMind } from "./mind/index";
import { mountAgents } from "./agents/index";
import { isModalOpen, openModal } from "./sessions/modal";
import { mountMemory } from "./memory";
import { mountDisk } from "./disk";
import { mountSource } from "./source";
import { mountUpdates, takeReopen } from "./update";
import { limitNow, sessionKey, untilEnded, whenQuiet, withName } from "./sessions/pure";
import { mountFileTree } from "./files/index";
import { mountPrs } from "./prs/index";
import { mountShelf } from "./shelf/index";
import { mountMessages } from "./ui/messages";
import { openCheckDialog } from "./devices/check";
import { openPhoneDialog } from "./devices/phone";
import { openOwnDialog } from "./own/dialog";
import { openIdea } from "./idea/index";
import { openGo } from "./go";
import { openSettings, type SettingsHost } from "./settings";
import { startDrive } from "./drive/index";
import { mountClaudeTabs, mountShellTabs } from "./terminal/index";
import { mountPersona } from "./persona/index";
import { mountSwitch, type TalkSwitch } from "./talk/setting";
import { mountApps } from "./apps/index";
import type { KeptTab, Why } from "./terminal/tabs";
import { FrontBefore, keptMeta, readNote, strayNote, writeNote, type TabNote } from "./terminal/util";
import { noteFrom, terminalOf } from "./devices/pure";
import { machineName } from "./names";
import { oldCopies, oldCopyText } from "./oldcopy";
import goOn from "./go-on.txt?raw";
import { runSmoke, type SmokeHandles } from "./smoke";
import { followOwn, loadOwn, mine, onOwn, putOwn } from "./own";
import { LS_OLD_THEME, LS_THEME, type Theme } from "./own/pure";
import { look, lookAgain, onContrast, onSystemTheme, putLook, systemAsks, systemTheme } from "./look";
import { HERE, MOST_APART, Once, SIZES, nextSize, type Here, type Step } from "./look/pure";
import { IS_MAC } from "./platform";
import { sizePage } from "./remote/pages";
import { atPrompt, besideOf, type Doing } from "./ui/signs";
import { noUnseen } from "./ui/unseen";
import { ROOM, keyOf } from "./waits/pure";
import { newsOf, type NotesShare } from "./notes/pure";
import { PERSON, answered, as, asNow, byMenu, watchHands, who } from "./ui/who";

// The viewer stack (editor, Markdown, highlighter) is half of the bundle and unused until a file is opened.
type EditorArea = ReturnType<typeof import("./viewer/index").mountEditorArea>;

/** The Claude tab in front, for the next page that shows the same terminals. */
const ACTIVE_TAB_KEY = "tether.tab.active";

/** What main.ts knows about a Claude tab it opened. */
interface TabRec {
  machine: string;
  cwd: string;
  /** The listed session the tab runs; null for a new session, a copy or a login tab. */
  session: SessionInfo | null;
  /** The file tree does not follow this tab (the login tab runs in the home folder). */
  keepWorkspace: boolean;
  /** The account it was opened with, until its session is known. */
  account?: string;
  /** A sign-in runs in it. */
  login?: boolean;
  /** Over ssh: the session in it, and its process there once the list has shown it. */
  far?: { id: string; pid?: number };
}

/** Held down, Cmd+W must not close one tab after the other. */
const CLOSE_REQUEST_GAP_MS = 200;
/** A session that was told to end may need this long for its last words and its hooks. */
const END_WAIT_MS = 60_000;
/** Sessions often end one after another, and the next one opens right then. */
const ACCOUNTS_QUIET_MS = 30_000;

function errText(e: unknown): string {
  if (e instanceof Error) return e.message + (e.stack ? "\n" + e.stack : "");
  if (typeof e === "string") return e;
  try {
    return JSON.stringify(e);
  } catch {
    return String(e);
  }
}

const errLine = (e: unknown): string => errText(e).split("\n")[0];

function log(level: "info" | "warn" | "error", message: string): Promise<void> {
  return api.log(level, message).catch(() => {});
}

function initialTheme(): Theme {
  try {
    const t = localStorage.getItem(LS_THEME) ?? localStorage.getItem(LS_OLD_THEME);
    if (t === "dark" || t === "light") return t;
  } catch {
    /* ignore */
  }
  return systemTheme();
}

function start(): void {
  window.addEventListener("error", (e) => {
    const stack = e.error && (e.error as Error).stack ? "\n" + (e.error as Error).stack : "";
    void log("error", (e.message || "window error") + stack);
  });
  window.addEventListener("unhandledrejection", (e) => {
    void log("error", "unhandled rejection: " + errText(e.reason));
  });

  watchHands();

  let theme: Theme = mine().theme ?? systemTheme();
  lookAgain(mine().here);
  document.documentElement.dataset.theme = theme;

  const app = document.getElementById("app") ?? document.body.appendChild(h("div", { id: "app" }));
  const layout = buildLayout(app);
  const bus = createBus();

  let workspace: Workspace | null = null;
  const homes = new Map<string, string | null>();

  const messages = mountMessages(layout.messagesEl);

  /** The home folder there, for paths that begin with ~. Asked once; `then` when it has come. */
  const homeOf = (machine: string, then: () => void): string | null => {
    if (!homes.has(machine)) {
      homes.set(machine, null);
      api.fsHome(machine).then(
        (home) => {
          homes.set(machine, home);
          then();
        },
        () => void homes.delete(machine),
      );
    }
    return homes.get(machine) ?? null;
  };

  // Module handles; any of them stays null when its mount failed.
  let sessions: ReturnType<typeof mountSessionsPanel> | null = null;
  let fileTree: ReturnType<typeof mountFileTree> | null = null;
  let prs: ReturnType<typeof mountPrs> | null = null;
  let editor: EditorArea | null = null;
  let claudeTabs: ReturnType<typeof mountClaudeTabs> | null = null;
  let shellTabs: ReturnType<typeof mountShellTabs> | null = null;
  let talk: TalkSwitch | null = null;

  // ---- dialogs -----------------------------------------------------------

  // Set in a smoke run: nobody is there to click, so the script answers.
  let dialogScript: DialogScript | null = null;

  const confirm = async (text: string, opts: ConfirmOpts = {}): Promise<boolean> => {
    if (dialogScript) {
      const answer = dialogScript.confirm ? await dialogScript.confirm(text, opts) : false;
      void log("info", "confirm (scripted " + answer + "): " + text.split("\n")[0]);
      return answer;
    }
    const label = opts.okLabel ?? "OK";
    // Without a title of its own it has the name of the act.
    const yes = await askPerson(text, { title: opts.title ?? label, choices: [{ id: "yes", label, primary: true, fatal: opts.kind === "warning" }], cancelLabel: opts.cancelLabel });
    return yes === "yes";
  };

  /** A choice between a few actions, in a small dialog of the page's own. */
  const choose = async (text: string, opts: ChooseOpts): Promise<string | null> => {
    if (dialogScript) {
      const answer = dialogScript.choose ? await dialogScript.choose(text, opts) : null;
      void log("info", "choose (scripted " + answer + "): " + text.split("\n")[0]);
      return answer && opts.choices.some((c) => c.id === answer) ? answer : null;
    }
    return askPerson(text, opts);
  };

  /** In a dialog of Tether's own, which no session can press in. Closing it is the answer null. */
  const askPerson = (text: string, opts: ChooseOpts): Promise<string | null> =>
    new Promise<string | null>((resolve) => {
      let answer: string | null = null;
      const modal = openModal({ title: opts.title ?? "Tether", width: 440, agent: "never", onClose: () => resolve(answer) });
      modal.body.appendChild(h("div", { class: "ses-choose-text" }, text));
      const cancel = h("button", { class: "ses-btn", type: "button" }, opts.cancelLabel ?? "Cancel");
      cancel.addEventListener("click", () => modal.close());
      modal.footer.appendChild(cancel);
      let first: HTMLButtonElement | null = null;
      for (const c of opts.choices) {
        const b = h("button", { class: "ses-btn" + (c.fatal ? " ses-fatal" : c.primary ? " ses-primary" : ""), type: "button" }, c.label);
        b.setAttribute("data-choice", c.id);
        b.addEventListener("click", () => {
          answer = c.id;
          modal.close();
        });
        modal.footer.appendChild(b);
        if (c.primary || !first) first = b;
      }
      first?.focus();
    });

  const pickPath = async (kind: PickPathKind, opts: PickPathOpts = {}): Promise<string | null> => {
    if (dialogScript) {
      const answer = dialogScript.pickPath ? await dialogScript.pickPath(kind, opts) : null;
      void log("info", "pickPath (scripted): " + kind);
      return answer;
    }
    if (kind === "save") {
      const to = await saveDialog({ title: opts.title, defaultPath: opts.defaultPath, filters: opts.filters });
      return to && slashes(to);
    }
    const picked = await openDialog({
      title: opts.title,
      defaultPath: opts.defaultPath,
      filters: opts.filters,
      directory: kind === "folder",
      multiple: false,
    });
    return typeof picked === "string" ? slashes(picked) : null;
  };

  const pickFiles = async (opts: PickPathOpts = {}): Promise<string[]> => {
    if (dialogScript) return [await pickPath("file", opts)].flatMap((p) => p ?? []);
    const picked = await openDialog({ title: opts.title, multiple: true });
    return [picked ?? []].flat().map(slashes);
  };

  // ---- Claude tabs -------------------------------------------------------

  const tabRecs = new Map<string, TabRec>();
  /** Turns of a persona at which no guard was there, by terminal. */
  let missed: Record<string, { at: number; text: string } | undefined> = {};
  let activeClaudeKey: string | null = null;
  let tabSeq = 0;
  const exitCalls = new Map<string, () => void>();
  /** Bumped by every openSession, so an older one that still waits for a tab to close gives up. */
  let openSeq = 0;

  const pruneTabRecs = () => {
    if (!claudeTabs) return;
    for (const key of [...tabRecs.keys()]) if (!claudeTabs.has(key)) tabRecs.delete(key);
  };

  /** The file tree, the top bar, the mention path and the list highlight follow the active Claude tab. */
  const onClaudeActivate = (
    key: string | null,
    info: { machine: string; cwd: string; session: SessionInfo | null } | null,
  ): void => {
    pruneTabRecs();
    if (who().person) layout.ask("claude");
    activeClaudeKey = key;
    try {
      if (key !== null) localStorage.setItem(ACTIVE_TAB_KEY, key);
    } catch {
      /* the last tab comes to the front then */
    }
    if (key === null) {
      fileTree?.setClaudeTarget(null);
      ctx.emit("active-session", null);
      return;
    }
    const rec = tabRecs.get(key);
    const machine = rec ? rec.machine : info?.machine;
    const cwd = rec ? rec.cwd : info?.cwd;
    if (machine === undefined || cwd === undefined) return;
    fileTree?.setClaudeTarget({ machine, cwd });
    if (!rec?.keepWorkspace && cwd) ctx.setWorkspace({ machine, root: cwd });
    ctx.emit("active-session", rec ? rec.session : (info?.session ?? null));
  };

  const openClaudeTab = (
    spec: Omit<PtySpec, "cols" | "rows">,
    meta: { key: string; title: string; subtitle?: string; say?: string; calls?: boolean },
    rec: TabRec,
  ): void => {
    if (!claudeTabs) {
      ctx.toast("The Claude panel is not available", "error");
      return;
    }
    if (overSsh(spec.machine) && !rec.login) {
      if (startsNew(spec.args)) spec = { ...spec, args: ["--session-id", crypto.randomUUID(), ...(spec.args ?? [])] };
      const id = startedId(spec.args);
      if (id) rec.far = { id };
    }
    // before open(): it activates the tab synchronously, and the activation reads the record
    tabRecs.set(meta.key, rec);
    claudeTabs.open(spec, { ...meta, session: rec.session });
    if (!claudeTabs.has(meta.key)) tabRecs.delete(meta.key);
    else learnRemoteSoon(meta.key, rec);
  };

  const learnRemoteSoon = (key: string, rec: TabRec): void => {
    if (rec.machine !== "local" && rec.session) for (const ms of [10_000, 40_000]) window.setTimeout(() => void learnRemote(key, rec), ms);
  };

  /**
   * Over ssh a tab's pid is ssh's own, so the tab cannot be matched to a registry file. But
   * it resumed a session nobody else ran: the live row of that id there is this tab's, and
   * carries its claude.ai link.
   */
  const learnRemote = async (key: string, rec: TabRec): Promise<void> => {
    const had = rec.session;
    if (!had || had.live?.bridgeSessionId || tabRecs.get(key) !== rec || !claudeTabs?.has(key)) return;
    try {
      const row = (await api.listSessions(rec.machine)).find((r) => r.sessionId === had.sessionId && r.configDir === had.configDir);
      if (row?.live?.bridgeSessionId && rec.session === had && tabRecs.get(key) === rec) onClaudeSession(key, row);
    } catch {
      /* no link in the header then */
    }
  };

  /** Which session each tab over ssh runs, also after a /clear: its process there stays the same. */
  const learnFar = (all: readonly SessionInfo[]): void => {
    for (const [key, rec] of tabRecs) {
      const far = rec.far;
      if (!far) continue;
      if (!claudeTabs?.isRunning(key)) {
        delete far.pid;
        continue;
      }
      const row = farRow(all, rec.machine, far);
      if (!row?.live) continue;
      const known = far.id === row.sessionId && far.pid === row.live.pid && rec.session?.sessionId === far.id;
      claudeTabs.isSession(key, row.sessionId);
      stuck.delete(key);
      if (known) continue;
      rec.far = { id: row.sessionId, pid: row.live.pid };
      onClaudeSession(key, row);
    }
  };

  /** Focus a tab that already runs this session. The tab may have been opened as a new session. */
  const focusSessionTab = (key: string, s: SessionInfo): void => {
    const rec = tabRecs.get(key);
    if (rec) rec.session = s;
    claudeTabs?.renote(key);
    claudeTabs?.activate(key);
  };

  /**
   * The tab of ours that runs this session now. A tab is its process: a session started with
   * New session, or reached with /clear or /resume inside a tab, has another key, and the tab
   * opened for a session may since run another one (its record follows what the list shows).
   */
  const tabRunning = (s: SessionInfo): string | null => {
    if (!claudeTabs) return null;
    const key = sessionKey(s);
    // The list marks our own children as live. Local only; over ssh the pid is ssh's own.
    if (s.machine === "local" && s.live) {
      const k = claudeTabs.tabForPid(s.live.pid);
      const r = k !== null ? tabRecs.get(k)?.session : null;
      // not when that tab holds this session under another account: that is the rival below
      if (k !== null && (!r || r.configDir === s.configDir)) return k;
    }
    const keyed = tabRecs.get(key);
    if (claudeTabs.has(key) && (!keyed?.session || sessionKey(keyed.session) === key)) return key;
    for (const [k, r] of tabRecs) {
      if (claudeTabs.has(k) && r.session && sessionKey(r.session) === key) return k;
    }
    return null;
  };

  /** A tab of ours that runs the same session on the same machine under another account. */
  const rivalTab = (s: SessionInfo): string | null => {
    if (!claudeTabs) return null;
    for (const [k, r] of tabRecs) {
      if (!r.session || !claudeTabs.has(k)) continue;
      if (r.machine === s.machine && r.session.sessionId === s.sessionId && r.session.configDir !== s.configDir) return k;
    }
    return null;
  };

  /** The list showed a local tab's process running this session: the tab's record, and the highlight, follow it. */
  const onClaudeSession = (key: string, s: SessionInfo): void => {
    const rec = tabRecs.get(key);
    if (!rec || rec.machine !== s.machine) return;
    const was = rec.session;
    rec.session = s;
    // Moved with /cd. Not when the folder is gone: the tab was then opened in another on purpose.
    const moved = was?.sessionId === s.sessionId && was.cwd !== s.cwd && !!s.cwd && !s.cwdMissing;
    if (moved) {
      rec.cwd = s.cwd;
      rec.keepWorkspace = false;
    }
    claudeTabs?.renote(key);
    if (activeClaudeKey !== key) return;
    if (moved) {
      fileTree?.setClaudeTarget({ machine: rec.machine, cwd: rec.cwd });
      ctx.setWorkspace({ machine: rec.machine, root: rec.cwd });
    }
    ctx.emit("active-session", s);
  };

  /** The session of a tab met a limit and has gone on by itself, now or while this page did not look (carry.rs). */
  const onCarried = (key: string, n: TabNote, moved: boolean): string | undefined => {
    const rec = tabRecs.get(key);
    if (!rec) return undefined;
    const now = (n.extra as TabRec | null | undefined)?.session;
    if (now) {
      rec.session = withName({ ...now, machine: rec.machine, live: null }, mine().names.get(now.sessionId));
      learnRemoteSoon(key, rec);
      if (activeClaudeKey === key) ctx.emit("active-session", rec.session);
    }
    ctx.emit("sessions-changed", { accounts: false, machine: rec.machine });
    if (n.restarted) return undefined;
    const title = (now && rec.session?.title) ?? n.title;
    const on = rec.machine === "local" ? "" : " on " + machineName(rec.machine);
    ctx.toast(moved ? `"${title}" met a usage limit${on} and goes on with ${n.account ?? "another account"}.` : `The limit is over: "${title}" goes on.`);
    return n.account && tabSubtitle(rec.machine, n.account, "");
  };

  const moveSession = async (s: SessionInfo, dir: string): Promise<void> => {
    if (/[\x00-\x1f\x7f]/.test(dir)) {
      ctx.toast("The folder's name contains control characters", "hint");
      return;
    }
    const why = await typeInto(s, "/cd " + dir);
    if (why === "outside") ctx.toast("This session runs outside Tether. Type /cd and the folder there.", "hint");
    else if (why) ctx.toast("The session was not moved. " + why, "hint");
    else if (why === null) ctx.toast("Press Enter in the session to move it");
  };

  const handTask = async (s: SessionInfo, text: string): Promise<boolean> => {
    const why = await typeInto(s, text);
    if (why === null) {
      ctx.toast("Read it, then press Enter to give it to this session");
      return true;
    }
    if (why === "") return false;
    await api.clipboardWrite(text);
    ctx.toast((why === "outside" ? "This session runs outside Tether." : why) + " The task is copied: paste it there later.", "hint");
    return false;
  };

  /** Lays words into the box of the session in front: its page, or its prompt where the backend says that they may go
   *  there now. Null, or why not; then nothing was written. */
  const layInFront = async (text: string, key?: string): Promise<string | null> => {
    const at = claudeTabs?.front();
    if (at?.kind !== "tab" || !at.pty || (key && at.key !== key)) return "No Claude session is open in front.";
    if (talk?.now()?.put(text)) return null;
    return api.talkLay(at.pty, text).then(() => null, errText);
  };

  /** Lays words into the box of a session that waits, and sends nothing. Null, "outside", or why it did not; "" when the
   *  person has heard that already. */
  const typeInto = async (s: SessionInfo, text: string): Promise<string | null> => {
    const now = async () => (await api.listSessions(s.machine)).find((x) => sessionKey(x) === sessionKey(s)) ?? s;
    const go = asNow();
    try {
      let at = await now();
      if (tabRunning(at) === null) {
        if (at.live) return "outside";
        await go(() => openSession(at));
        for (let i = 0; i < 20 && !atPrompt(at.live); i++) {
          await new Promise((r) => window.setTimeout(r, 1000));
          at = await now();
        }
      }
      const key = tabRunning(at);
      if (key === null || !atPrompt(at.live)) return "Claude does not wait for you there now.";
      return await go(() => {
        claudeTabs?.activate(key);
        layout.ask("claude");
        return layInFront(text, key);
      });
    } catch (e) {
      ctx.toast("Could not reach the session: " + errLine(e), "error");
      return "";
    }
  };

  const openSession = async (s0: SessionInfo): Promise<void> => {
    const tabs = claudeTabs;
    if (!tabs) {
      ctx.toast("The Claude panel is not available", "error");
      return;
    }
    const seq = ++openSeq;
    const go = asNow();
    // Once something was ended for this one it is opened, whatever was asked for since.
    let ended = false;
    const late = () => !ended && seq !== openSeq;
    let s = s0;
    let calls: boolean | undefined;
    const key = sessionKey(s);

    // 1. Already in a tab of ours: focus it and ask nothing. The list marks our own
    //    children as live too, so this comes before any look at `live`.
    const mine = tabRunning(s);
    if (mine !== null) {
      focusSessionTab(mine, s);
      return;
    }

    // 2. Nothing to resume yet (a process that has not written its first record).
    if (!s.transcriptPath) {
      ctx.toast("This session has not written anything yet", "hint");
      return;
    }

    // 3. One writer per conversation: the same session in a tab under another account goes first.
    const rival = rivalTab(s);
    let ran = false;
    // The person has said to open it although nobody could look.
    let agreed = false;
    if (rival !== null) {
      const other = tabRecs.get(rival)?.session?.profileName ?? "another account";
      // Only that tab's own process goes away with it; any other one stays a second writer,
      // and step 5 asks about it.
      const another = !!s.live && s.machine === "local" && tabs.tabForPid(s.live.pid) !== rival;
      const about = tabs.about(rival);
      // One that another device shows now runs too, and would write on over there.
      ran = tabs.isRunning(rival) || !!about?.taken;
      ctx.toast(
        "This session is open in a tab under " + other + ". Close that tab to open it under " + s.profileName + ".",
        "hint",
      );
      calls = about?.calls || undefined; // the tick goes along to the new tab
      if (!(await go(() => (tabs.activate(rival), tabs.requestCloseActive(true))))) return;
      if (ran) {
        ended = true;
        // It still writes the end of the conversation. One that does not end is asked about in step 5.
        if (!another) {
          const left = await hasEnded(s, " It opens here as soon as it has.");
          if (left === "unknown" && !(await openUnseen(s))) return;
          agreed = left === "unknown";
          s = { ...s, live: left === "unknown" ? null : left };
        }
      }
      if (late()) return;
    }

    // 4. Never start claude somewhere else without saying so.
    let cwd = s.cwd;
    if (s.cwdMissing && s.machine !== "local") {
      // no folder picker reaches into an ssh machine
      const home = await ctx.confirm(
        "The folder of this session no longer exists on " + machineName(s.machine) + ":\n" + s.cwd + "\n\nA session can be resumed from any folder. Open it in the home folder there?",
        { title: "Folder not found", okLabel: "Open in home folder", cancelLabel: "Cancel", kind: "info" },
      );
      if (!home || late()) return;
      cwd = "~";
    } else if (s.cwdMissing) {
      const choose = await ctx.confirm(
        "The folder of this session no longer exists:\n" +
          s.cwd +
          "\n\nA session can be resumed from any folder. Choose another folder to open it in?",
        { title: "Folder not found", okLabel: "Choose another folder…", cancelLabel: "Cancel", kind: "info" },
      );
      if (!choose || late()) return;
      const dir = await ctx.pickPath("folder", { title: "Folder to resume the session in" });
      if (!dir || late()) return;
      cwd = dir;
    }

    // 5. One host per conversation. Live in a process Tether did not start: nothing is
    //    started and nothing is resumed beside it. Its claude.ai page shows the same session;
    //    or it moves here once the other process has ended.
    let plan = openPlan(s);
    let say: string | undefined;
    // Where the tab's program is gone, somebody may have started it again in another terminal: a Tether over
    // there lets a second one through when the first is its own.
    if (plan.kind === "elsewhere" || ((rowIsAll(s.machine) || (rival !== null && !ran)) && !agreed)) {
      // the row may be older than the truth (the process may have ended or begun since): look once more
      try {
        s = { ...s, live: runBy(await api.listSessions(s.machine), s) };
      } catch {
        // the row stands, but nobody else would stop a second copy
        if (plan.kind === "resume" && !(await openUnseen(s))) return;
      }
      if (late()) return;
      const ours = tabRunning(s); // the process that runs it now may be a tab's own
      if (ours !== null) {
        go(() => focusSessionTab(ours, s));
        return;
      }
      plan = openPlan(s);
    }
    if (plan.kind === "elsewhere") {
      // it may run under Tether there and only have no tab here, as after a restart
      const pid = plan.pid;
      const host = terminalOf(await api.ptyRunning(s.machine).catch(() => []), { sessionId: s.sessionId, pid });
      if (late()) return;
      if (host) {
        if (rival !== null) ctx.toast(`"${s.title}" still runs, so it is shown and not opened under ${s.profileName}.`);
        return go(() => ctx.showTerminal(s.machine, host));
      }
      const bridge = plan.bridgeSessionId;
      const choices = [
        ...(plan.background ? [] : [{ id: "end", label: "End it there and continue here", primary: true }]),
        ...(bridge ? [{ id: "web", label: "Open on claude.ai", primary: plan.background }] : []),
        { id: "move", label: "I end it myself", primary: plan.background && !bridge },
      ];
      const text = elsewhereText(plan, s.machine);
      const pick = await go(() => ctx.choose(text, { title: "Session running elsewhere", choices }));
      if (!pick || late()) return;
      if (pick === "web" && bridge) {
        ctx.emit("remote-open", { session: s, bridgeSessionId: bridge });
        return;
      }
      const worked = s.live?.status === "busy" || besideOf(s.live);
      if (pick === "end") {
        await api.sessionEnd(s.machine, s.sessionId, plan.pid);
        ended = true;
      } else if (!(await waitForExit(s, plan.pid, seq)) || late()) return;
      s = { ...s, live: null };
      plan = openPlan(s);
      if (plan.kind !== "resume") return;
      if (pick === "end" && worked) say = goOn.trim();
    }
    // the answers above took time: the session may have got a tab meanwhile
    const meanwhile = tabRunning(s);
    if (meanwhile !== null) {
      go(() => focusSessionTab(meanwhile, s));
      return;
    }
    const other = rivalTab(s);
    if (other !== null) {
      go(() => tabs.activate(other));
      return;
    }

    // The same id, always: Remote Control is added by the backend for accounts that have it on.
    const spec = { machine: s.machine, kind: "claude" as const, cwd, envConfigDir: s.envConfigDir, args: plan.args };
    const subtitle = tabSubtitle(s.machine, s.profileName, basename(cwd) || cwd);
    // the session's own key may still name a tab that has since moved on to another session
    const openKey = tabs.has(key) ? key + "#" + ++tabSeq : key;
    const put = () => openClaudeTab(spec, { key: openKey, title: s.title, subtitle, say, calls }, { machine: s.machine, cwd, session: s, keepWorkspace: false });
    if (seq === openSeq) go(put);
    else tabs.aside(put);
  };

  /** Waits until nobody runs this session, see untilEnded. `next`: what comes then. */
  const hasEnded = (s: SessionInfo, next = "") =>
    untilEnded(async () => runBy(await api.listSessions(s.machine), s), END_WAIT_MS, () => ctx.toast(`"${s.title}" is still ending.${next}`), s.machine === "local" ? undefined : 3000);

  /** Nobody could look whether it runs, and nobody else would stop a second copy: the person decides. */
  const openUnseen = (s: SessionInfo): Promise<boolean> =>
    ctx.confirm(
      "Tether could not look whether this session runs" + (s.machine === "local" ? "" : " on " + machineName(s.machine)) + ". If it does, two programs would write one conversation. Open it all the same?",
      { title: "Could not look", okLabel: "Open", cancelLabel: "Cancel" },
    );

  /**
   * "Move it here": the person types /exit in the other terminal; Tether only watches the
   * registry until that process is gone. Nothing is sent to it. Resolves false on cancel.
   */
  const waitForExit = (s: SessionInfo, pid: number, seq: number): Promise<boolean> =>
    new Promise<boolean>((resolve) => {
      let done = false;
      let timer = 0;
      const finish = (ok: boolean) => {
        if (done) return;
        done = true;
        window.clearTimeout(timer);
        if (modal.isOpen()) modal.close();
        resolve(ok);
      };
      const modal = openModal({ title: "Move the session here", width: 440, agent: "never", onClose: () => finish(false) });
      modal.body.appendChild(
        h(
          "div",
          { class: "ses-choose-text" },
          (isBackground(s.live) ? "End this background session where you manage it (pid " : "Type /exit in the terminal that runs this session (pid ") +
            pid +
            (s.machine === "local" ? "" : " on " + machineName(s.machine)) +
            ").\n\nTether waits for it to end, then resumes the same session here with Remote Control on. " +
            "The session gets a new claude.ai link.",
        ),
      );
      const status = h("div", { class: "ses-hint" }, "Waiting for the other terminal…");
      modal.body.appendChild(status);
      const cancel = h("button", { class: "ses-btn", type: "button" }, "Cancel");
      cancel.addEventListener("click", () => finish(false));
      modal.footer.appendChild(cancel);
      const started = Date.now();
      const poll = async () => {
        if (done) return;
        if (seq !== openSeq || Date.now() - started > 30 * 60_000) {
          finish(false);
          return;
        }
        try {
          const rows = await api.listSessions(s.machine);
          // any live host counts, not only that pid: one conversation, one host
          const still = rows.some((r) => r.sessionId === s.sessionId && r.live);
          if (!still) {
            finish(true);
            return;
          }
        } catch (e) {
          status.textContent = "Could not look at the sessions: " + errLine(e) + ". Trying again…";
        }
        if (!done) timer = window.setTimeout(() => void poll(), 1500);
      };
      timer = window.setTimeout(() => void poll(), 1000);
    });

  // ---- editor (loaded on first use) --------------------------------------

  let editorLoading: Promise<EditorArea> | null = null;
  const loadEditor = (): Promise<EditorArea> => {
    if (editor) return Promise.resolve(editor);
    if (!editorLoading) {
      editorLoading = import("./viewer/index").then(
        (m) => {
          const mounted = guard("editor", layout.editorEl, () => m.mountEditorArea(layout.editorEl, ctx));
          if (!mounted) throw new Error("the editor failed to load");
          editor = mounted;
          return mounted;
        },
        (e: unknown) => {
          editorLoading = null; // a later open may try again
          throw e;
        },
      );
    }
    return editorLoading;
  };

  const endSession = async (s: SessionInfo, agreed = false): Promise<boolean> => {
    if (!s.live) return true;
    const begun = asNow();
    const pid = s.live.pid;
    const ours = tabRunning(s);
    // here a tab counts only when its own process is the one the list means
    const tab = ours !== null && (s.machine !== "local" || claudeTabs?.tabForPid(pid) === ours) ? ours : null;
    const host = tab === null ? terminalOf(await api.ptyRunning(s.machine).catch(() => []), { sessionId: s.sessionId, pid }) : null;
    const outside = tab === null && !host;
    if (outside && isBackground(s.live)) {
      ctx.toast(`"${s.title}" is a background session. End it where you manage it.`, "hint");
      return false;
    }
    if (!agreed || outside) {
      const works = s.live.status === "busy" ? "It is working right now, and that stops. " : besideOf(s.live) ? "Something of it still runs in the background, and that stops. " : "";
      if (!(await begun(() => ctx.confirm(`End "${s.title}"?\n\n${outside ? `Another program than Tether started it (pid ${pid}${s.machine === "local" ? "" : " on " + machineName(s.machine)}). ` : ""}${works}The conversation is kept and can be opened again.`, { title: "End session", okLabel: "End", cancelLabel: "Cancel", kind: "warning" })))) return false;
    }
    try {
      if (tab !== null) claudeTabs?.closeKey(tab);
      else if (host) await api.ptyKillOn(s.machine, host.id);
      else await api.sessionEnd(s.machine, s.sessionId, pid);
      const left = await hasEnded(s);
      if (left === null) return true;
      if (left === "unknown") ctx.toast(`Tether could not look whether "${s.title}" has ended.`, "error");
      else ctx.toast(`"${s.title}" is still ending. Try again in a moment.`, "hint");
    } catch (e) {
      ctx.toast("Could not end the session: " + errLine(e), "error");
    } finally {
      ctx.emit("sessions-changed", { accounts: false, machine: s.machine });
    }
    return false;
  };

  /** `instead`: it takes the place of this tab, and nobody asked for it: the person stays where they are. */
  const showTerminal = async (machine: string, info: PtyInfo, instead?: string): Promise<void> => {
    const note = readNote(info.note);
    if (!note) return;
    const go = asNow();
    try {
      const n = noteFrom(note, machine, info.id);
      const id = machine === "local" ? info.id : await api.ptyAdopt(machine, info.id, writeNote(n));
      const kept: KeptTab = { id, spec: n.spec, meta: { key: n.key, title: n.title, subtitle: machine === "local" ? n.subtitle : machineName(machine), calls: machine === "local" ? n.calls : undefined } };
      if (n.pane === "shell") {
        layout.setShellVisible(true);
        go(() => shellTabs?.show(kept));
        return;
      }
      const tabs = claudeTabs;
      if (!tabs) return;
      const put = () => {
        if (instead !== undefined) tabs.closeKey(instead);
        if (!tabs.hasPty(id)) tabRecs.set(n.key, (n.extra as TabRec | null | undefined) ?? { machine, cwd: n.spec.cwd, session: null, keepWorkspace: false });
        tabs.show(kept);
      };
      if (instead === undefined) go(put);
      else tabs.aside(put, instead === activeClaudeKey);
    } catch (e) {
      ctx.toast("Could not show the terminal: " + errLine(e), "error");
    }
  };

  /** Tabs over ssh that wait for an old Claude which does not end. Their terminal has no name any more. */
  const STUCK = "stuck ";
  const stuck = new Map<string, { title: string; since: number; why: string }>();
  /** Terminals over ssh whose session cannot be told to go on by itself, and why (over_ssh.rs). */
  const farNeeds = new Map<string, { since: number; why: string }>();

  const ctx: AppCtx = {
    endSession,
    nameTabs(all) {
      learnFar(all);
      for (const s of all) {
        const key = s.live ? tabRunning(s) : null;
        if (key !== null) claudeTabs?.setName(key, s.ownTitle === undefined ? undefined : s.title);
        if (key !== null) claudeTabs?.setLive(key, s.live, limitNow(s, Date.now()) !== null);
      }
    },
    tabSays(s) {
      // Asked for every row of the list, and only few have a tab.
      if (!s.live && ![...tabRecs.values()].some((r) => r.session?.sessionId === s.sessionId)) return null;
      const key = tabRunning(s);
      return key === null ? null : (claudeTabs?.says(key) ?? null);
    },
    asking() {
      const told = claudeTabs?.asking() ?? [];
      // Before what the terminal says itself.
      const alone = (claudeTabs?.list() ?? []).flatMap((t) => {
        const m = t.pty === null ? undefined : missed[t.pty];
        return m ? [{ key: t.key, tab: t.pty!, title: t.title, error: true, msg: m.text, since: m.at, why: m.text }] : [];
      });
      return [
        ...alone,
        // It says more than what the terminal itself does.
        ...(claudeTabs?.list() ?? []).flatMap((t) => {
          const s = t.pty && !missed[t.pty] && farNeeds.get(t.pty);
          return s ? [{ key: t.key, tab: t.pty!, title: t.title, error: false, msg: "", ...s }] : [];
        }),
        ...told.filter((t) => !missed[t.tab]),
        ...[...stuck].filter(([key]) => claudeTabs?.has(key) && !claudeTabs.isRunning(key)).map(([key, s]) => ({ key, tab: STUCK + key, title: s.title, error: false, msg: "", since: s.since, why: s.why })),
      ].map(({ key, ...t }) => {
        const rec = tabRecs.get(key);
        return { ...t, machine: rec?.machine ?? "local", id: rec?.session?.sessionId ?? null };
      });
    },
    settings: (at) => sessions && openSettings(ctx, settingsHost(sessions), at),
    command: (id) => does[id](),
    moveSession,
    handTask,
    inFront() {
      const rec = activeClaudeKey !== null && claudeTabs?.has(activeClaudeKey) ? tabRecs.get(activeClaudeKey) : undefined;
      return rec ? { machine: rec.machine, session: rec.session } : null;
    },
    showTab: (pty) => (pty.startsWith(STUCK) ? claudeTabs?.activate(pty.slice(STUCK.length)) : claudeTabs?.showPty(pty)) ?? false,
    openSession(s: SessionInfo) {
      openSession(s).catch((e: unknown) => {
        void log("error", "openSession: " + errText(e));
        ctx.toast("Could not open the session: " + errLine(e), "error");
      });
    },
    async showPage(s: SessionInfo) {
      try {
        if (!(await talk?.sure())) return;
        await openSession(s);
        const key = tabRunning(s);
        if (key !== null && claudeTabs?.frontTab()?.key === key) await talk?.show();
      } catch (e) {
        void log("error", "showPage: " + errText(e));
        ctx.toast("Could not open the session: " + errLine(e), "error");
      }
    },
    newSession(o: NewSessionOpts) {
      const folder = basename(o.cwd) || o.cwd;
      const key = "new:" + Date.now() + ":" + ++tabSeq;
      if (o.onExit) exitCalls.set(key, o.onExit);
      openClaudeTab(
        { machine: o.machine, kind: "claude", cwd: o.cwd, envConfigDir: o.envConfigDir, args: o.args ?? [] },
        {
          key,
          title: o.title ?? "New session",
          subtitle: tabSubtitle(o.machine, o.profileName, folder),
        },
        { machine: o.machine, cwd: o.cwd, session: null, keepWorkspace: !!o.keepWorkspace, account: o.profileName, login: o.args?.[0] === "auth" },
      );
      // Show the new session in the list once claude has registered it. Not for a login:
      // that is noticed when its tab exits; asking now would only cache 'not logged in'.
      if (!isSubcommand(o.args)) window.setTimeout(() => ctx.emit("sessions-changed", { accounts: false, machine: o.machine }), 4000);
      return () => claudeTabs?.closeKey(key);
    },
    openFile(machine, path, opts) {
      const settle = () => {
        if (!editor || editor.count() === 0) layout.setEditorVisible(false);
      };
      layout.setEditorVisible(true);
      // Where only one of the two fits, a session does not take the other away.
      if (!who().name) layout.ask("file");
      loadEditor()
        .then((ed) => ed.open(machine, path, opts))
        .then(settle, (e: unknown) => {
          ctx.toast("Could not open " + basename(path) + ": " + errLine(e), "error");
          settle();
        });
    },
    showTerminal: (machine, info) => showTerminal(machine, info),
    openShell(machine, cwd, command, key) {
      if (!shellTabs) {
        ctx.toast("The shell panel is not available", "error");
        return;
      }
      layout.setShellVisible(true);
      shellTabs.open(machine, cwd, command, key);
    },
    hasShell: (key) => shellTabs?.isRunning(key) ?? false,
    closeShell: (key) => shellTabs?.closeKey(key),
    setWorkspace(ws: Workspace) {
      if (workspace && workspace.machine === ws.machine && workspace.root === ws.root) return;
      workspace = { machine: ws.machine, root: ws.root };
      try {
        fileTree?.setRoot(workspace);
      } catch (e) {
        void log("error", "file tree setRoot: " + errText(e));
      }
      prs?.setRoot(workspace);
      ctx.emit("workspace", workspace);
    },
    getWorkspace: () => workspace,
    sendToClaude(text: string) {
      if (!claudeTabs || claudeTabs.count() === 0) {
        ctx.toast("Open a Claude session first", "hint");
        return;
      }
      layout.ask("claude");
      void layInFront(text).then(async (why) => {
        if (why === null) return;
        await api.clipboardWrite(text);
        ctx.toast(why + " The text is copied, to paste it there later.", "hint");
      }).catch((e: unknown) => ctx.toast(errText(e), "error"));
    },
    toast: messages.say,
    heard: messages.heard,
    notice: messages.notice,
    confirm: (text, opts) => confirm(text, opts).finally(answered),
    choose: (text, opts) => choose(text, opts).finally(answered),
    pickPath: (kind, opts) => pickPath(kind, opts).finally(answered),
    pickFiles: (opts) => pickFiles(opts).finally(answered),
    setFileNotice(notice) {
      try {
        fileTree?.setNotice(notice);
      } catch (e) {
        void log("error", "file notice: " + errText(e));
      }
    },
    scriptDialogs(script: DialogScript | null) {
      dialogScript = script;
    },
    theme: () => theme,
    on<K extends keyof AppEvents>(ev: K, cb: (p: AppEvents[K]) => void) {
      return bus.on(ev, cb);
    },
    emit<K extends keyof AppEvents>(ev: K, p: AppEvents[K]) {
      try {
        bus.emit(ev, p);
      } catch (e) {
        void log("error", "event " + ev + ": " + errText(e));
      }
    },
  };

  const guard = <T>(name: string, el: HTMLElement, fn: () => T): T | null => {
    try {
      return fn();
    } catch (e) {
      const text = errText(e);
      void log("error", "mount " + name + " failed: " + text);
      try {
        el.appendChild(h("div", { class: "lay-pane-error" }, name + " failed to load\n\n" + text));
      } catch {
        /* nothing more to do */
      }
      return null;
    }
  };

  sessions = guard("sessions", layout.sessionsEl, () => mountSessionsPanel(layout.sessionsEl, ctx, (a) => {
    layout.showLower("shelf");
    shelf?.show(a);
  }));
  fileTree = guard("files", layout.filesEl, () => mountFileTree(layout.filesEl, ctx));
  prs = guard("pull requests", layout.prsEl, () => mountPrs(layout.prsEl, ctx, layout.setPrCount));
  layout.onLower((what) => {
    prs?.show(what === "prs");
    sessions?.tall(what === null);
  });
  const shelf: ReturnType<typeof mountShelf> | null = guard("questions", layout.shelfEl, () => mountShelf(layout.shelfEl, ctx, layout.setShelfCount, (tab, keyboard) => {
    const tabs = claudeTabs;
    if (keyboard || !tabs) return tabs?.showPty(tab) ?? false;
    let shown = false;
    tabs.aside(() => void (shown = tabs.showPty(tab)), true);
    return shown;
  }, (asks) => sessions?.asks(asks)));
  const askAccountsSoon = whenQuiet(ACCOUNTS_QUIET_MS, (machine) => ctx.emit("sessions-changed", { accounts: true, machine }));
  claudeTabs = guard("claude", layout.claudeEl, () =>
    mountClaudeTabs(layout.claudeEl, ctx, {
      onActivate: onClaudeActivate,
      onExit: (key, code) => {
        const rec = tabRecs.get(key);
        const login = !!rec?.login;
        const asks = asksAccounts({ login, closed: !claudeTabs?.has(key), code });
        ctx.emit("sessions-changed", { accounts: login, machine: rec?.machine ?? "local" });
        if (asks && !login && rec) askAccountsSoon(rec.machine);
        const call = exitCalls.get(key);
        exitCalls.delete(key);
        call?.();
      },
      onSession: onClaudeSession,
      onRuns: onCarried,
      newId(key) {
        const id = crypto.randomUUID();
        const rec = tabRecs.get(key);
        if (rec) rec.far = { id };
        return id;
      },
      extra: (key) => tabRecs.get(key) ?? null,
      focusPage: () => talk?.now()?.focus() ?? false,
      entries: (key, spec) => talk?.entry(key, spec, () => claudeTabs?.activate(key)) ?? [],
    }),
  );
  if (claudeTabs) talk = mountSwitch(ctx, claudeTabs);
  const persona = guard("persona", layout.claudeEl, () => (claudeTabs ? mountPersona(ctx, claudeTabs, () => layout.showLower("shelf")) : null));
  const agents = guard("agents", layout.claudeEl, () => (claudeTabs ? mountAgents(ctx, claudeTabs, (open) => sessions?.room(open)) : null));
  shellTabs = guard("shell", layout.shellEl, () => mountShellTabs(layout.shellEl, ctx));
  const apps = guard("apps", layout.appsEl, () => {
    const all = mountApps(ctx);
    layout.appsEl.append(...(fileTree ? [fileTree.links] : []), all.el);
    return all;
  });
  guard("memory", layout.appsEl, () => mountMemory(ctx, () => sessions?.live() ?? []));
  guard("disk", layout.appsEl, () => mountDisk(ctx));
  guard("source", layout.appsEl, () => mountSource(ctx));
  const updates = guard("updates", layout.appsEl, () =>
    mountUpdates(ctx, {
      dirty: () => editor?.dirtyCount() ?? 0,
      pages: () => claudeTabs?.pageCount() ?? 0,
      persona: async () => persona?.busy(),
      files: () => editor?.files() ?? { files: [], active: -1 },
      reattach() {
        claudeTabs?.reattach();
        shellTabs?.reattach();
      },
    }),
  );
  guard("app steps", layout.appsEl, () =>
    startDrive(ctx, {
      showSide: (what) => layout.showLower(what),
      messages,
      continueWith: (s, account) => (sessions ? sessions.continueWith(s, account) : Promise.reject(new Error("The list of sessions is not there."))),
    }),
  );

  /** Terminals that already run: the page was reloaded, or the last Tether left them running. */
  const restoreTabs = async (): Promise<void> => {
    // The person has just opened the window. When they have clicked or typed since, the keyboard stays there.
    const go = as(PERSON, asNow);
    const kept = { claude: [] as KeptTab[], shell: [] as KeptTab[] };
    for (const p of await api.ptyList()) {
      const n = readNote(p.note) ?? strayNote(p.id, p.note);
      if (!n) continue;
      // opened by another device on this machine: listed under Devices, and left on that screen
      if (!p.id.startsWith("far-") && n.spec.machine.startsWith("peer:")) continue;
      kept[n.pane].push({ id: p.id, spec: n.spec, meta: keptMeta(n) });
      if (n.pane === "claude") {
        const rec = n.extra as TabRec | null | undefined;
        tabRecs.set(n.key, rec ?? { machine: n.spec.machine, cwd: n.spec.cwd, session: null, keepWorkspace: false });
      }
    }
    if (kept.shell.length) {
      layout.setShellVisible(true);
      go(() => shellTabs?.restore(kept.shell, null));
    }
    if (kept.claude.length) go(() => claudeTabs?.restore(kept.claude, localStorage.getItem(ACTIVE_TAB_KEY)));
    claudeTabs?.restorePages();
    const again = takeReopen();
    for (const f of again.files) ctx.openFile(f.machine, f.path, { root: f.root });
    const front = again.files[again.active];
    if (front && again.active < again.files.length - 1) ctx.openFile(front.machine, front.path);
    const n = kept.claude.length + kept.shell.length;
    if (n) void log("info", "restored " + n + " terminals");
  };
  /** One that the last Tether lost, resumed by this one. It gets its tab, and the front only if it had it. */
  const frontBefore = new FrontBefore(localStorage.getItem(ACTIVE_TAB_KEY));
  window.addEventListener("pointerdown", () => frontBefore.moved(), true);
  window.addEventListener("keydown", (e) => ["Meta", "Control", "Alt", "Shift"].includes(e.key) || frontBefore.moved(), true);
  const cameBack = async (id: string): Promise<void> => {
    const p = (await api.ptyList()).find((x) => x.id === id);
    const n = p && readNote(p.note);
    if (!n || !claudeTabs) return;
    if (!claudeTabs.hasPty(id)) {
      if (n.spec.machine !== "local" && !overSsh(n.spec.machine)) return; // a paired device opened it, and shows it
      placeAgain(n, id);
    }
    ctx.toast(`"${n.title}" was interrupted and is back.`);
  };
  const placeAgain = (n: TabNote, id: string, why?: Why): void => {
    const tabs = claudeTabs!;
    awaited.delete(n.key);
    tabs.aside(() => {
      if (tabs.has(n.key) && !tabs.isRunning(n.key)) tabs.closeKey(n.key);
      tabRecs.set(n.key, (n.extra as TabRec | null | undefined) ?? { machine: n.spec.machine, cwd: n.spec.cwd, session: null, keepWorkspace: false });
      tabs.restore([{ id, spec: n.spec, meta: keptMeta(n), why }], n.key);
    }, frontBefore.takes(n.key, activeClaudeKey, tabs.pageInFront()));
    frontBefore.placed(activeClaudeKey);
  };
  /** Tabs over ssh that stand there until their machine answers (ssh_back.rs), each with the name of its terminal. */
  const awaited = new Map<string, { tab: string; works: boolean }>();
  const showStanding = (all: Awaited<ReturnType<typeof api.notBack>>["stands"]): void => {
    for (const s of all) {
      const n = readNote(s.note);
      if (!n || !claudeTabs || claudeTabs.isRunning(n.key)) continue;
      if (awaited.has(n.key)) claudeTabs.setWhy(n.key, { says: s.why, starts: s.starts });
      else placeAgain(n, s.tab, { says: s.why, starts: s.starts });
      awaited.set(n.key, { tab: s.tab, works: s.works });
      const id = (n.extra as TabRec | null | undefined)?.far?.id;
      if (id) claudeTabs.isSession(n.key, id);
      if (!s.asks) stuck.delete(n.key);
      else if (stuck.get(n.key)?.why !== s.why) stuck.set(n.key, { title: n.title, since: Date.now(), why: s.why });
    }
    if (all.length) ctx.emit("tab-says", undefined);
  };
  /** The person was quicker, or closed the tab: it is not waited for any more. */
  const waitsNoMore = (key: string): boolean => {
    const was = awaited.get(key);
    if (!was) return false;
    awaited.delete(key);
    void api.ptyKill(was.tab).catch(() => {});
    // The line may break again before it is up.
    lines.set(key, { n: 0, worked: was.works, short: 0, waits: false });
    return true;
  };
  ctx.on("tab-told", (key) => claudeTabs?.isRunning(key) && waitsNoMore(key) && stuck.delete(key));
  const restored = restoreTabs()
    .catch((e: unknown) => {
      void log("error", "restore: " + errText(e));
      ctx.toast("Could not show the terminals that are still running: " + errLine(e), "error");
    })
    .then(() => frontBefore.placed(activeClaudeKey));

  ctx.on("editor-tabs", (n) => layout.setEditorVisible(n > 0));

  /** One of the tabs, here or in the terminal panel. */
  const goToTab = (key: string) => {
    if (claudeTabs?.activate(key)) return;
    layout.setShellVisible(true);
    shellTabs?.activate(key);
  };
  const top = mountTop(layout.hereEl, layout.countsEl, ctx, {
    front: () => claudeTabs?.front() ?? null,
    about(key) {
      const rec = tabRecs.get(key);
      if (!rec) return null;
      const bridge = rec.session?.live?.bridgeSessionId;
      return {
        account: rec.session?.profileName || rec.account || "",
        machine: machineName(rec.machine),
        path: rec.cwd,
        shown: shortPath(rec.cwd, homeOf(rec.machine, () => top.look())),
        remote: rec.session && bridge ? { session: rec.session, bridge } : null,
      };
    },
    back: () => claudeTabs?.backTo() ?? null,
    goBack: () => claudeTabs?.goBack(),
    here() {
      const f = claudeTabs?.front();
      if (f?.kind !== "tab") return { pty: null, key: f?.kind === "place" && f.name === "agents" ? ROOM : null };
      const rec = tabRecs.get(f.key);
      return { pty: f.pty, key: rec?.session ? keyOf(rec.machine, rec.session.sessionId) : null };
    },
    waiting: () => sessions?.needs() ?? [],
    news: () => [...(claudeTabs?.news() ?? []), ...(shellTabs?.news() ?? [])],
    goTo: goToTab,
    seen: () => document.hasFocus() && layout.claudeEl.offsetParent !== null,
  });
  // A file or the sidebar takes its place, or gives it back.
  new ResizeObserver(top.look).observe(layout.claudeEl);
  const brokeAt = new Map<string, number[]>();
  /** The Claude of a tab broke down: the same session goes on, three times in ten minutes at most. */
  const bringBack = async (key: string, worked: boolean, sure: boolean, unseen: boolean): Promise<void> => {
    const rec = tabRecs.get(key);
    const id = claudeTabs?.sessionOf(key) ?? rec?.session?.sessionId;
    if (!rec || !id) return;
    const title = rec.session?.title ?? "The session";
    const times = (brokeAt.get(id) ?? []).filter((t) => Date.now() - t < 600_000);
    if (times.length >= 3) return ctx.toast(`"${title}" broke down three times in ten minutes. Press Enter in its tab to try again.`, "error");
    const here = rec.machine === "local";
    // Another machine may have started again and is bringing its sessions back itself.
    for (let i = 0; i < (here ? 1 : 12); i++) {
      await new Promise((r) => window.setTimeout(r, 3000));
      if (!claudeTabs?.has(key) || claudeTabs.isRunning(key)) return;
      try {
        const live = (await api.listSessions(rec.machine)).find((r) => r.sessionId === id && r.live)?.live;
        if (!live) {
          if (here || i >= 5) break;
          continue;
        }
        const host = terminalOf(await api.ptyRunning(rec.machine), { sessionId: id, pid: live.pid });
        if (!host) return; // it runs outside Tether now
        return await showTerminal(rec.machine, host, key);
      } catch {
        /* not reachable yet */
      }
    }
    if (!claudeTabs?.has(key) || claudeTabs.isRunning(key)) return;
    if (unseen && worked) ctx.toast(`"${title}" ended on ${machineName(rec.machine)} while it could not be reached. Press Enter in its tab to go on with it.`);
    if (!sure) return;
    brokeAt.set(id, [...times, Date.now()]);
    claudeTabs.revive(key, worked ? goOn.trim() : null);
    ctx.toast(`"${title}" broke down and is back.`);
  };
  /** Tabs whose line broke: how often it was tried, whether it was at work, and how often it ended at once although the line was there. */
  const lines = new Map<string, { n: number; worked: boolean; short: number; waits: boolean }>();
  /** The same session again once the line of ssh is back, however long that takes. Nothing is ended over there. */
  const lineBack = async (key: string, worked: boolean, long: boolean): Promise<void> => {
    const rec = tabRecs.get(key);
    const id = claudeTabs?.sessionOf(key) ?? rec?.far?.id ?? rec?.session?.sessionId;
    const had = lines.get(key);
    // One that never came up is the person's to look at.
    if (!rec || !id || had?.waits || (!long && !had)) return;
    const at = long ? { n: 0, worked, short: 0, waits: true } : { n: had!.n + 1, worked: worked || had!.worked, short: had!.short + 1, waits: true };
    lines.set(key, at);
    const title = rec.session?.title ?? "The session";
    const there = machineName(rec.machine);
    const need = (why: string) => {
      stuck.set(key, { title, since: Date.now(), why });
      ctx.emit("tab-says", undefined);
    };
    if (at.short >= 3) {
      lines.delete(key);
      return need(`It ended three times in a row right after it was started again on ${there}. Press Enter in its tab to try once more.`);
    }
    if (long) ctx.toast(`The line to ${there} broke. "${title}" goes on by itself when it is back.`);
    let row: SessionInfo | undefined;
    const free = await untilFree({
      async look() {
        try {
          row = (await api.listSessions(rec.machine)).find((r) => r.sessionId === id);
          return row?.live ? "runs" : "free";
        } catch {
          return "away";
        }
      },
      waits: () => tabRecs.get(key) === rec && !!claudeTabs?.has(key) && !claudeTabs.isRunning(key),
      stuck: () => need(`Its old Claude still runs on ${there}, and a second one beside it would disturb it. It goes on here when that one has ended. You can end it there${row?.live ? ` (process ${row.live.pid})` : ""}, or close this tab.`),
      sleep: (ms) => new Promise((r) => window.setTimeout(r, ms)),
      now: Date.now,
    }, at.n);
    at.waits = false;
    if (stuck.delete(key)) ctx.emit("tab-says", undefined);
    if (!free) return void lines.delete(key);
    // Another process may have that number since.
    delete rec.far?.pid;
    // Without a conversation there is nothing to go on with, and it begins as it did before.
    if (row) claudeTabs?.isSession(key, id);
    claudeTabs?.revive(key, row && at.worked ? goOn.trim() : null);
    ctx.toast(`The line to ${there} is back, and "${title}" too.`);
  };
  ctx.on("tab-broke", (b) => void (b.line ? lineBack(b.key, b.worked, b.sure) : bringBack(b.key, b.worked, b.sure, b.unseen)));
  ctx.on("tab-gone", (key) => {
    waitsNoMore(key);
    lines.delete(key);
    if (stuck.delete(key)) ctx.emit("tab-says", undefined);
  });
  ctx.on("rename-tab", (key) => {
    const s = tabRecs.get(key)?.session;
    if (s) ctx.emit("rename-session", s);
    else ctx.toast("This session is not in the list yet. Write to it first, then name it.", "hint");
  });

  const setTheme = (to: Theme) => {
    theme = to;
    document.documentElement.dataset.theme = theme;
    ctx.emit("theme", theme);
  };
  /** null: as the system has it, now and whenever it changes. */
  const chooseTheme = (to: Theme | null) => {
    putOwn([{ kind: "choice", key: "theme", value: to }]);
    setTheme(to ?? systemTheme());
  };
  onSystemTheme(() => mine().theme === null && setTheme(systemTheme()));

  /** Draws what is kept now: the text only when its size is another one. */
  const drawLook = () => {
    const had = look();
    const to = mine().here;
    if (HERE.every((k) => had[k] === to[k])) return;
    lookAgain(to);
    if (had.size !== to.size || had.apart !== to.apart) {
      layout.textChanged();
      ctx.emit("text-size", undefined);
    }
    ctx.emit("theme", theme);
  };
  const changeLook = (to: Partial<Here>) => {
    putOwn(Object.entries(to).map(([key, value]) => ({ kind: "here", key, value })));
    drawLook();
  };
  /** Larger, smaller, or as usual: of the web page that has the keyboard, else of all. */
  const changeSize = (step: Step) => {
    const at = focusedPane();
    if ((at === null || at === "claude") && sizePage(step)) return;
    changeLook({ size: nextSize(look().size, step) });
  };
  onContrast(() => {
    putLook();
    ctx.emit("theme", theme);
  });
  followOwn((text) => ctx.toast(text, "error"));
  onOwn(() => ctx.emit("choices-moved", undefined));
  // What other computers changed in the settings here. Those from before are in the list already.
  let told: number | null = null;
  const tellChanges = () =>
    api.settingsChanges().then((all) => {
      for (const c of all) {
        if (told === null) messages.earlier(c.text, c.at);
        else if (c.at > told) messages.say(c.text);
      }
      told = all.at(-1)?.at ?? told ?? 0;
    }).catch((e: unknown) => void log("error", "changes of the settings: " + errText(e)));
  void tellChanges();
  let notes: NotesShare[] | null = null;
  const tellNotes = async () => {
    const now = await api.notesAbout();
    for (const text of newsOf(notes, now)) ctx.toast(text);
    notes = now;
  };
  void listen("tether://notes", () => void tellNotes().catch((e: unknown) => log("error", "notes: " + errText(e))));
  void listen("tether://own", tellChanges).catch((e: unknown) => void log("error", "listen settings: " + errText(e)));
  onOwn(() => {
    // Chosen in a terminal, or on another computer.
    const to = mine().theme ?? systemTheme();
    drawLook();
    if (to !== theme) setTheme(to);
    ctx.emit("menu-moved", undefined);
  });

  const toggleShell = () => {
    if (layout.shellVisible()) {
      const had = layout.shellEl.contains(document.activeElement);
      layout.setShellVisible(false);
      // The hidden terminal must not keep the keyboard, and one that did not have it takes none away.
      if (who().person && claudeTabs && (claudeTabs.count() > 0 || claudeTabs.fixedInFront())) claudeTabs.focus();
      else if (had) (document.activeElement as HTMLElement | null)?.blur();
      return;
    }
    if (!shellTabs) {
      ctx.toast("The shell panel is not available", "error");
      return;
    }
    layout.setShellVisible(true);
    if (shellTabs.count() > 0) {
      shellTabs.focus();
      return;
    }
    if (workspace) {
      shellTabs.open(workspace.machine, workspace.root);
      return;
    }
    const go = asNow();
    api.fsHome("local").then(
      (home) => {
        if (shellTabs && shellTabs.count() === 0) go(() => shellTabs?.open("local", home));
      },
      (e) => ctx.toast("Could not open a shell: " + errLine(e), "error"),
    );
  };

  layout.onToggleShell(toggleShell);
  layout.goBtn.addEventListener("click", () => ctx.command("go"));
  layout.settingsBtn.addEventListener("click", () => ctx.command("settings"));
  layout.onRoom((show) => show === "claude" && claudeTabs?.focus());

  // ---- closing a tab, quitting -------------------------------------------

  const focusedPane = (): Pane | null => {
    // A web page is a view of its own: while it has the keyboard, this document still names what had it before.
    if (!document.hasFocus() && claudeTabs?.pageInFront()) return "claude";
    const a = document.activeElement;
    if (!a || a === document.body) return null;
    if (layout.editorEl.contains(a)) return "editor";
    if (layout.shellEl.contains(a)) return "shell";
    if (layout.claudeEl.contains(a)) return "claude";
    return null;
  };

  /** On the persona's page the next part is its own terminal, and back. */
  const ownPart = (): HTMLElement | null => {
    const own = [...(document.activeElement?.closest(".psn-root")?.querySelectorAll<HTMLElement>("[data-key=part]") ?? [])].find((e) => e.offsetParent);
    return own ?? null;
  };
  const line = () => layout.sessionsEl.querySelector<HTMLElement>('[data-line][tabindex="0"]') ?? [...layout.sessionsEl.querySelectorAll<HTMLElement>(".ses-search, .idea-open")].find((el) => el.offsetParent) ?? null;
  const partAfter = (): Part | null => {
    const page = !!claudeTabs?.pageInFront();
    const at = document.activeElement;
    const part = focusedPane() ?? (at && at !== document.body && layout.sessionsEl.contains(at) ? "sidebar" : null);
    const seen = (el: HTMLElement | null) => !!el?.offsetParent;
    return nextPart(
      [
        // A web page takes the keyboard with a click only.
        ...(claudeTabs && !page && (claudeTabs.count() > 0 || claudeTabs.fixedInFront()) && seen(layout.claudeEl) ? (["claude"] as const) : []),
        ...(editor && editor.count() > 0 && seen(layout.editorEl) ? (["editor"] as const) : []),
        ...(seen(line()) ? (["sidebar"] as const) : []),
        ...(shellTabs && shellTabs.count() > 0 && layout.shellVisible() ? (["shell"] as const) : []),
      ],
      part,
    );
  };
  /** The keyboard goes on to the next part of the window that is on screen. */
  const toNextPart = () => {
    const own = ownPart();
    if (own) return asNow()(() => own.click());
    const inPage = !!claudeTabs?.pageInFront() && !document.hasFocus();
    const next = partAfter();
    if (!next) return;
    const go = asNow();
    // The browser marks what Tab reaches, and not always what a key of ours gives the keyboard to.
    const reach = (el: HTMLElement | null) => {
      el?.classList.add("is-reached");
      el?.addEventListener("blur", () => el.classList.remove("is-reached"), { once: true });
      el?.focus();
    };
    const give = () => (next === "claude" ? claudeTabs?.focus() : next === "editor" ? editor?.focus() : next === "shell" ? shellTabs?.focus() : reach(line()));
    // The page stays in front, so the window has to take the keyboard from it first.
    if (inPage) void getCurrentWebview().setFocus().then(() => go(give), (e: unknown) => void log("error", "keyboard from the page: " + errText(e)));
    else give();
  };
  const stepTab = (by: 1 | -1) => {
    const at = focusedPane();
    if (at === "shell") shellTabs?.step(by);
    else if (at === "editor") editor?.step(by);
    else claudeTabs?.step(by);
  };
  const canStep = (): boolean => {
    const at = focusedPane();
    return (at === "shell" ? shellTabs?.canStep() : at === "editor" ? (editor?.count() ?? 0) > 1 : claudeTabs?.canStep()) ?? false;
  };
  /** What finds in the part in front; null where nothing can. */
  const finder = (): (() => void) | null => {
    const at = focusedPane();
    if (at === "editor") return editor?.find() ?? null;
    if (at === "shell") return shellTabs?.count() ? () => shellTabs?.find() : null;
    return claudeTabs?.frontTab() ? () => void (talk?.now()?.find() || claudeTabs?.find()) : null;
  };

  /** Where a tab would close now. */
  const toClose = (): Pane | null => {
    for (const pane of closeOrder(focusedPane())) {
      // It cannot be closed, and nothing behind it either.
      if (pane === "claude" && claudeTabs?.fixedInFront()) return null;
      if (pane === "claude" && claudeTabs && claudeTabs.count() > 0) return pane;
      if (pane === "editor" && editor && editor.count() > 0) return pane;
      if (pane === "shell" && shellTabs && shellTabs.count() > 0 && layout.shellVisible()) return pane;
    }
    return null;
  };

  let lastCloseAt = 0;
  /** Cmd+W: close the focused tab. Terminal tabs ask while running, editor tabs while unsaved. */
  const closeFocusedTab = () => {
    const now = Date.now();
    if (now - lastCloseAt < CLOSE_REQUEST_GAP_MS) return;
    lastCloseAt = now;
    const pane = toClose();
    if (pane === "claude") void claudeTabs?.requestCloseActive();
    else if (pane === "editor") void editor?.closeActive();
    else if (pane === "shell") void shellTabs?.requestCloseActive();
  };

  let quitAsking = false;
  /** Every way out (Cmd+Q, the menu, the red button) ends here: ask once, naming what would be lost. */
  const requestQuit = async (): Promise<void> => {
    // Claiming tells the backend the page has the request; a request left unclaimed
    // (this throws first, or the page is busy) gets the native question instead.
    if (quitAsking) {
      await api.appQuitClaim();
      return;
    }
    // also what runs without a tab here, or is shown on another device now
    const live = await api.ptyLive().catch((): string[] => []);
    const question = quitQuestion({
      persona: await persona?.busy(),
      elsewhere: live.filter((id) => !claudeTabs?.runs(id) && !shellTabs?.runs(id)).length,
      claude: claudeTabs ? claudeTabs.runningCount() : 0,
      shell: shellTabs ? shellTabs.runningCount() : 0,
      dirty: editor ? editor.dirtyCount() : 0,
    });
    quitAsking = true;
    try {
      if (!(await api.appQuitClaim())) return;
      if (question?.running) {
        const pick = await ctx.choose(question.text, {
          title: "Quit Tether?",
          choices: [
            { id: "stop", label: "Stop and quit" },
            { id: "keep", label: "Keep running and quit", primary: true },
          ],
        });
        if (!pick) return;
        if (pick === "keep") {
          try {
            await api.appQuitKeep();
          } catch (e) {
            claudeTabs?.reattach();
            shellTabs?.reattach();
            ctx.toast("Tether did not quit, and nothing was stopped: " + errLine(e), "error");
          }
          return;
        }
      } else if (question) {
        if (!(await ctx.confirm(question.text, { title: "Quit Tether?", okLabel: "Quit", cancelLabel: "Cancel", kind: "warning" }))) return;
      }
    } finally {
      quitAsking = false;
    }
    await api.appExit(0);
  };

  const onAppEvent = (name: string, fn: () => void) => {
    listen(name, () => {
      try {
        fn();
      } catch (e) {
        void log("error", name + ": " + errText(e));
      }
    }).catch((e: unknown) => void log("error", "listen " + name + ": " + errText(e)));
  };
  // a click on the mark at the top of the screen
  listen<string>("tether://show-terminal", (e) => {
    const n = readNote(e.payload);
    byMenu(() => (n?.pane === "claude" ? claudeTabs?.activate(n.key) : n && layout.setShellVisible(true)));
  }).catch((e: unknown) => void log("error", "listen show-terminal: " + errText(e)));
  onAppEvent("tether://show-questions", () => byMenu(() => layout.showLower("shelf")));
  listen<string>("tether://came-back", (e) => void restored.then(() => cameBack(e.payload)).catch((x: unknown) => void log("error", "came back: " + errText(x)))).catch((e: unknown) => void log("error", "listen came-back: " + errText(e)));
  // Also asked for at the start: some are given up before this page is there.
  const notBack = () => void api.notBack().then(async (told) => {
    told.lines.forEach((line) => ctx.toast(line, "error"));
    await restored;
    showStanding(told.stands);
  }).catch((e: unknown) => void log("error", "not back: " + errText(e)));
  onAppEvent("tether://not-back", notBack);
  notBack();
  oldCopies.tell = (machine, path, changed) => ctx.toast(oldCopyText(machineName(machine), path, changed), "hint");
  listen<string>("tether://not-carried", (e) => ctx.toast("A session at its limit could not go on by itself: " + e.payload, "error")).catch((e: unknown) => void log("error", "listen not-carried: " + errText(e)));
  listen<{ id: string; why: string | null }>("tether://far-needs", ({ payload: { id, why } }) => {
    if (why === farNeeds.get(id)?.why) return;
    if (why === null) farNeeds.delete(id);
    else farNeeds.set(id, { since: Date.now(), why });
    ctx.emit("tab-says", undefined);
  }).catch((e: unknown) => void log("error", "listen far-needs: " + errText(e)));
  listen<Doing & { id: string }>("tether://doing", ({ payload: { id, ...doing } }) => claudeTabs?.setDoing(id, doing)).catch((e: unknown) => void log("error", "listen doing: " + errText(e)));
  // from the menu bar, or its key on a Mac
  listen<string>("tether://command", ({ payload: id }) => {
    if (isCommand(id)) run(id, "menu");
  }).catch((e: unknown) => void log("error", "listen command: " + errText(e)));
  listen<typeof missed>("tether://missed", ({ payload }) => {
    missed = payload;
    ctx.emit("tab-says", undefined);
  }).catch((e: unknown) => void log("error", "listen missed: " + errText(e)));
  onAppEvent("tether://update-ready", () => void updates?.look());
  onAppEvent("tether://update-check", () => byMenu(() => void updates?.check()));
  onAppEvent("tether://quit-requested", () => {
    byMenu(requestQuit).catch((e: unknown) => void log("error", "quit: " + errText(e)));
  });

  // ---- commands: the keys and the menu -----------------------------------

  const openGoHere = () => {
    const [on, off] = [ticks(), cannot()];
    openGo(ctx, {
      machines: () => sessions?.data.machines() ?? [],
      needs: () => sessions?.needs() ?? [],
      news: () => [...(claudeTabs?.news() ?? []), ...(shellTabs?.news() ?? [])],
      tabs() {
        const own = (claudeTabs?.list() ?? []).map((t) => {
          const rec = tabRecs.get(t.key);
          return { ...t, session: rec?.session ? keyOf(rec.machine, rec.session.sessionId) : null };
        });
        return [...own, ...(shellTabs?.list() ?? []).map((t) => ({ ...t, session: null, before: false, front: t.front && !own.length }))];
      },
      sessions: () => sessions?.all() ?? [],
      lines: (s) => sessions?.lines(s) ?? [],
      files() {
        const { files, active } = editor?.files() ?? { files: [], active: -1 };
        return [...files.filter((_, i) => i !== active), ...files.slice(Math.max(0, active), active + 1)].map((f) => ({ ...f, open: true })).concat((fileTree?.files() ?? []).map((f) => ({ ...f, open: false })));
      },
      commands: () => IDS.filter((id) => !off[id]).map((id) => ({ id, on: on[id] ?? null })),
      showTab: goToTab,
      showFolder(at) {
        ctx.setWorkspace(at);
        layout.showLower("files");
      },
      newSessionIn: (at) => sessions?.newSessionIn(at),
    });
  };

  const does: Record<CommandId, () => void> = {
    new: () => void openIdea(ctx).catch((e: unknown) => ctx.toast("Could not start: " + errText(e), "error")),
    "new-session": () => sessions?.newSession(),
    "new-terminal": () => ctx.openShell(workspace?.machine ?? "local", workspace?.root ?? "~"),
    "save-pdf": () => editor?.pdf()?.(),
    close: closeFocusedTab,
    find: () => finder()?.(),
    sidebar: () => layout.toggleSidebar(),
    panel: toggleShell,
    // The other face of the session in front. From everywhere else this leads to the persona.
    face: () => (talk?.now() && claudeTabs?.frontTab() ? talk.now()?.toggle() : persona?.toggle()),
    projects: () => persona?.toggle(),
    "text-larger": () => changeSize(1),
    "text-smaller": () => changeSize(-1),
    "text-usual": () => changeSize(0),
    settings: () => ctx.settings(),
    "size-90": () => changeLook({ size: 90 }),
    "size-100": () => changeLook({ size: 100 }),
    "size-110": () => changeLook({ size: 110 }),
    "size-125": () => changeLook({ size: 125 }),
    "size-150": () => changeLook({ size: 150 }),
    "size-175": () => changeLook({ size: 175 }),
    "size-200": () => changeLook({ size: 200 }),
    "files-larger": () => look().apart < MOST_APART && changeLook({ apart: look().apart + 1 }),
    "files-smaller": () => look().apart > -MOST_APART && changeLook({ apart: look().apart - 1 }),
    "theme-system": () => chooseTheme(null),
    "theme-light": () => chooseTheme("light"),
    "theme-dark": () => chooseTheme("dark"),
    contrast: () => changeLook({ contrast: !look().contrast }),
    "terminal-dark": () => changeLook({ "terminal-dark": !look()["terminal-dark"] }),
    "colours-before": () => changeLook({ "colours-before": !look()["colours-before"] }),
    "cursor-blinks": () => changeLook({ "cursor-blinks": !look()["cursor-blinks"] }),
    calm: () => changeLook({ calm: !look().calm }),
    pages: () => talk?.ask(),
    "machine-add": () => sessions?.addMachine(),
    "machines-check": () => openCheckDialog(ctx),
    "same-settings": () => openOwnDialog(ctx),
    phone: () => void openPhoneDialog(ctx),
    room: () => agents?.show(),
    "memory-map": () => void openMind(ctx),
    go: openGoHere,
    "needs-you": () => top.nextNeed(),
    back: () => claudeTabs?.goBack(),
    part: toNextPart,
    "tab-next": () => stepTab(1),
    "tab-previous": () => stepTab(-1),
    "tab-1": () => claudeTabs?.goTo(0),
    "tab-2": () => claudeTabs?.goTo(1),
    "tab-3": () => claudeTabs?.goTo(2),
    "tab-4": () => claudeTabs?.goTo(3),
    "tab-5": () => claudeTabs?.goTo(4),
    "tab-6": () => claudeTabs?.goTo(5),
    "tab-7": () => claudeTabs?.goTo(6),
    "tab-8": () => claudeTabs?.goTo(7),
    "tab-9": () => claudeTabs?.goTo(8),
  };
  /** The ones with a tick, and whether they have it. */
  const ticks = (): Partial<Record<CommandId, boolean>> => {
    const now = look();
    const system = mine().theme === null;
    const asks = systemAsks();
    return {
      "theme-system": system,
      "theme-light": !system && theme === "light",
      "theme-dark": !system && theme === "dark",
      contrast: now.contrast || asks.contrast,
      "terminal-dark": now["terminal-dark"],
      "colours-before": now["colours-before"],
      "cursor-blinks": now["cursor-blinks"],
      calm: now.calm || asks.calm,
      pages: talk?.on ?? false,
      ...Object.fromEntries(SIZES.map((s) => ["size-" + s, s === now.size])),
    };
  };
  /** Those that could do nothing now. All others always can. */
  const cannot = (): Partial<Record<CommandId, boolean>> => {
    const { size, apart } = look();
    // It may have a size of its own.
    const page = !!claudeTabs?.pageInFront();
    const tabs = claudeTabs?.count() ?? 0;
    return {
      "new-terminal": !shellTabs,
      panel: !shellTabs,
      "save-pdf": !editor?.pdf(),
      close: !toClose(),
      find: !finder(),
      projects: !persona,
      "text-larger": !page && nextSize(size, 1) === size,
      "text-smaller": !page && nextSize(size, -1) === size,
      "text-usual": !page && size === 100,
      ...systemAsks(),
      "files-larger": apart >= MOST_APART,
      "files-smaller": apart <= -MOST_APART,
      pages: !talk,
      phone: !IS_MAC,
      settings: !sessions,
      back: !claudeTabs?.canGoBack(),
      part: !ownPart() && !partAfter(),
      "tab-next": !canStep(),
      "tab-previous": !canStep(),
      ...Object.fromEntries(IDS.filter((id) => /^tab-\d$/.test(id)).map((id) => [id, Number(id.slice(4)) > tabs])),
    };
  };
  const settingsHost = ({ data }: NonNullable<typeof sessions>): SettingsHost => ({
    data,
    ticks,
    cannot,
    sessions: claudeTabs,
    terminals: shellTabs,
    apps,
    project: () => fileTree?.project() ?? null,
    update: () => void updates?.check(),
  });
  const bar = mountMenuBar(
    () => {
      const [on, off] = [ticks(), cannot()];
      // A dialog has the keyboard, and nothing else is done while it is up.
      return IDS.map((id) => ({ id, on: on[id] ?? null, can: !isModalOpen() && !off[id] }));
    },
    api.menuShow,
    (e) => void log("error", "menu: " + errText(e)),
  );
  for (const ev of ["theme", "text-size", "tab-front", "page-active", "editor-tabs", "menu-moved"] as const) ctx.on(ev, bar.look);

  const once = new Once();
  /** One press can come both ways, and counts once. */
  const run = (id: CommandId, way: "key" | "menu") => {
    // a dialog has the keyboard
    if (!once.first(way, id, performance.now())) return;
    const go = () => !isModalOpen() && does[id]();
    if (way === "menu") {
      bar.pressed(id);
      byMenu(go);
    } else go();
    bar.look();
  };

  // ---- window-level guards -----------------------------------------------

  window.addEventListener(
    "keydown",
    (e) => {
      // a dialog has the keyboard
      if (isModalOpen()) return;
      const id = commandOf(e, IS_MAC);
      if (!id) return;
      e.preventDefault();
      e.stopPropagation();
      if (!e.repeat) run(id, "key");
    },
    true,
  );

  // A file dropped outside a drop target must never be loaded into the app window in
  // place of the app: the terminals would keep running unseen.
  const guardFileDrop = (e: DragEvent) => {
    if (e.dataTransfer && Array.from(e.dataTransfer.types).includes("Files")) e.preventDefault();
  };
  window.addEventListener("dragover", guardFileDrop);
  window.addEventListener("drop", guardFileDrop);

  // The web view's own menu offers Reload, which would lose unsaved edits. Only editable
  // text keeps it (copy, paste, look up): not an editor's gutters or panels. xterm moves
  // its textarea under the pointer on a right-click.
  window.addEventListener("contextmenu", (e) => {
    const t = e.target instanceof Element ? e.target : null;
    if (!t?.closest("input, textarea, [contenteditable=true], .cm-content, .xterm")) e.preventDefault();
  });

  noUnseen();

  const editorForSmoke = { count: () => (editor ? editor.count() : 0) };
  void restored.then(() => finish({ ctx, claude: claudeTabs, shell: shellTabs, editor: editorForSmoke, hush: messages.empty, said: () => messages.since(0) }));
}

async function finish(handles: SmokeHandles): Promise<void> {
  performance.mark("ready");
  await log("info", "ready");
  await api.updateShown().catch((e: unknown) => log("error", "update: " + errText(e)));
  let mode: string | null = null;
  try {
    mode = await api.appEnv("TETHER_SMOKE");
  } catch {
    mode = null;
  }
  if (!mode) return;
  // From here on no native dialog: an unattended run could not answer one. The checks
  // install their own answers with ctx.scriptDialogs; until then every question is declined.
  handles.ctx.scriptDialogs({});
  await runSmoke(mode, handles);
}

document.documentElement.dataset.theme = initialTheme();
putLook();
loadOwn().then(start).catch((e: unknown) => {
  void log("error", "startup failed: " + errText(e));
  const pre = document.createElement("pre");
  pre.style.cssText = "padding:1.6rem;white-space:pre-wrap;user-select:text";
  pre.textContent = "Tether failed to start\n\n" + errText(e);
  document.body.appendChild(pre);
});
