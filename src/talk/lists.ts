// What the box of a page offers, worked out without a page. The lists come from Claude Code or from a file that
// any program can write, so each entry is looked at, and what does not fit is left out.
import map from "../../compat/claude-code.json";
import { isPlain, seen, visible } from "../unseen";
import type { Row } from "./pure";

export type ListName = "commands" | "config" | "now" | "usage" | "rules" | "servers" | "history" | "history all" | "work" | "plugins" | "plugins offered";

type Obj = Record<string, unknown>;
const obj = (v: unknown): Obj => (v && typeof v === "object" && !Array.isArray(v) ? (v as Obj) : {});
const list = (v: unknown): Obj[] => (Array.isArray(v) ? v.map(obj) : []);
/** One line of foreign words. */
const line = (v: unknown): string => (typeof v === "string" ? visible(v.replace(/\s+/g, " ").trim()) : "");
const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);

// ---------------------------------------------------------------- commands

interface Entry { id: string; way: string; bare?: string; to?: string; as?: string; /** what stands behind it goes along to the page's own */ words?: boolean }
const known = new Map((map.entries as Entry[]).filter((e) => e.id.startsWith("command:/")).map((e) => [e.id.slice(8), e]));

export interface Command {
  /** with its slash */
  name: string;
  about: string;
  /** Claude Code's own; the others are of the person, a plugin or a server, and most are for Claude */
  own: boolean;
  /** what a press on it does: `here` opens something on the page */
  way: "runs" | "here" | "terminal";
  /** it wants words behind it */
  words: boolean;
}

const wayOf = (e: Entry): Command["way"] => (e.way === "view" || e.bare === "view" ? "here" : e.way === "terminal" ? "terminal" : "runs");

/** Without a list from Claude: those that Tether knows, by name alone. */
export function commandsOf(raw: unknown): Command[] {
  const here = (e: Entry, name: string, about = ""): Command => ({ name, about, own: true, way: wayOf(e), words: e.bare === "terminal" || !!e.words });
  if (!Array.isArray(raw)) return [...known].filter(([, e]) => e.way !== "gone" && !e.as).map(([name, e]) => here(e, name));
  const out = new Map<string, Command>();
  for (const c of list(raw)) {
    // It goes into the box as it is.
    if (typeof c.name !== "string" || !/^[^\s\p{C}/][^\s\p{C}]*$/u.test(c.name) || visible(c.name) !== c.name) continue;
    const name = "/" + c.name;
    const e = known.get(name);
    const about = line(c.description);
    if (c.source !== "builtin") out.set(name, { name, about, own: false, way: e?.way === "terminal" ? "terminal" : "runs", words: false });
    // One of its own that nobody knows here is for Claude Code itself, or of a later version.
    else if (e && e.way !== "gone") out.set(name, here(e, name, about));
  }
  return [...out.values()];
}

const nameOf = (text: string): [string, string] => {
  const m = /^\s*(\/\S+)\s*([\s\S]*)$/.exec(text);
  return m ? [m[1], m[2].trim()] : ["", ""];
};

/** What the page itself has for this line. Null: it goes to Claude. */
export function ownWay(text: string): string | null {
  const [name, words] = nameOf(text);
  const e = known.get(name);
  if (!e || (words && !e.words)) return null;
  return e.way === "view" || e.bare === "view" ? (e.to ?? null) : e.way === "terminal" ? "stay" : null;
}

