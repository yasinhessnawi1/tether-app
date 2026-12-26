// The Remote list: the accounts, each of whose claude.ai pages opens in a tab (see pages.ts).
// From the session in the URL of the page in front it finds the folder for the file tree.
import { machineName, placeText } from "../names";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api } from "../api";
import type { BridgeEntry, Machine, Profile, SessionInfo } from "../api";
import type { AppCtx, PageInfo, Workspace } from "../ctx";
import { h } from "../dom";
import { byUse } from "../sessions/pure";
import { errText } from "../sessions/modal";
import { openMenu, type MenuItem } from "../ui/menu";
import { setSign, sign } from "../ui/icons";
import { quoted } from "../ui/messages-pure";
import { signOf, statusFacts } from "../ui/signs";
import {
  CLAUDE_CODE_HOME,
  PLACES,
  SIGN_IN_HINT,
  claudeCodeUrl,
  findBridge,
  notFoundText,
  remoteSessions,
  sameBridge,
  sessionIdFromUrl,
  signInState,
  awayHost,
  teleportArgs,
  viewAccountFor,
} from "./pure";
import { HERE } from "../platform";
import { asNow } from "../ui/who";

const LS_ACCOUNT = "tether.remote.account";
const LS_READY = "tether.remote.ready";
/** A page of Claude Code this many looks in a row counts as signed in (a redirect to the login passes by). */
const READY_AFTER = 3;
const MAP_FRESH_MS = 20_000;

export interface RemoteData {
  machines(): Machine[];
  profiles(machine: string): Profile[] | null;
  /** Those of every machine. */
  sessions(): SessionInfo[];
  title(s: SessionInfo): string;
  menu(s: SessionInfo, x: number, y: number): void;
  /** Open the dialog in which a machine is added. */
  addMachine(): void;
}

export interface RemotePane {
  /** What the sessions panel shows while the Remote tab is on. */
  el: HTMLElement;
  enter(): void;
  leave(): void;
  /** The accounts or machines may have changed. */
  update(): void;
  /** Can this session's page be shown in its account's view (it is signed in there)? */
  accountFor(s: SessionInfo): Profile | null;
  /** Show one session's page in that account's view. */
  open(account: Profile, bridgeSessionId: string): void;
  /** Accounts on this Mac that are signed in to claude.ai here. */
  signedIn(): Profile[];
  /** Show a claude.ai page in that account's view. */
  openPage(account: Profile, url: string): void;
}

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

