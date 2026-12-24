// Pure rules of the Remote tab. Import-free (types only), so they can be table-tested.
import type { BridgeEntry, SessionInfo } from "../api";

export const CLAUDE_CODE_HOME = "https://claude.ai/code";

/** The parts of claude.ai an account's menu leads to. */
export const PLACES: readonly { label: string; url: string }[] = [
  { label: "Claude Code", url: CLAUDE_CODE_HOME },
  { label: "New chat", url: "https://claude.ai/new" },
  { label: "Chats", url: "https://claude.ai/recents" },
  { label: "Projects", url: "https://claude.ai/projects" },
  { label: "Artifacts", url: "https://claude.ai/artifacts" },
];

/** The key an account's web view is made for: one data store per account on this Mac. */
export function accountKey(machine: string, configDir: string): string {
  return machine + ":" + configDir;
}

/** Path segments under /code that are pages of claude.ai, not sessions. */
const NOT_SESSIONS = new Set(["new", "settings", "onboarding", "login", "logout", "environments", "repos", "help"]);

/**
 * The session a claude.ai URL shows, taken as its Remote Control id: the segment after
 * `/code/`. Tolerant: any host under claude.ai, a trailing slash, a query, a fragment,
 * deeper paths, percent-encoding. It assumes no id format beyond "a plain token"
 * (letters, digits, `_`, `-`), because the format is Anthropic's and may change.
 * Null for any other page, and for anything that is not a claude.ai URL.
 */
export function sessionIdFromUrl(raw: string | null | undefined): string | null {
  if (!raw) return null;
  let u: URL;
  try {
    u = new URL(raw.trim());
  } catch {
    return null;
  }
  if (u.protocol !== "https:") return null;
  const host = u.hostname.toLowerCase().replace(/\.$/, "");
  if (host !== "claude.ai" && !host.endsWith(".claude.ai")) return null;
  const parts = u.pathname.split("/").filter((p) => p !== "");
  const at = parts.findIndex((p) => p.toLowerCase() === "code");
  if (at < 0 || at + 1 >= parts.length) return null;
  let id: string;
  try {
    id = decodeURIComponent(parts[at + 1]).trim();
  } catch {
    return null;
  }
  if (!/^[A-Za-z0-9_-]{1,128}$/.test(id) || id.startsWith("-")) return null;
  if (NOT_SESSIONS.has(id.toLowerCase())) return null;
  return id;
}

/**
 * The part of a Remote Control id after its kind prefix. The registry and the URL write
 * `session_X`, a transcript's bridge-session record `cse_X` for the same session.
 */
export function bridgeSuffix(id: string): string {
  const m = /^([a-z]+)_(.+)$/.exec(id);
  return m ? m[2] : id;
}

export function sameBridge(a: string | null | undefined, b: string | null | undefined): boolean {
  return !!a && !!b && bridgeSuffix(a) === bridgeSuffix(b);
}

/** The claude.ai page of a Remote Control session. A transcript's `cse_` id is shown under its `session_` name. */
export function claudeCodeUrl(bridgeId: string): string {
  const id = /^cse_/.test(bridgeId) ? "session_" + bridgeId.slice(4) : bridgeId;
  return CLAUDE_CODE_HOME + "/" + encodeURIComponent(id);
}

/**
 * The best known place of a session among several machines' maps: a live registry entry
 * first (the newest when a take-over left an old one behind), then a transcript record.
 */
export function findBridge(entries: readonly BridgeEntry[], id: string | null): BridgeEntry | null {
  if (!id) return null;
  const hits = entries.filter((e) => sameBridge(e.bridgeSessionId, id));
  if (!hits.length) return null;
  const rank = (e: BridgeEntry) => (e.live ? 2 : 0) + (e.source === "registry" ? 1 : 0);
  return hits.slice().sort((a, b) => rank(b) - rank(a) || b.updatedAt - a.updatedAt)[0];
}

/** One line for the hint under the Remote tab's account picker. */
export const SIGN_IN_HINT =
  "Signing in with email: choose “Enter verification code” and type the code from the email here. The link in the email signs in your normal browser, not Tether. If “Sign in with Google” refuses this view, use email.";

/**
 * What the URL alone tells about the sign-in: "in" on a Claude Code page, "out" on
 * claude.ai's login pages or at a sign-in provider, "unknown" otherwise.
 */
export function signInState(raw: string | null | undefined): "in" | "out" | "unknown" {
  if (!raw) return "unknown";
  let u: URL;
  try {
    u = new URL(raw);
  } catch {
    return "unknown";
  }
  if (u.protocol !== "https:") return "unknown";
  if (u.hostname !== "claude.ai") return /(^|\.)(google|apple)\.com$/.test(u.hostname) ? "out" : "unknown";
  if (/^\/(login|logout|magic-link|sso|oauth|auth)(\/|$|-)/.test(u.pathname)) return "out";
  return /^\/code(\/|$)/.test(u.pathname) ? "in" : "unknown";
}

/**
 * The host to name when the view's own page is outside claude.ai and its sign-in
 * (a company sign-in page, a link that opened in place); null when it is on them.
 */