const ACCOUNT = "It is about your account or a sign-in. Tether never sees those.";
const REACH = "It changes what Claude may reach, so Claude Code itself asks you there.";
const ENDS = "It ends or replaces what runs in this terminal.";
const LATER = "This page cannot do it yet.";
const SCREEN = "It is about the terminal itself.";
const REPORT = "It sends a report to Anthropic. You see there what goes along.";
const STAYS: Record<string, string> = {
  "/login": ACCOUNT, "/logout": ACCOUNT, "/passes": ACCOUNT, "/privacy-settings": ACCOUNT, "/rate-limit-options": ACCOUNT, "/setup-bedrock": ACCOUNT, "/setup-vertex": ACCOUNT, "/install-github-app": ACCOUNT, "/ultrareview": "It can cost extra, so Claude Code itself asks you there.",
  "/sandbox": REACH, "/chrome": REACH, "/ide": REACH, "/remote-control": REACH, "/remote-env": REACH, "/access": REACH,
  "/background": ENDS, "/desktop": ENDS, "/teleport": ENDS, "/restart": ENDS, "/stop": ENDS,
  "/exit": "It ends this session. Closing its tab does the same.", "/resume": "It puts another conversation in the place of this one. Your other sessions are also in the sidebar, and open in tabs of their own.",
  "/diff": LATER,
  "/voice": "It turns Claude's voice on or off, for all your sessions of this account. To speak from here, hold Speak at the box.",
  "/voice call": "You talk with Claude out loud there. Claude Code says there what it needs and what it costs.",
  "/tui": SCREEN, "/scroll-speed": SCREEN, "/keybindings": SCREEN, "/feedback": REPORT, "/bug": REPORT,
};
/** For the count of ways to the terminal, which stays on this machine: the first command that was run there. Only a
 *  name of Claude Code's own; one that somebody made could say something. */
export function ranThere(rows: readonly Row[], since: number): string | null {
  const row = rows.find((r) => r.kind === "command" && r.at >= since);
  const name = (row?.name ?? "").trim();
  return row ? (known.has(name) ? name : "another command") : null;
}
/** Why a command stays in the terminal. */
export function staysFor(name: string): string {
  const e = known.get(name);
  return STAYS[name] ?? STAYS[e?.as?.slice(8) ?? ""] ?? "Claude Code shows it only in its terminal.";
}

/** What was added to Claude Code's own commands: by the person, a plugin or a server. */
export function skillsOf(raw: unknown): { name: string; about: string; from: string }[] {
  const from: Record<string, string> = { user: "yours or the project's", plugin: "a plugin", mcp: "a server" };
  return list(raw).filter((c) => typeof c.name === "string" && isPlain(c.name) && !/\s/.test(c.name) && c.source !== "builtin")
    .map((c) => ({ name: "/" + String(c.name), about: line(c.description), from: from[String(c.source)] ?? "" })).sort((a, b) => a.name.localeCompare(b.name));
}
export const COLOURS = ["default", "red", "orange", "yellow", "green", "cyan", "blue", "purple", "pink"] as const;

/** For `run` in talkSend: Claude has named it, and it is none of its own. */
export const isForeign = (text: string, all: readonly Command[]): boolean => {
  const [name] = nameOf(text);
  return all.some((c) => c.name === name && !c.own);
};

/** It runs at once also while Claude works. */
export const atOnce = (text: string): boolean => {
  const [name, words] = nameOf(text);
  const e = known.get(name) as (Entry & { now?: boolean }) | undefined;
  return !!e?.now && !!words;
};

/** What stands behind a command. */
export const wordsOf = (text: string): string => nameOf(text)[1];

// ---------------------------------------------------------------- the word that is being written

export interface Word { sign: "/" | "@"; from: number; to: number; word: string; /** nothing stands before it */ first: boolean }

