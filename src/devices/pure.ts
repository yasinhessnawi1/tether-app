import type { CheckLine, Profile, PtyInfo } from "../api";
import { readNote, type TabNote } from "../terminal/util";

export interface Running {
  info: PtyInfo;
  note: TabNote | null;
  title: string;
  sub: string;
}

/**
 * The person says yes to a machine, and may still close the dialog before it is agreed: that is a no. One
 * that is new is then removed again. `known`: it was paired before, and what was agreed then is gone.
 */
export async function agree<M extends { id: string; kind: string; label: string }>(
  name: string,
  known: boolean,
  calls: { list(): Promise<M[]>; answer(): Promise<M[]>; remove(id: string): Promise<unknown>; open(): boolean },
): Promise<{ all: M[]; added?: M } | { takenBack: boolean; why: string }> {
  const had = new Set((await calls.list()).map((m) => m.id));
  const all = await calls.answer();
  const added = all.find((m) => !had.has(m.id)) ?? all.find((m) => m.kind === "peer" && m.label === name);
  if (calls.open()) return { all, added };
  if (known || !added) return { takenBack: false, why: known ? "It was paired before, and what you had just agreed counts now." : "" };
  try {
    await calls.remove(added.id);
    return { takenBack: true, why: "" };
  } catch (e) {
    return { takenBack: false, why: e instanceof Error ? e.message : String(e) };
  }
}

const OS: Record<string, string> = { macos: "macOS", linux: "Linux", windows: "Windows" };
export const osName = (os: string): string => OS[os] ?? os;

/** What runs on a machine, for its list. One whose note cannot be read is still listed: it can be ended. */
export function describe(all: PtyInfo[]): Running[] {
  return all.map((info) => {
    const note = readNote(info.note);
    const what = note?.pane === "claude" ? "Claude" : note ? "Terminal" : "Unknown";
    return { info, note, title: note?.title || "Terminal", sub: [what, note?.spec.cwd].filter(Boolean).join(" · ") };
  });
}

/**
 * The terminal on a machine that runs this live session, so that it is shown and not "moved".
 * By process id; a Tether that does not tell it is asked by what the tab was opened for.
 */
export function terminalOf(all: PtyInfo[], s: { sessionId: string; pid: number }): PtyInfo | null {
  const byPid = all.find((i) => i.pid === s.pid);
  if (byPid) return byPid;
  const same = all.filter((i) => {
    if (i.pid) return false;
    const n = readNote(i.note);
    if (n?.pane !== "claude") return false;
    const session = (n.extra as { session?: { sessionId?: unknown } | null } | null | undefined)?.session;
    const args = n.spec.args ?? [];
    return session?.sessionId === s.sessionId || args[args.indexOf("--resume") + 1] === s.sessionId;
  });
  return same.length === 1 ? same[0] : null;
}

/** The note as it reads from here: the program runs on `machine`, whatever its opener called that machine. */
export function noteFrom(note: TabNote, machine: string, ptyId: string): TabNote {
  const extra = note.extra as { machine?: unknown; session?: { machine?: unknown } | null } | null | undefined;
  return {
    ...note,
    key: "on:" + machine + ":" + ptyId,
    spec: { ...note.spec, machine },
    extra: extra ? { ...extra, machine, session: extra.session ? { ...extra.session, machine } : null } : extra,
  };
}

/** Folders worth offering on a machine: those of its newest sessions, each once. */
export function recentFolders(ss: { cwd: string; updatedAt: number; cwdMissing?: boolean }[], max = 12): string[] {
  const sorted = ss.filter((s) => s.cwd && !s.cwdMissing).sort((a, b) => b.updatedAt - a.updatedAt);
  return [...new Set(sorted.map((s) => s.cwd))].slice(0, max);
}

/** A pairing code while it is typed: only letters and digits count, as in `Code::parse`. */
export function codeReady(text: string): boolean {
  return text.replace(/[^\p{L}\p{N}]/gu, "").length === 12;
}

/** What has to be said last about a check. */
export function checkSum(lines: CheckLine[]): string {
  const bad = lines.filter((l) => l.ok === false).length;
  return bad === 0 ? "Everything that was checked works." : bad === 1 ? "1 thing needs attention." : bad + " things need attention.";
}

/** The check as it is copied: the same text as `tether check` in a terminal. */
export function checkText(lines: CheckLine[]): string {
  const mark = (ok: boolean | null) => (ok === null ? "   -  " : ok ? "  ok  " : "  NO  ");
  return [...lines.flatMap((l) => [mark(l.ok) + l.text, ...(l.help ? ["      " + l.help] : [])]), checkSum(lines), ""].join("\n");
}

/** Where an account of this Mac goes on another machine. */
export interface Placed {
  name: string;
  email: string | null;
  /** already signed in there */
  done: boolean;
  envConfigDir: string | null;
  /** a config folder that has to be added there first, "~/…" */
  add: string | null;
}

const sameMail = (a: string | null, b: string | null): boolean => !!a && !!b && a.toLowerCase() === b.toLowerCase();

/**
 * One place per account that is signed in here. An account there that belongs to somebody
 * else is never signed over, and no two accounts get the same place.
 */
export function placeAccounts(here: Profile[], there: Profile[]): Placed[] {
  const taken = new Set(there.filter((p) => p.loggedIn).map((p) => p.configDir));
  const base = (dir: string) => dir.slice(dir.lastIndexOf("/") + 1);
  const dirs = new Set(there.map((p) => base(p.configDir)));
  let defaultFree = !there.some((p) => p.envConfigDir === null && p.loggedIn);
  const out: Placed[] = [];
  for (const p of here.filter((x) => x.loggedIn)) {
    const has = there.find((t) => t.loggedIn && sameMail(t.email, p.email));
    if (has) {
      out.push({ name: p.name, email: p.email, done: true, envConfigDir: has.envConfigDir, add: null });
      continue;
    }
    if (p.envConfigDir === null && defaultFree) {
      defaultFree = false;
      out.push({ name: p.name, email: p.email, done: false, envConfigDir: null, add: null });
      continue;
    }
    const free = there.find((t) => t.envConfigDir !== null && !taken.has(t.configDir) && t.name.toLowerCase() === p.name.toLowerCase());
    if (free) {
      taken.add(free.configDir);
      out.push({ name: p.name, email: p.email, done: false, envConfigDir: free.envConfigDir, add: null });
      continue;
    }
    const slug = ".claude-" + (p.name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "") || "account");
    let dir = slug;
    for (let n = 2; dirs.has(dir); n++) dir = slug + "-" + n;
    dirs.add(dir);
    out.push({ name: p.name, email: p.email, done: false, envConfigDir: null, add: "~/" + dir });
  }
  return out;
}
