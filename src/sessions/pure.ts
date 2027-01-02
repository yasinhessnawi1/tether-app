// Pure helpers of the sessions panel and its dialogs. No runtime imports, so
// they can be table-tested without a DOM or the Tauri bridge.
import type { Profile, SessionInfo, SessionLimit } from "../api";

/** List key, equal to the Claude tab key: one session id may exist under two accounts. */
export function sessionKey(s: { machine: string; configDir: string; sessionId: string }): string {
  return s.machine + ":" + s.configDir + ":" + s.sessionId;
}

/** Quote one word for a POSIX shell; plain words stay as they are. */
export function shq(s: string): string {
  return /^[A-Za-z0-9_\/.:@%+=,-]+$/.test(s) ? s : "'" + s.replace(/'/g, "'\\''") + "'";
}

/** One word for PowerShell, which takes each of the curly quotes for a quote too. */
const psq = (s: string): string => "'" + s.replace(/['\u2018-\u201B]/g, "$&$&") + "'";

/**
 * The line a user can paste into a terminal to resume the session. Every part is quoted. For a session on
 * Windows it is one for PowerShell: that has no `&&` everywhere, and what is set there stays set afterwards.
 */
export function resumeCommand(s: { cwd: string; configDir: string; envConfigDir: string | null; sessionId: string }): string {
  if (/^[A-Za-z]:[\\/]/.test(s.cwd || s.configDir)) {
    const [set, back] = s.envConfigDir ? ["$was = $env:CLAUDE_CONFIG_DIR; $env:CLAUDE_CONFIG_DIR = " + psq(s.envConfigDir) + "; ", "; $env:CLAUDE_CONFIG_DIR = $was"] : ["", ""];
    return (s.cwd ? "Set-Location -LiteralPath " + psq(s.cwd) + " -ErrorAction Stop; " : "") + set + "claude --resume " + psq(s.sessionId) + back;
  }
  const env = s.envConfigDir ? "CLAUDE_CONFIG_DIR=" + shq(s.envConfigDir) + " " : "";
  return (s.cwd ? "cd " + shq(s.cwd) + " && " : "") + env + "claude --resume " + shq(s.sessionId);
}

/**
 * Split "--model opus --name 'a b'" into arguments the way a POSIX shell would:
 * single quotes are literal; inside double quotes a backslash only escapes
 * `"`, `\`, `$` and the backquote; outside quotes it escapes any character.
 */
export function splitArgs(s: string): string[] {
  const out: string[] = [];
  let cur = "";
  let has = false;
  let q: string | null = null;
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (q) {
      if (c === q) q = null;
      else if (c === "\\" && q === '"' && i + 1 < s.length && '"\\$`'.includes(s[i + 1])) cur += s[++i];
      else cur += c;
    } else if (c === '"' || c === "'") {
      q = c;
      has = true;
    } else if (c === "\\" && i + 1 < s.length) {
      cur += s[++i];
      has = true;
    } else if (/\s/.test(c)) {
      if (has || cur) out.push(cur);
      cur = "";
      has = false;
    } else {
      cur += c;
    }
  }
  if (has || cur) out.push(cur);
  return out;
}

/** Folder name for an account; empty when the name has no Latin letter or digit. */
export function accountSlug(name: string): string {
  return name
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, "-")
    .replace(/^[-.]+|[-.]+$/g, "");
}

/** Everything a row shows, so an unchanged poll can skip the redraw. */
export function sessionsSignature(sessions: SessionInfo[]): string {
  const parts: string[] = [];
  for (const s of sessions) {
    const l = s.live;
    parts.push(
      [
        s.sessionId,
        s.configDir,
        s.profileName,
        s.envConfigDir ?? "",
        s.cwd,
        s.cwdMissing ? 1 : 0,
        s.program ? 1 : 0,
        s.project ?? "",
        s.repo ?? "",
        s.title,
        s.lastPrompt ?? "",
        s.gitBranch ?? "",
        s.updatedAt,
        s.transcriptPath,
        (s.reachableFrom ?? []).join(","),
        s.limit ? [s.limit.hitAt, s.limit.resetsAt ?? "", s.limit.configDir ?? ""].join("/") : "",
        l ? [l.pid, l.status, l.kind, l.name ?? "", l.bridgeSessionId ?? "", l.statusAt ?? ""].join("/") : "",
      ].join("\u0001"),
    );
  }
  return parts.join("\u0002");
}

const MIN = 60000;

/** Wait before the next unattended scan of another machine. The whole list of a paired one may stand in the way of its terminals for many seconds, so it is asked seldom; what changes there is told by others, see farDue. */
export function pollDelay(kind: string, failures: number): number {
  return kind === "peer" && failures === 0 ? 5 * MIN : sshPollDelay(failures);
}

/** So long after a key in a terminal of a machine its list is not asked for. */
const TYPES_MS = 5000;
/** Not sooner after the last one, also when something has changed there. */
const CHANGED_MS = MIN;

/** Whether the list of a paired machine is asked for now, without a wish of the person. `changed`: something happened there since; `typed`: the last key in one of its terminals. */
export function farDue(now: number, m: { lastAt: number; nextAt: number; failures: number; changed: boolean; typed: number }): boolean {
  if (now - m.typed < TYPES_MS) return false;
  return now >= m.nextAt || (m.changed && m.failures === 0 && now >= m.lastAt + CHANGED_MS);
}

/** Wait before the next unattended scan of an ssh machine: 2 minutes, then 2, 4, 8 after failures in a row. */
export function sshPollDelay(failures: number): number {
  if (failures <= 1) return 2 * MIN;
  return failures === 2 ? 4 * MIN : 8 * MIN;
}

/**
 * ssh runs unattended (BatchMode) for scans, so it cannot ask anything. Say
 * what it wanted to ask, or null when the error is something else.
 */
export function sshPromptHint(error: string): string | null {
  const tail = " Press Connect to answer in a terminal; the list then shares that connection, which stays open for 10 minutes after its last use.";
  if (/host key verification failed|no matching host key|REMOTE HOST IDENTIFICATION HAS CHANGED/i.test(error)) {
    return "ssh has a question about this machine's host key." + tail;
  }
  // ssh's own authentication failures only: a "Permission denied" of a file on the host is not one.
  const auth =
    /permission denied \((?:publickey|password|keyboard-interactive|hostbased|gssapi)[^)]*\)|permission denied, please try again|too many authentication failures|passphrase/i;
  if (auth.test(error)) {
    return "This machine asks for a password or a key passphrase." + tail;
  }
  return null;
}