/** The word at the mark, when it calls for a menu. */
export function wordAt(text: string, at: number): Word | null {
  const m = /(?:^|\s)([/@])("[^"\n]*|[^\s"]*)$/.exec(text.slice(0, at));
  if (!m) return null;
  const from = at - m[2].length - 1;
  const first = !text.slice(0, from).trim();
  // A path has more than one of them.
  if (m[1] === "/" && m[2].includes("/")) return null;
  return { sign: m[1] as "/" | "@", from, to: at, word: m[2].replace(/^"/, ""), first };
}

/** Those that fit, the closest first. In the middle of a text only what is meant for Claude. */
export function pick(all: readonly Command[], word: string, first: boolean, most = 60): Command[] {
  const w = word.toLowerCase();
  const rank = (c: Command): number => {
    const name = c.name.slice(1).toLowerCase();
    if (name === w) return 0;
    if (name.startsWith(w)) return 1;
    if (name.split(/[:_-]/).some((p) => p.startsWith(w))) return 2;
    if (name.includes(w)) return 3;
    return w.length > 2 && c.about.toLowerCase().includes(w) ? 4 : 9;
  };
  return all.filter((c) => first || !c.own).map((c) => ({ c, r: rank(c) })).filter((x) => x.r < 9).sort((a, b) => a.r - b.r || a.c.name.localeCompare(b.c.name)).slice(0, most).map((x) => x.c);
}

export interface FileHit { path: string; name: string; folder: boolean }

/** The folder that is looked into for what is written behind "@", and what a name there begins with. */
export function folderOf(word: string): [string, string] {
  const at = word.lastIndexOf("/");
  return [word.slice(0, at + 1), word.slice(at + 1)];
}

export function files(entries: readonly { name: string; isDir: boolean }[], word: string, most = 60): FileHit[] {
  const [dir, begin] = folderOf(word);
  const b = begin.toLowerCase();
  const rank = (n: string): number => (n.startsWith(b) ? 0 : n.includes(b) ? 1 : 9);
  return entries
    // One that hides letters could be another file than it seems.
    .filter((e) => isPlain(dir + e.name) && visible(e.name) === e.name && (b.startsWith(".") || !e.name.startsWith(".")) && rank(e.name.toLowerCase()) < 9)
    .sort((x, y) => rank(x.name.toLowerCase()) - rank(y.name.toLowerCase()) || Number(y.isDir) - Number(x.isDir) || x.name.localeCompare(y.name))
    .slice(0, most)
    .map((e) => ({ path: dir + e.name + (e.isDir ? "/" : ""), name: e.name, folder: e.isDir }));
}

/** As Claude reads it: with quotes where the name has a space. A folder stays open for more. */
export const mention = (f: FileHit): string => (/\s/.test(f.path) ? `@"${f.path}${f.folder ? "" : '" '}` : `@${f.path}${f.folder ? "" : " "}`);

// ---------------------------------------------------------------- settings

export interface Setting { key: string; label: string; about: string; kind: "boolean" | "choice" | "text" | "number"; value: string | number | boolean; options: string[]; /** why it is not changed here */ fixed: string | null }

/** These may be changed here: how things look and how much Claude says. All others are only shown, and so is
 *  each one that a later version brings: it may decide about rights, a key, or what a question does. */
const FREE = new Set([
  "autoCompact", "idleCompaction", "switchModelsOnFlag", "tips", "reduceMotion", "thinking", "recap", "checkpoints", "workflowKeywordTriggerEnabled",
  "workflowSizeGuideline", "verbose", "progressBar", "turnDuration", "timeFormat", "worktreeBaseRef", "gitignore", "copyFullResponse", "copyOnSelect",
  "autoScroll", "defaultToAgentsView", "leftArrowOpensAgents", "autoUpdatesChannel", "theme", "notifChannel", "outputStyle", "language", "editor",
  "externalEditorContext", "prStatus", "model",
]);

export function settingsOf(raw: unknown): Setting[] {
  return list(raw).flatMap((r) => {
    const key = typeof r.key === "string" ? r.key : "";
    const label = line(r.label) || line(key);
    if (!label) return [];
    const kind = ["boolean", "choice", "text", "number"].includes(String(r.kind)) ? (r.kind as Setting["kind"]) : "text";
    const plain = ["string", "number", "boolean"].includes(typeof r.value);
    const value = plain ? (r.value as string | number | boolean) : Array.isArray(r.value) ? r.value.map(line).join(", ") : "";
    const options = Array.isArray(r.options) ? r.options.filter((o): o is string => typeof o === "string") : [];
    const fixed = r.locked === true ? "Set by your organisation or a file" : !FREE.has(key) || !plain || (kind === "choice" && !options.length) ? "Change it in the terminal" : null;
    return [{ key, label, about: line(r.description), kind, value, options, fixed }];
  });
}

/** The line that changes it. Null: it cannot be written on one line without a doubt. */
export function changes(s: Setting, to: string | number | boolean): string | null {
  const v = String(to).trim();
  const fits = s.kind === "boolean" ? /^(true|false)$/.test(v) : s.kind === "number" ? /^-?\d+(\.\d+)?$/.test(v) : s.kind === "choice" ? s.options.includes(String(to)) : true;
  return s.fixed || !fits || !/^[^\s\p{C}"'`\\=]{1,500}$/u.test(v) ? null : `/config ${s.key}=${v}`;
}

export const findSettings = (all: readonly Setting[], words: string): Setting[] => {
  const w = words.toLowerCase().split(/\s+/).filter(Boolean);
  return all.filter((s) => w.every((x) => (s.label + " " + s.key + " " + s.about).toLowerCase().includes(x)));
};

// ---------------------------------------------------------------- mode, context, limits

export const MODES: [string, string, string][] = [
  ["default", "Ask first", "Claude asks before it changes files or runs commands"],
  ["acceptEdits", "Accept edits", "Files in this folder are changed without a question"],
  ["plan", "Plan", "Claude looks and plans, and changes nothing"],
  ["auto", "Auto", "Claude decides what needs a question. Not every account has it"],
];
/** These are only shown. */
const OTHER: Record<string, string> = { manual: "Ask first", bypassPermissions: "Asks nothing", dontAsk: "Refuses instead of asking" };
export const modeName = (m: string): string => MODES.find(([id]) => id === m)?.[1] ?? OTHER[m] ?? visible(m);
/** Claude does more there without a question than in the one that was chosen. */
export const isWide = (m: string): boolean => m === "bypassPermissions" || m === "auto" || m === "acceptEdits";

export const EFFORTS = ["low", "medium", "high", "xhigh", "max", "auto"];
export const MODELS: [string, string][] = [["default", "Default"], ["fable", "Fable"], ["opus", "Opus"], ["sonnet", "Sonnet"], ["haiku", "Haiku"]];
/** A name that can stand behind a command as one word. */
export const oneWord = (s: string): boolean => /^[\w.:@/[\]-]{1,200}$/.test(s);

export interface Limit { name: string; percent: number; resets: number | null }
export interface Now { mode: string | null; effort: string | null; tokens: number | null; window: number | null; percent: number | null; limits: Limit[] }

const LIMITS: Record<string, string> = { five_hour: "5 hours", seven_day: "7 days", spend_limit: "Spending" };
const limitsOf = (raw: unknown): Limit[] =>
  list(raw).flatMap((l) => {
    const percent = num(l.percent);
    const at = typeof l.resets === "string" ? Date.parse(l.resets) : NaN;
    return percent === null ? [] : [{ name: LIMITS[String(l.kind)] ?? line(l.kind), percent, resets: Number.isNaN(at) ? null : at }];
  });

export function nowOf(raw: unknown): Now {
  const v = obj(raw);
  const c = obj(v.context);
  const e = typeof v.effort === "number" ? String(v.effort) : line(v.effort);
  return { mode: typeof v.mode === "string" ? (v.mode === "manual" ? "default" : v.mode) : null, effort: e || null, tokens: num(c.tokens), window: num(c.window), percent: num(c.percent), limits: limitsOf(v.limits) };
}

/** The limit that is reached first. */
export const nearest = (all: readonly Limit[]): Limit | null => all.reduce<Limit | null>((a, b) => (a && a.percent >= b.percent ? a : b), null);

export interface Use extends Now { parts: { name: string; tokens: number }[]; files: { path: string; type: string; tokens: number }[]; usd: number | null; /** a price was missing */ unknown: boolean }
export function useOf(raw: unknown): Use {
  const v = obj(raw);
  const parts = list(v.parts).flatMap((p) => (num(p.tokens) === null || !line(p.name) ? [] : [{ name: line(p.name), tokens: num(p.tokens)! }]));
  const all = list(v.files).flatMap((f) => (typeof f.path === "string" && f.path ? [{ path: f.path, type: line(f.type), tokens: num(f.tokens) ?? 0 }] : []));
  return { ...nowOf(raw), parts, files: all, usd: num(obj(v.cost).usd), unknown: obj(v.cost).unknown === true };
}

export const tokens = (n: number): string => (n < 1000 ? String(n) : n < 1e6 ? Math.round(n / 1000) + "k" : (n / 1e6).toFixed(1).replace(".0", "") + "M");

/** When something is over: today by the clock, later with its day. */
export function when(at: number, now = Date.now()): string {
  const d = new Date(at);
  const time = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return d.toDateString() === new Date(now).toDateString() ? time : d.toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" }) + ", " + time;
}

// ---------------------------------------------------------------- servers, rules, history

export interface Server { name: string; scope: string; state: string; says: string; /** what can be typed for it */ acts: ["reconnect" | "enable" | "disable", string][]; signIn: boolean }
const STATES: Record<string, string> = { connected: "Connected", pending: "Connecting", failed: "Failed", "needs-auth": "Needs a sign-in", disabled: "Off" };
export function serversOf(raw: unknown): Server[] {
  return list(raw).flatMap((s) => {
    const name = typeof s.name === "string" ? s.name : "";
    if (!name) return [];
    const state = String(s.state);
    const acts: Server["acts"] = !oneWord(name) || state === "pending" ? [] : state === "disabled" ? [["enable", "Switch on"]] : [["reconnect", "Connect again"], ["disable", "Switch off"]];
    return [{ name: visible(name), scope: line(s.scope), state, says: STATES[state] ?? line(state), acts, signIn: state === "needs-auth" }];
  });
}

export interface Plugin { id: string; name: string; about: string; from: string; version: string; scope: string; on: boolean; errors: string[]; notes: string[]; /** it can be switched, or updated, from here */ can: boolean; updates: boolean }
export interface Offer { id: string; name: string; from: string; about: string; version: string; count: number; /** where its files come from; "": that cannot be shown in full */ source: string; /** where its marketplace comes from */ market: string }
/** A command that a plugin wants to run to put itself there. The yes goes back with all of it. */
export interface Asks { command: string; more: [string, string][]; mark: string }
const PLACES: Record<string, string> = { user: "all projects", project: "this project", local: "this project, only for you", managed: "your organisation", synced: "claude.ai", session: "only this session" };
const parts = (id: string): [string, string] => [visible(id.split("@")[0]), visible(id.split("@").slice(1).join("@"))];
export function pluginsOf(raw: unknown): { installed: Plugin[]; offered: Offer[] } {
  const v = obj(raw);
  const texts = (x: unknown): string[] => (Array.isArray(x) ? x.map((e) => line(e)).filter(Boolean) : []);
  const own = (id: unknown): id is string => typeof id === "string" && !!id;
  return {
    installed: list(v.installed).filter((p) => own(p.id)).map((p) => {
      const scope = String(p.scope);
      const [name, from] = parts(String(p.id));
      const placed = ["user", "project", "local"].includes(scope);
      return { id: String(p.id), name: from === "builtin" ? line(p.name) || name : name, about: line(p.about), from: from === "builtin" ? "Claude Code" : from, version: p.version === "unknown" ? "" : line(p.version), scope, on: p.on === true, errors: texts(p.errors), notes: texts(p.notes), can: (placed || scope === "synced") && p.required !== true, updates: (placed && !["skills-dir", "builtin"].includes(from)) || scope === "managed" };
    }).sort((a, b) => Number(b.errors.length > 0) - Number(a.errors.length > 0) || a.name.localeCompare(b.name)),
    offered: list(v.offered).filter((p) => own(p.id)).map((p) => {
      const [name, from] = parts(String(p.id));
      return { id: String(p.id), name, from, about: line(p.about), version: line(p.version), count: Number(p.count) || 0, source: clear(p.source) ? p.source : "", market: clear(obj(v.markets)[String(p.id).split("@").slice(1).join("@")]) ? String(obj(v.markets)[String(p.id).split("@").slice(1).join("@")]) : "" };
    }).sort((a, b) => b.count - a.count || a.name.localeCompare(b.name)),
  };
}
/** Nothing in it is hidden or missing. */
const clear = (x: unknown): x is string => typeof x === "string" && !!x.trim() && !/\r/.test(x) && seen(x) === x;
/** What stands there to be read before a yes. Null: not all of it can be shown. */
export function asksOf(raw: unknown): Asks | null {
  const v = obj(raw);
  const more = v.more;
  if (!clear(v.command) || typeof v.mark !== "string" || !v.mark || !Array.isArray(more) || !more.every((m) => Array.isArray(m) && m.length === 2 && m.every(clear))) return null;
  return { command: v.command, more: more as [string, string][], mark: v.mark };
}
/** With each line break and tab as a sign too: a second line is a second command. */
export const signs = (s: string): string => s.replace(/\t/g, "\u21E5\t").replace(/\n/g, "\u23CE\n");
export const placeOf = (scope: string): string => PLACES[scope] ?? visible(scope);
/** With each of the words in its name or in what it is for. */
export function findOffers(all: readonly Offer[], words: string): Offer[] {
  const w = words.toLowerCase().split(/\s+/).filter(Boolean);
  return all.filter((o) => w.every((x) => (o.id + " " + o.about).toLowerCase().includes(x)));
}

export interface Rules { groups: { says: string; rules: { rule: string; source: string }[] }[]; folders: { path: string; source: string }[]; more: boolean }
export function rulesOf(raw: unknown): Rules {
  const v = obj(raw);
  const all = list(v.rules).map((r) => ({ behavior: String(r.behavior), rule: line(r.rule), source: sourceName(line(r.source)) })).filter((r) => r.rule);
  const of = (b: string, says: string) => ({ says, rules: all.filter((r) => r.behavior === b).map(({ rule, source }) => ({ rule, source })) });
  return {
    groups: [of("deny", "Never"), of("ask", "Always asks"), of("allow", "Without a question")].filter((g) => g.rules.length),
    folders: list(v.folders).map((f) => ({ path: line(f.path), source: sourceName(line(f.source)) })).filter((f) => f.path),
    more: v.more === true,
  };
}
const SOURCES: Record<string, string> = { userSettings: "your settings", projectSettings: "the project", localSettings: "this folder, only for you", policySettings: "your organisation", flagSettings: "how it was started", cliArg: "how it was started", session: "this session", command: "a command" };
const sourceName = (s: string): string => SOURCES[s] ?? s;

/** Going through what was said takes the place of what is in the box only when that is empty, or the one shown last. */
export const mayWalk = (box: string, past: readonly Said[], at: number): boolean => !box || (at >= 0 && box === seen(past[at]?.text ?? ""));

export interface Said { text: string; at: number; folder: string }
export const saidOf = (raw: unknown): Said[] => list(raw).flatMap((s) => (typeof s.text === "string" && s.text.trim() ? [{ text: s.text, at: num(s.at) ?? 0, folder: typeof s.folder === "string" ? s.folder : "" }] : []));
export const findSaid = (all: readonly Said[], words: string): Said[] => {
  const w = words.toLowerCase().split(/\s+/).filter(Boolean);
  return all.filter((s) => w.every((x) => s.text.toLowerCase().includes(x)));
};

// ---------------------------------------------------------------- what runs beside it

export interface Task {
  id: string;
  what: "command" | "watcher" | "agent" | "workflow" | "other";
  name: string;
  command: string;
  at: number;
  runs: boolean;
  /** how it ended, in one word of Claude's; empty when nobody says */
  how: string;
  /** a step of the answer that is being written */
  inside: boolean;
  /** there is something to read of it */
  reads: boolean;
  model: string;
  tokens: number | null;
  /** what it does now, in Claude's words */
  does: string;
  /** for something, or for its turn */
  waits: boolean;
  /** of the agents of a workflow that have begun: how many are done, and how many there are */
  done: [number, number] | null;
}

export const KINDS = { command: "Command", watcher: "Watcher", agent: "Agent", workflow: "Workflow", other: "Work" } as const;

/** `can`: one can be stopped and written to from here. */
export function tasksOf(raw: unknown): { tasks: Task[]; can: boolean } {
  const v = obj(raw);
  const tasks = list(v.items).flatMap((t): Task[] => {
    if (typeof t.id !== "string" || !t.id) return [];
    const what = t.what as Task["what"];
    const kind = Object.hasOwn(KINDS, what) ? what : "other";
    const command = line(t.command);
    const [done, begun] = Array.isArray(t.done) ? t.done.map(num) : [null, null];
    return [{ id: t.id, what: kind, name: line(t.name) || command || KINDS[kind], command, at: num(t.at) ?? 0, runs: t.runs === true, how: line(t.how), inside: t.inside === true, reads: t.reads === true, model: line(t.model), tokens: num(t.tokens), does: line(t.does), waits: t.waits === true, done: done !== null && begun ? [done, begun] : null }];
  });
  return { tasks, can: v.can === true };
}

const HOW: Record<string, string> = { completed: "finished", failed: "failed", killed: "stopped", stopped: "stopped" };

/** How long it has run; empty for less than a minute, or when nobody knows. */
export function ranFor(at: number, now: number): string {
  const min = at ? Math.floor((now - at) / 60000) : 0;
  return min < 1 ? "" : min < 60 ? `${min} min` : `${Math.floor(min / 60)} h ${min % 60} min`;
}

export const farOf = (t: Task): string => (t.done ? `${t.done[0]} of ${t.done[1]} agents done` : "");

/** The line under its name. */
export function saysOf(t: Task, now: number): string {
  const since = ranFor(t.at, now);
  const does = t.runs ? (t.waits ? "waits" : "runs") + (since && ` for ${since}`) : (HOW[t.how] ?? "ended");
  return [KINDS[t.what], does, t.runs && farOf(t), t.inside && "a part of this answer", t.model, t.tokens && tokens(t.tokens) + " tokens"].filter(Boolean).join(" · ");
}

/** What one of them has given so far: printed text, a conversation, or the agents of a workflow. */
export interface Gave { text: string; rows: Row[] | null; agents: { id: string; name: string }[] | null; cut: boolean }
export function gaveOf(raw: unknown): Gave {
  const v = obj(raw);
  const named = (all: unknown) => list(all).filter((x) => typeof x.id === "string");
  return {
    text: typeof v.text === "string" ? v.text.trimEnd() : "",
    rows: Array.isArray(v.rows) ? (named(v.rows).filter((r) => typeof r.kind === "string" && (r.text === undefined || typeof r.text === "string")) as unknown as Row[]) : null,
    agents: Array.isArray(v.agents) ? named(v.agents).map((a) => ({ id: a.id as string, name: line(a.name) || "Agent" })) : null,
    cut: v.cut === true,
  };
}

// ---------------------------------------------------------------- the whole talk as text

/** What was said, as Markdown: the person's words and Claude's, and one line for each step between them. */
export function asText(rows: readonly { kind: string; text?: string; name?: string; pictures?: number }[]): string {
  const out: string[] = [];
  for (const r of rows) {
    const text = (r.text ?? "").trim();
    if (r.kind === "person") out.push("## You\n\n" + (text || (r.pictures ? "(a picture)" : "")));
    else if (r.kind === "claude" && text) out.push((out.at(-1)?.startsWith("## Claude") || out.at(-1)?.startsWith("- ") ? "" : "## Claude\n\n") + text);
    else if (r.kind === "tool") out.push("- " + (r.name ?? "a step") + (text ? ": " + text.split("\n")[0].slice(0, 200) : ""));
    else if ((r.kind === "command" || r.kind === "shell" || r.kind === "output") && text) out.push("```\n" + text.replace(/```/g, "'''") + "\n```");
  }
  return out.join("\n\n") + "\n";
}

/** A paste of so many lines is shown small in the box. */
export const isLong = (text: string): boolean => text.length > 2000 || text.split("\n").length > 20;