export function awayHost(raw: string | null | undefined): string | null {
  if (!raw) return null;
  let u: URL;
  try {
    u = new URL(raw);
  } catch {
    return null;
  }
  if (u.protocol !== "https:" && u.protocol !== "http:") return null;
  const host = u.hostname.toLowerCase().replace(/\.$/, "");
  const site = /(^|\.)(claude\.ai|anthropic\.com|claudeusercontent\.com)$/.test(host);
  const signIn = ["accounts.google.com", "accounts.youtube.com", "appleid.apple.com", "idmsa.apple.com"].includes(host);
  return site || signIn ? null : host;
}

interface AccountLike {
  configDir: string;
  email: string | null;
}

/**
 * The account on this Mac whose web view can show a session: the session's own account, or
 * for a session on another machine the local account with the same email.
 */
export function viewAccountFor<T extends AccountLike>(
  s: { machine: string; configDir: string },
  local: readonly T[],
  onMachine: readonly AccountLike[],
): T | null {
  if (s.machine === "local") return local.find((p) => p.configDir === s.configDir) ?? null;
  const email = onMachine.find((p) => p.configDir === s.configDir)?.email?.toLowerCase();
  if (!email) return null;
  return local.find((p) => p.email?.toLowerCase() === email) ?? null;
}

/** The file pane's text for a session that is in no machine's map. */
export function notFoundText(unreachable: readonly string[]): string {
  return (
    "This session’s machine is not connected, so its files cannot be shown." +
    (unreachable.length ? "\nCould not be asked: " + unreachable.join(", ") + "." : "") +
    "\n\nIf it runs on another computer, add that computer as a machine. " +
    "If it is a cloud session, you can bring it here: it continues in a new tab, in a folder you pick."
  );
}

/** Arguments that bring a cloud session into a terminal. Started only on a click. */
export function teleportArgs(id: string): string[] {
  return ["--teleport", id];
}

/** A title without anything that could disturb a line of text. */
export function plainTitle(raw: string): string {
  return raw.replace(/[\x00-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/g, " ").trim().slice(0, 120);
}

/** A button's tab keeps the button's name, with the number a page puts in front of its title ("(3) Inbox"). */
export function namedTitle(name: string, raw: string): string {
  const n = /^\s*\((\d{1,4}\+?)\)/.exec(raw)?.[1];
  return n ? `(${n}) ${name}` : name;
}

/** A claude.ai page's title as a tab shows it: without the site's name at the end. */
export function pageTitle(raw: string): string {
  return plainTitle(raw).replace(/\s+[|\-–—·]\s+Claude( Code)?$/, "") || "Claude";
}

/** An address worth coming back to after a restart: a page of claude.ai itself, no sign-in. */
export function keepsUrl(url: string): boolean {
  return /^https:\/\/claude\.ai\//.test(url) && signInState(url) !== "out";
}

/**
 * The address a person typed for a page, complete; null when no tab may open it. The rule is the
 * backend's `is_web_page`: https, or http on this computer.
 */
export function webAddress(typed: string): string | null {
  const t = typed.trim();
  if (!t || /\s/.test(t)) return null;
  const local = /^(localhost|127\.0\.0\.1|\[::1\]|[a-z0-9-]+\.localhost)(:|\/|$)/i.test(t);
  let u: URL;
  try {
    u = new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(t) ? t : /^:?\d{2,5}(\/|$)/.test(t) ? "http://localhost:" + t.replace(/^:/, "") : (local ? "http://" : "https://") + t);
  } catch {
    return null;
  }
  if (!u.hostname || u.username || u.password) return null;
  const here = u.hostname === "localhost" || u.hostname === "127.0.0.1" || u.hostname === "[::1]" || u.hostname.endsWith(".localhost");
  return u.protocol === "https:" || (u.protocol === "http:" && here) ? u.href : null;
}

/** What is kept of a page for the next start; null when nothing is. A web page's own address may carry a sign-in code, so its query is dropped. */
export function keptPage<T extends { url: string; site?: string; home?: string }>(p: T): T | null {
  if (!p.site) return keepsUrl(p.url) ? p : null;
  const url = webAddress(p.home ?? p.url.replace(/[?#].*$/, ""));
  return url ? { ...p, url } : null;
}

/** The open page that already answers a request, if any. */
export function pageFor<T extends { configDir: string; url: string; site?: string; home?: string }>(
  open: readonly T[],
  want: { configDir: string; url?: string; fresh?: boolean; site?: string },
): T | null {
  if (want.fresh) return null;
  // a button brings its own tab back, wherever that tab has gone since
  if (want.site) return open.find((p) => p.site === want.site && p.home === want.url) ?? null;
  const plain = (u: string) => u.replace(/[?#].*$/, "").replace(/\/+$/, "");
  const mine = open.filter((p) => !p.site && p.configDir === want.configDir);
  const { url } = want;
  return (url === undefined ? mine[mine.length - 1] : mine.find((p) => plain(p.url) === plain(url))) ?? null;
}

/**
 * The running sessions with Remote Control on. After a take-over the session that lost it may keep
 * its old id: of two with one id, the newer one hosts it.
 */
export function remoteSessions(all: readonly SessionInfo[]): { session: SessionInfo; bridge: string }[] {
  const hosts = new Map<string, { session: SessionInfo; bridge: string }>();
  for (const session of all) {
    const bridge = session.live?.bridgeSessionId;
    if (!bridge) continue;
    const had = hosts.get(bridgeSuffix(bridge));
    if (!had || had.session.updatedAt < session.updatedAt) hosts.set(bridgeSuffix(bridge), { session, bridge });
  }
  return [...hosts.values()];
}