/** Why a session is in the archive: archived by hand, its folder is gone, or nothing happened in it for long. */
export type ArchiveWhy = "you" | "folder" | "old" | "program";

/** What the person decided for one session. `at` is when, in ms since epoch. */
export interface ArchiveMark {
  to: "archive" | "keep";
  at: number;
}

export const DAY_MS = 24 * 3600 * 1000;
/** Days without activity after which a session goes to the archive by itself; 0 means never. */
export const ARCHIVE_DAYS = [7, 14, 30, 0] as const;
export const ARCHIVE_DAYS_DEFAULT = 14;
export const archiveDaysText = (d: number): string => (d === 0 ? "Never" : d === 7 ? "After 1 week" : d === 14 ? "After 2 weeks" : "After " + d + " days");

/**
 * Where a session belongs, worked out anew at every look, so it follows the disk: a folder
 * that comes back, or a new message, brings the session back. A running session is never
 * archived. Archived by hand lasts until something new happens in the session; kept by hand
 * lasts until it is archived by hand.
 */
export function archiveWhy(
  s: Pick<SessionInfo, "live" | "cwd" | "cwdMissing" | "updatedAt" | "program">,
  mark: ArchiveMark | undefined,
  days: number,
  now: number,
): ArchiveWhy | null {
  if (s.program && mark?.to !== "keep") return "program"; // running or not: it is nobody's work to follow
  if (s.live) return null;
  if (mark?.to === "archive" && s.updatedAt <= mark.at) return "you";
  if (mark?.to === "keep") return null;
  // no folder recorded at all is not a deleted folder
  if (s.cwdMissing && s.cwd !== "") return "folder";
  return days > 0 && now - s.updatedAt > days * DAY_MS ? "old" : null;
}

/** The stored marks; anything that is not one is dropped. */
export function parseMarks(raw: string | null): Record<string, ArchiveMark> {
  const out: Record<string, ArchiveMark> = {};
  try {
    const v: unknown = JSON.parse(raw ?? "{}");
    if (v && typeof v === "object") {
      for (const [k, m] of Object.entries(v as Record<string, Partial<ArchiveMark> | null>)) {
        if (m && (m.to === "archive" || m.to === "keep") && typeof m.at === "number") out[k] = { to: m.to, at: m.at };
      }
    }
  } catch {
    /* start empty */
  }
  return out;
}

/** Names the person gave, by session id: so they follow a session to another account or machine. */
export function parseNames(raw: string | null): Record<string, string> {
  try {
    const v: unknown = JSON.parse(raw ?? "{}");
    if (v && typeof v === "object" && !Array.isArray(v)) return Object.fromEntries(Object.entries(v).filter((e): e is [string, string] => typeof e[1] === "string" && e[1] !== ""));
  } catch {
    /* start empty */
  }
  return {};
}