export function mountRemotePane(ctx: AppCtx, data: RemoteData): RemotePane {
  let active = false;
  let account: string | null = lsGet(LS_ACCOUNT); // the config dir
  let ready = new Set<string>();
  try {
    const v: unknown = JSON.parse(lsGet(LS_READY) ?? "[]");
    if (Array.isArray(v)) ready = new Set(v.filter((x): x is string => typeof x === "string"));
  } catch {
    /* start empty */
  }
  let url: string | null = null;
  let inLooks = 0;
  let sessionId: string | null = null;
  let before: Workspace | null = null; // the file tree's folder when the tab was entered
  let moved = false; // the tree has been pointed at a Remote session
  let lookup = 0;
  let page: PageInfo | null = null; // the page tab in front, if one is
  let wantPage = false; // Remote was chosen before the accounts were known
  const maps = new Map<string, { at: number; entries: BridgeEntry[] }>();

  const accountsEl = h("div", { class: "rem-accounts", role: "group" });
  accountsEl.setAttribute("aria-label", "Account");
  const button = (label: string, title: string, run: () => void) => {
    const b = h("button", { class: "ses-btn ses-small", type: "button", title }, label);
    b.addEventListener("click", run);
    return b;
  };
  const stateEl = h("div", { class: "ses-hint" });
  const whereEl = h("div", { class: "ses-hint" });
  const errorEl = h("div", { class: "ses-error" });
  errorEl.style.display = "none";
  const blockedText = h("span", { class: "ses-error-text" });
  let blockedUrl = "";
  const blockedEl = h(
    "div",
    { class: "rem-blocked" },
    blockedText,
    button("Open in browser", "Open this link in the system browser", () => {
      openUrl(blockedUrl).catch((e) => showError("Could not open the link: " + errText(e)));
      blockedEl.style.display = "none";
    }),
    button("Back to claude.ai", "Go back to this account's Claude Code page", () => {
      blockedEl.style.display = "none";
      go(CLAUDE_CODE_HOME);
    }),
  );
  blockedEl.style.display = "none";
  const el = h(
    "div",
    { class: "rem-panel" },
    accountsEl,
    h(
      "div",
      { class: "rem-buttons" },
      button("New tab", "Another page of this account, beside the ones that are open", () => {
        const p = current();
        if (p) openFor(p, undefined, true);
      }),
      button("All sessions", "Go to the list of this account's Remote Control and cloud sessions", () => go(CLAUDE_CODE_HOME)),
      button("Open in browser", "Open this page in the system browser", () => {
        openUrl(url && signInState(url) === "in" ? url : CLAUDE_CODE_HOME).catch((e) => showError("Could not open the browser: " + errText(e)));
      }),
    ),
    stateEl,
    whereEl,
    errorEl,
    blockedEl,
    h("div", { class: "ses-hint" }, SIGN_IN_HINT),
  );

  const showError = (text: string | null) => {
    errorEl.textContent = text ?? "";
    errorEl.style.display = text ? "" : "none";
  };
  const locals = (): Profile[] => data.profiles("local") ?? [];
  const current = (): Profile | null => locals().find((p) => p.configDir === account) ?? null;

  const openFor = (p: Profile, to?: string, fresh = false) => ctx.emit("page-open", { configDir: p.configDir, name: p.name, url: to, fresh });
  /** Every part of claude.ai in a tab of this account; the browser has a sign-in of its own. */
  const placesOf = (p: Profile): MenuItem[] => [
    ...PLACES.map(({ label, url }) => ({ label, action: () => openFor(p, url, true) })),
    {
      label: "Open in your browser",
      separatorBefore: true,
      action: () => void openUrl("https://claude.ai").catch((e: unknown) => ctx.toast("Could not open the browser: " + errText(e), "error")),
    },
  ];

  /** The page in front goes there; without one, the account gets one. */
  const go = (to: string) => {
    if (page) ctx.emit("page-go", to);
    else {
      const p = current();
      if (p) openFor(p, to);
    }
  };

  // ---- the session in the URL, and its files ----
  const bridgeMap = async (machine: string, fresh: boolean): Promise<BridgeEntry[]> => {
    const had = maps.get(machine);
    if (!fresh && had && Date.now() - had.at < MAP_FRESH_MS) return had.entries;
    const entries = await api.bridgeMap(machine);
    maps.set(machine, { at: Date.now(), entries });
    return entries;
  };

  const show = (e: BridgeEntry) => {
    whereEl.textContent = (e.live ? "Runs" : "Last ran") + (e.machine === "local" ? " on " + HERE : " on " + machineName(e.machine)) + " in " + e.cwd;
    ctx.setFileNotice(null);
    moved = true;
    ctx.setWorkspace({ machine: e.machine, root: e.cwd });
  };

  const bringHere = async (id: string) => {
    const p = current();
    if (!p) return;
    const go = asNow();
    const dir = await ctx.pickPath("folder", { title: "Folder to continue the cloud session in (a checkout of its repository)" });
    if (!dir) return;
    go(() => ctx.newSession({
      machine: "local",
      envConfigDir: p.envConfigDir,
      cwd: dir,
      title: "From claude.ai",
      args: teleportArgs(id),
      profileName: p.name,
    }));
  };

  const findFiles = async (id: string, fresh: boolean): Promise<void> => {
    const turn = ++lookup;
    const now = () => turn === lookup && page !== null;
    whereEl.textContent = "Looking for this session on your machines…";
    ctx.setFileNotice({ text: "Looking for this session on your machines…", actions: [] });
    const got: BridgeEntry[] = [];
    const unreachable: string[] = [];
    let live = false;
    await Promise.all(
      data.machines().map(async (m) => {
        try {
          got.push(...(await bridgeMap(m.id, fresh)).filter((e) => e.cwd !== ""));
        } catch {
          unreachable.push(m.label || m.id);
        }
        // a running host settles it: no need to wait for a machine that does not answer
        const hit = findBridge(got, id);
        if (now() && !live && hit?.live) {
          live = true;
          show(hit);
        }
      }),
    );
    if (!now()) return;
    const hit = findBridge(got, id);
    if (hit) {
      show(hit);
      return;
    }
    whereEl.textContent = "Not on a machine Tether knows";
    ctx.setFileNotice({
      text: notFoundText(unreachable),
      actions: [
        { id: "add-machine", label: "Add a machine", run: () => data.addMachine() },
        {
          id: "bring-here",
          label: "Bring it here",
          run: () => void bringHere(id).catch((e) => ctx.toast("Could not bring the session here: " + errText(e), "error")),
        },
        { id: "look-again", label: "Look again", run: () => void findFiles(id, true) },
      ],
    });
  };

  const onUrl = (p: Profile, next: string | null) => {
    url = next;
    const away = awayHost(next);
    if (away && next) {
      blockedUrl = next;
      blockedText.textContent = "This page is outside claude.ai: " + away;
      blockedText.title = next;
      blockedEl.style.display = "";
    } else if (next && blockedText.textContent?.startsWith("This page is outside")) {
      blockedEl.style.display = "none";
    }
    const state = signInState(next);
    inLooks = state === "in" ? inLooks + 1 : 0;
    const was = ready.has(p.configDir);
    if (state === "out") ready.delete(p.configDir);
    else if (inLooks >= READY_AFTER) ready.add(p.configDir);
    if (was !== ready.has(p.configDir)) {
      lsSet(LS_READY, JSON.stringify([...ready]));
      drawAccounts();
    }
    stateEl.textContent =
      state === "out" ? "Not signed in. Sign in on the page as " + (p.email ?? p.name) + "." : ready.has(p.configDir) ? "Signed in" : "Loading claude.ai…";
    el.setAttribute("data-state", state);
    const id = sessionIdFromUrl(next);
    if (id === sessionId || sameBridge(id, sessionId)) return;
    sessionId = id;
    markSession();
    if (id) void findFiles(id, false);
    else {
      lookup++;
      whereEl.textContent = "";
      ctx.setFileNotice(null);
    }
  };

  const forgetPage = () => {
    url = null;
    inLooks = 0;
    sessionId = null;
    markSession();
    lookup++;
    stateEl.textContent = "";
    whereEl.textContent = "";
    blockedEl.style.display = "none";
    showError(null);
    el.removeAttribute("data-state");
  };

  const select = (configDir: string) => {
    if (account === configDir) return;
    account = configDir;
    lsSet(LS_ACCOUNT, configDir);
    forgetPage();
    ctx.setFileNotice(null);
    drawAccounts();
  };

  /** One row per account: one click switches. The rows stay the same elements, so a click is never lost to a redraw. */
  function drawAccounts(): void {
    const ps = locals();
    const sig = JSON.stringify(ps.map((p) => [p.configDir, p.name, p.email]));
    if (accountsEl.getAttribute("data-sig") !== sig) {
      accountsEl.setAttribute("data-sig", sig);
      accountsEl.replaceChildren(
        ...ps.flatMap((p) => {
          const b = h(
            "button",
            { class: "rem-account", type: "button" },
            sign("closed"),
            h("span", { class: "ses-head-label" }, p.name),
            h("span", { class: "ses-head-sub" }, p.email ?? ""),
          );
          b.setAttribute("data-config", p.configDir);
          b.addEventListener("click", () => {
            openFor(p);
          });
          b.addEventListener("contextmenu", (e) => {
            e.preventDefault();
            openMenu(e.clientX, e.clientY, placesOf(p));
          });
          const under = h("div", { class: "rem-sessions", role: "group" });
          under.setAttribute("aria-label", "Sessions of " + p.name);
          under.setAttribute("data-of", p.configDir);
          return [b, under];
        }),
      );
    }
    accountsEl.querySelectorAll<HTMLElement>(".rem-account").forEach((b) => {
      const dir = b.getAttribute("data-config") ?? "";
      const p = ps.find((x) => x.configDir === dir);
      const on = dir === account;
      b.classList.toggle("rem-on", on);
      b.setAttribute("aria-pressed", String(on));
      const mark = b.querySelector<HTMLElement>(".sign");
      if (mark) setSign(mark, ready.has(dir) ? "ready" : "closed");
      b.title = [p?.name, p?.email, ready.has(dir) ? "Signed in to claude.ai here" : "Not signed in to claude.ai here yet", "Right-click for chats, projects and artifacts"].filter(Boolean).join("\n");
    });
  }

  /** The session of the page in front. */
  function markSession(): void {
    accountsEl.querySelectorAll<HTMLElement>(".rem-session").forEach((b) => b.classList.toggle("rem-on", sameBridge(b.getAttribute("data-bridge"), sessionId)));
  }

  /** Under each account what it runs with Remote Control on, on any machine. */
  function drawSessions(): void {
    const ps = locals();
    const on = remoteSessions(data.sessions()).sort((a, b) => byUse(a.session, b.session));
    accountsEl.querySelectorAll<HTMLElement>(".rem-sessions").forEach((el) => {
      const dir = el.getAttribute("data-of");
      const mine = on.filter(({ session: s }) => viewAccountFor(s, ps, data.profiles(s.machine) ?? [])?.configDir === dir);
      const sig = JSON.stringify(mine.map(({ session: s, bridge }) => [bridge, s.machine, s.sessionId, data.title(s), s.live?.status, placeText(s)]));
      if (el.getAttribute("data-sig") === sig) return;
      el.setAttribute("data-sig", sig);
      el.replaceChildren(
        ...mine.map(({ session: s, bridge }) => {
          const mark = signOf(statusFacts(s.live?.status));
          const b = h(
            "button",
            { class: "rem-session", type: "button", title: data.title(s) + "\n" + (mark === "needs" ? "Waiting for you" : mark === "work" ? "Working" : "Running") + " in " + s.cwd },
            sign(mark),
            h("span", { class: "ses-title" }, data.title(s)),
            h("span", { class: "ses-row-sub" }, placeText(s)),
          );
          b.setAttribute("data-bridge", bridge);
          b.addEventListener("click", () => {
            const p = locals().find((x) => x.configDir === dir);
            if (p) openFor(p, claudeCodeUrl(bridge));
          });
          b.addEventListener("contextmenu", (e) => {
            e.preventDefault();
            data.menu(s, e.clientX, e.clientY);
          });
          return b;
        }),
      );
    });
    markSession();
  }

  const update = () => {
    const ps = locals();
    if (ps.length && !current()) select((ps.find((p) => p.active) ?? ps[0]).configDir);
    drawAccounts();
    drawSessions();
    if (!ps.length) stateEl.textContent = data.profiles("local") ? "No accounts on " + HERE + "." : "Loading accounts…";
    if (wantPage && current()) {
      wantPage = false;
      openFor(current()!);
    }
  };

  ctx.on("page-active", (info) => {
    const next = info?.site ? null : info; // a web page is nothing to this panel
    if (next === page) return;
    if (next && !page) {
      before = ctx.getWorkspace();
      moved = false;
    }
    page = next;
    forgetPage();
    ctx.setFileNotice(null);
    el.setAttribute("data-page", next?.id ?? "");
    if (next) select(next.configDir);
    else if (moved && before) ctx.setWorkspace(before);
  });
  ctx.on("page-url", ({ page: at, url: next }) => {
    const p = current();
    if (page === at && p) onUrl(p, next);
  });
  void listen<[string, string]>("tether://remote-blocked", ({ payload }) => {
    if (!page || !/^https?:\/\//.test(payload[1])) return;
    blockedUrl = payload[1];
    blockedText.textContent = "Not opened here, it is outside claude.ai: " + new URL(blockedUrl).host;
    blockedText.title = blockedUrl;
    blockedEl.style.display = "";
    if (!active) ctx.heard("page claude.ai", "claude.ai: not opened, because it is outside: " + quoted(new URL(blockedUrl).host) + ". The link is under Remote.");
  }).catch((e: unknown) => void api.log("error", "remote-blocked listener: " + errText(e)).catch(() => undefined));

  return {
    el,
    update,
    enter() {
      active = true;
      wantPage = page === null;
      update();
    },
    leave() {
      active = false;
      wantPage = false;
    },
    accountFor(s) {
      const p = viewAccountFor(s, locals(), data.profiles(s.machine) ?? []);
      return p && ready.has(p.configDir) ? p : null;
    },
    signedIn: () => locals().filter((p) => ready.has(p.configDir)),
    openPage: (p, to) => openFor(p, to),
    open: (p, id) => openFor(p, claudeCodeUrl(id)),
  };
}