/** Cut between characters: half an emoji (Cs) is no text the file could hold. */
export const cleanName = (s: string): string => [...s.replace(/[\p{Cc}\p{Cf}\p{Cs}]+/gu, " ").replace(/\s+/g, " ").trim()].slice(0, 80).join("");

/** The session under the person's name for it, or under Claude's own again. */
export function withName(s: SessionInfo, name: string | undefined): SessionInfo {
  const own = s.ownTitle ?? s.title;
  const { ownTitle: _, ...rest } = s;
  return name ? { ...rest, title: name, ownTitle: own } : { ...rest, title: own };
}

export function parseArchiveDays(raw: string | null): number {
  const n = raw === null ? NaN : Number(raw);
  return (ARCHIVE_DAYS as readonly number[]).includes(n) ? n : ARCHIVE_DAYS_DEFAULT;
}

/** The limit a session is stopped at now; null once its reset time has passed. */
export function limitNow(s: Pick<SessionInfo, "limit">, now: number): SessionLimit | null {
  const l = s.limit;
  return l && (l.resetsAt === null || now < l.resetsAt) ? l : null;
}

const WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/** "15:30" today, "Thu 06:00" on another day (limits last a week at most). */
export function untilText(at: number, now: number): string {
  const d = new Date(at);
  const hm = String(d.getHours()).padStart(2, "0") + ":" + String(d.getMinutes()).padStart(2, "0");
  return d.toDateString() === new Date(now).toDateString() ? hm : WEEKDAYS[d.getDay()] + " " + hm;
}

export function limitText(l: Pick<SessionLimit, "label" | "resetsAt">, now: number): string {
  return l.resetsAt === null ? l.label + " reached" : l.label + " until " + untilText(l.resetsAt, now);
}

/** An account's limit, kept after the session that met it has moved to another account. */
export interface AccountLimit {
  label: string;
  resetsAt: number;
  hitAt: number;
  sessionKey: string;
}

export const accountKey = (machine: string, configDir: string): string => machine + ":" + configDir;

/** Runs what is given for one key one after the other, in the order it was given: a later wish is never overtaken by an earlier one. */
export function inTurn(): <T>(key: string, job: () => Promise<T>) => Promise<T> {
  const last = new Map<string, Promise<unknown>>();
  return (key, job) => {
    const next = (last.get(key) ?? Promise.resolve()).then(job, job);
    last.set(key, next);
    return next;
  };
}

/** The combinations of accounts for this computer, as the page kept them until 0.16.0. */
export function oldCombos(raw: string): string[][] {
  try {
    const sets = (JSON.parse(raw) as { local?: unknown } | null)?.local;
    return Array.isArray(sets) ? sets.filter(Array.isArray).map((s) => [...new Set(s.filter((d): d is string => typeof d === "string"))]) : [];
  } catch {
    return [];
  }
}

/**
 * The accounts known to be limited, after a scan of one machine. A limit ends at its reset
 * time, or earlier when the session that met it gets an answer under the same account.
 */
export function noteLimits(
  known: Record<string, AccountLimit>,
  sessions: SessionInfo[],
  now: number,
): Record<string, AccountLimit> {
  const out: Record<string, AccountLimit> = {};
  const byKey = new Map(sessions.map((s) => [sessionKey(s), s]));
  for (const [k, a] of Object.entries(known)) {
    const s = byKey.get(a.sessionKey);
    // a transcript that another account reaches too may have been answered there
    const answered = s && !s.limit && s.updatedAt > a.hitAt && s.reachableFrom.length === 1;
    if (now < a.resetsAt && !answered) out[k] = a;
  }
  for (const s of sessions) {
    const l = limitNow(s, now);
    if (!l || !l.accountWide || l.resetsAt === null || l.configDir === null) continue;
    const k = accountKey(s.machine, l.configDir);
    // of two, the one that lasts longer is what matters
    if (!out[k] || out[k].resetsAt < l.resetsAt) {
      out[k] = { label: l.label, resetsAt: l.resetsAt, hitAt: l.hitAt, sessionKey: sessionKey({ ...s, configDir: l.configDir }) };
    }
  }
  return out;
}

export function parseAccountLimits(raw: string | null): Record<string, AccountLimit> {
  const out: Record<string, AccountLimit> = {};
  try {
    const v: unknown = JSON.parse(raw ?? "{}");
    if (v && typeof v === "object") {
      for (const [k, a] of Object.entries(v as Record<string, Partial<AccountLimit> | null>)) {
        if (a && typeof a.label === "string" && typeof a.resetsAt === "number" && typeof a.hitAt === "number" && typeof a.sessionKey === "string") {
          out[k] = { label: a.label, resetsAt: a.resetsAt, hitAt: a.hitAt, sessionKey: a.sessionKey };
        }
      }
    }
  } catch {
    /* start empty */
  }
  return out;
}

/** An account as the person knows it: signed in on several machines, it is still one. */
export interface AccountGroup {
  key: string;
  /** Where it is, the one on this computer first. A session of an account Tether has no name for has none. */
  places: Profile[];
  sessions: SessionInfo[];
}

/**
 * The accounts of all machines, with their sessions. Each one on this computer is a group of its
 * own, in its order there. One elsewhere belongs to the one here with the same email (and the
 * same organisation, when an email has several); without one, those with the same email are one.
 * An account elsewhere is only there for its sessions.
 */
export function accountGroups(machines: readonly { id: string; profiles: readonly Profile[] | null; sessions: readonly SessionInfo[] }[]): AccountGroup[] {
  const groups: AccountGroup[] = [];
  const byPlace = new Map<string, AccountGroup>();
  const add = (key: string, places: Profile[]): AccountGroup => {
    const g = { key, places, sessions: [] };
    groups.push(g);
    return g;
  };
  const here = machines.filter((m) => m.id === "local");
  const away = machines.filter((m) => m.id !== "local");
  for (const p of here.flatMap((m) => m.profiles ?? [])) byPlace.set(accountKey("local", p.configDir), add(accountKey("local", p.configDir), [p]));
  const ours = groups.slice();
  for (const m of away) {
    for (const p of m.profiles ?? []) {
      const mail = p.email?.toLowerCase();
      const same = (g: AccountGroup) => !!mail && g.places[0].email?.toLowerCase() === mail;
      const org = (g: AccountGroup) => g.places[0].org === p.org;
      const mine = ours.filter(same);
      const g = mine.find(org) ?? mine[0] ?? groups.find((x) => same(x) && org(x));
      if (g) g.places.push(p);
      byPlace.set(accountKey(m.id, p.configDir), g ?? add(accountKey(m.id, p.configDir), [p]));
    }
  }
  for (const m of [...here, ...away]) {
    for (const s of m.sessions) {
      const k = accountKey(m.id, s.configDir);
      let g = byPlace.get(k);
      if (!g) byPlace.set(k, (g = add(k, [])));
      g.sessions.push(s);
    }
  }
  return groups.filter((g) => ours.includes(g) || g.sessions.length > 0);
}

/**
 * Looks until nobody runs it any more, for `ms` at most. A look that fails says nothing, so it is made again.
 * Null once it has ended; else who still runs it, or "unknown" when the last look failed. `slow`: it takes a while.
 * `pause`: between two looks.
 */
export async function untilEnded<L extends object>(look: () => Promise<L | null>, ms: number, slow: () => void, pause = 600): Promise<L | null | "unknown"> {
  const began = Date.now();
  let told = false;
  for (;;) {
    await new Promise((r) => setTimeout(r, pause));
    const live = await look().catch(() => "unknown" as const);
    const took = Date.now() - began;
    if (!live || took >= ms) return live;
    if (!told && took >= 9000) {
      told = true;
      slow();
    }
  }
}

/** Does something once for each name, when nobody has asked for it again for `ms`. */
export function whenQuiet(ms: number, what: (name: string) => void): (name: string) => void {
  const timers = new Map<string, ReturnType<typeof setTimeout>>();
  return (name) => {
    clearTimeout(timers.get(name));
    timers.set(
      name,
      setTimeout(() => {
        timers.delete(name);
        what(name);
      }, ms),
    );
  };
}

/**
 * Gives a session that runs to another account. `link` first: when that fails, it runs on and has lost
 * nothing. And once more after its end: until then it may have made the folder for what belongs to it.
 * Null: it did not end.
 */
export async function handOver(link: () => Promise<string>, end: (() => Promise<boolean>) | null): Promise<string | null> {
  const path = await link();
  if (!end) return path;
  return (await end()) ? link().catch(() => path) : null;
}

/** What waits for the person, then what runs, then the newest. */
export function byUse(a: SessionInfo, b: SessionInfo): number {
  const rank = (s: SessionInfo) => (!s.live ? 0 : s.live.status === "waiting" ? 2 : 1);
  return rank(b) - rank(a) || b.updatedAt - a.updatedAt;
}

/** Where a key leads in a list of `n`; `at` is -1 when nothing there has the keyboard. Null for another key. */
export function stepTo(n: number, at: number, key: string): number | null {
  const to = new Map([["ArrowDown", at + 1], ["ArrowUp", at < 0 ? n - 1 : at - 1], ["Home", 0], ["End", n - 1]]).get(key);
  return to === undefined ? null : Math.max(0, Math.min(n - 1, to));
}
