// What the mark at the top of the screen says. Without a page, so it can be table-tested.
import type { Sign } from "../ui/icons";
import { visible } from "../unseen";

export interface Ask { id: number; tab: string | null; session: string; cwd: string; tool: string; input: unknown; /** when it was asked */ at: number; /** "local", or the paired machine it stands on, and its name */ machine: string; label: string; /** too large to be shown: `input` is missing */ long: boolean; /** its machine does not answer now */ away: boolean; /** what it can be answered with; none: an older Tether, which takes a yes and a no */ ways: Way[]; /** the agent that asks; "": the session itself */ agent: string; /** what was answered; whether Claude has taken it is not known yet */ sent: string | null; /** Claude still asks after that */ ignored: boolean; /** Claude may not listen to an answer from here */ doubt: boolean }
/** One answer that a card offers, as the machine of its session has worked it out. */
export interface Way { id: string; label: string; /** what it changes beyond this once */ what: string; /** own words can go along */ words: boolean; main: boolean }
/** Put aside for the person, on this machine ("local") or a paired one. */
export interface Put { machine: string; label: string; uid: number; at: number; id: string; kind: "question" | "open"; ask: string; options: { label: string; what: string }[]; recommended: number | null; because: string; more: { steps: string[] }; project: string; by: { title: string } }
export interface Waiting { id: string; title: string }
export interface LimitWindow { name: string; percent: number; resetsAt: number | null }
export interface Limits { account: string; windows: LimitWindow[]; at: number }
export interface Talk { stage: "permission" | "listening" | "heard" | "failed"; text: string }
export interface NotchState { asks: Ask[]; waiting: Waiting[]; put: Put[]; limits: Limits[]; talk: Talk | null; sessions: Waiting[]; /** the card was there before the words */ seen: boolean }
export interface Option { label: string; description: string }
export interface Question { question: string; header: string; options: Option[]; multi: boolean }

const obj = (v: unknown): Record<string, unknown> => (v && typeof v === "object" ? (v as Record<string, unknown>) : {});
const str = (v: unknown): string => (typeof v === "string" ? v : "");

/** The questions of an ask, or null when it is no question or has a shape this build cannot show. */
export function questionsOf(a: Ask): Question[] | null {
  if (a.tool !== "AskUserQuestion") return null;
  const all = obj(a.input).questions;
  if (!Array.isArray(all) || !all.length) return null;
  const out = all.map((q) => {
    const o = obj(q);
    const options = Array.isArray(o.options) ? o.options.map((x) => ({ label: str(obj(x).label), description: str(obj(x).description) })) : [];
    return { question: str(o.question), header: str(o.header), options, multi: o.multiSelect === true };
  });
  return out.every((q) => q.question && q.options.length && q.options.every((o) => o.label)) ? out : null;
}

/** What a question carries that its choices do not show, such as a preview; "" for most. */
export function beside(a: Ask): string {
  const { questions, ...others } = obj(a.input);
  const left: string[] = [];
  const add = (of: string, rest: Record<string, unknown>) => {
    for (const [k, v] of Object.entries(rest)) if (v !== undefined && v !== null && v !== "") left.push((of && of + ", ") + k + ": " + (typeof v === "string" ? v : JSON.stringify(v)));
  };
  add("", others);
  for (const q of Array.isArray(questions) ? questions : []) {
    const { question, header: _header, options, multiSelect: _multi, ...rest } = obj(q);
    add(str(question), rest);
    for (const o of Array.isArray(options) ? options : []) {
      const { label, description: _description, ...more } = obj(o);
      add(str(label), more);
    }
  }
  return visible(left.join("\n"));
}

const WRITTEN = "WrittenQuestion";

/** The question a session ended its reply with. It takes own words only, which are typed at its prompt. */
export function writtenOf(a: Ask): string | null {
  const all = obj(a.input).questions;
  return a.tool === WRITTEN && Array.isArray(all) ? str(obj(all[0]).question) || null : null;
}

/** The form of a tool server, or an address that it wants opened. It is filled in on the page of its session. */
export const isForm = (a: Ask): boolean => a.tool === "Elicitation";

export const messageOf = (a: Ask): string => str(obj(a.input).message);

export const isWritten = (a: Ask): boolean => a.tool === WRITTEN;

/** The whole reply, where it says more than its question: what a yes would allow may stand above it, or in the code below it. */
export function replyOf(a: Ask): string | null {
  const text = str(obj(a.input).text).trim();
  return isWritten(a) && text && text !== writtenOf(a) ? text : null;
}

/** Where words can go: first to the session whose question was shown when the person began, then as they came. */
export function talkTo(all: Waiting[], asked: string | null): Waiting[] {
  return [...all.filter((s) => s.id === asked), ...all.filter((s) => s.id !== asked)];
}

/** What holds a session in the middle of its work, to be shown before everything that rests, and how many
 * there are like it. One whose machine does not answer hides nothing: it is shown when nothing else is there. */
export function first(s: Pick<NotchState, "asks" | "waiting" | "put">): { ask: Ask; of: number } | null {
  const held = s.asks.filter((a) => !isWritten(a) && waits(a));
  const near = held.filter((a) => !a.away);
  const some = near.length || s.waiting.length || resting(s).some((r) => !isAsk(r) || !r.away) ? near : held;
  return some.length ? { ask: some[0], of: some.length } : null;
}

/** It waits for the person: nothing was sent yet, or Claude has not taken it. */
export const waits = (a: Ask): boolean => a.sent === null || a.ignored;

export const TERMINAL = "terminal";
/** Said without a yes to anything. */
const NOT_YES = ["no", "stop", "keep", TERMINAL];

/** The answers of a card by what they are: those that let Claude go on, the no that takes words, a no without, and the terminal. */
export function waysOf(a: Ask): { yes: Way[]; words: Way | null; no: Way[]; terminal: Way | null } {
  const has = (f: (w: Way) => boolean): Way | null => a.ways.find(f) ?? null;
  return {
    // Nobody says yes to what cannot be read here.
    yes: a.long ? [] : a.ways.filter((w) => !NOT_YES.includes(w.id)),
    words: has((w) => w.words),
    no: a.ways.filter((w) => !w.words && NOT_YES.includes(w.id) && w.id !== TERMINAL),
    terminal: has((w) => w.id === TERMINAL),
  };
}

export const DOUBT = "Claude may take this answer in its terminal only. If so, you see it here.";

/** Whether a yes or no here is enough, on a card without ways. A plan is read in the terminal, and so is what cannot be shown. */
export const yesOrNo = (a: Ask): boolean => !a.long && a.tool !== "AskUserQuestion" && a.tool !== "ExitPlanMode" && !isWritten(a) && !isForm(a);

const MCP = /^mcp__(.+?)__(.+)$/;

/** What Claude wants to do, in a few words. */
export function wants(a: Ask): string {
  if (isForm(a)) return (str(obj(a.input).server).replace(/_/g, " ") || "A tool server") + " asks you";
  const m = MCP.exec(a.tool);
  if (m) return "Use " + m[2].replace(/_/g, " ") + " from " + m[1].replace(/_/g, " ");
  switch (a.tool) {
    case "Bash":
    case "PowerShell": return "Run a command";
    case "Write": return "Write a file";
    case "Edit":
    case "NotebookEdit": return "Change a file";
    case "Read": return "Read a file";
    case "WebFetch": return "Open a web page";
    case "WebSearch": return "Search the web";
    case "AskUserQuestion": return "A question for you";
    case "ExitPlanMode": return "A plan to read";
    case WRITTEN: return "A question in its reply";
    default: return "Use " + a.tool;
  }
}

export { visible };

/** Everything a yes would allow, unshortened: nobody should say yes to a part. */
export const details = (a: Ask): string => visible(whole(a));

function whole(a: Ask): string {
  const i = obj(a.input);
  if (isForm(a)) {
    const fields = (Array.isArray(i.fields) ? i.fields : []).map((f) => "• " + str(obj(f).title) + (obj(f).required === true ? "" : " (if you like)"));
    return [str(i.message), str(i.url), ...fields, "", "Answer it on the page of the session."].filter((l, n, all) => l || n === all.length - 2).join("\n");
  }
  const everywhere = a.tool === "Edit" && i.replace_all === true;
  const part = (sign: string, v: unknown): string => (typeof v === "string" ? "\n" + sign + " " + lines(v) : "");
  // What is asked for beside it: running outside the sandbox, for one. And what should be text and is not: it is shown raw.
  const more = (...shown: string[]): string => {
    const rest = Object.entries(i).filter(([k, v]) => !(shown.includes(k) && typeof v === "string") && !(k === "replace_all" && everywhere));
    return rest.length ? "\n\n" + rest.map(([k, v]) => k + ": " + JSON.stringify(v)).join("\n") : "";
  };
  if ((a.tool === "Bash" || a.tool === "PowerShell") && str(i.command)) return str(i.command) + more("command", "description");
  if (a.tool === "Edit" && str(i.file_path)) return str(i.file_path) + "\n" + part("-", i.old_string) + part("+", i.new_string) + (everywhere ? "\n\n(everywhere in the file)" : "") + more("file_path", "old_string", "new_string");
  if (a.tool === "Write" && str(i.file_path)) return str(i.file_path) + "\n\n" + str(i.content) + more("file_path", "content");
  if (a.tool === "ExitPlanMode" && str(i.plan)) return str(i.plan) + more("plan");
  return JSON.stringify(i, null, 2);
}

const lines = (v: string): string => v.replace(/\n/g, "\n  ");

/** How many lines are hidden below what a box shows. `pad`: the empty space under its last line. */
export const linesBelow = (b: { scrollHeight: number; clientHeight: number; scrollTop: number }, line: number, pad: number): number =>
  Math.max(0, Math.ceil((b.scrollHeight - b.clientHeight - b.scrollTop - pad - 1) / line));

/** The last folder of a path, for a title. */
export const folder = (cwd: string): string => cwd.split(/[\\/]/).filter(Boolean).pop() ?? cwd;

/** Where it is asked: the folder, and the machine when it is another one. */
export const where = (a: Ask): string => folder(a.cwd) + (a.label ? " on " + a.label : "");

/** The answers as Claude wants them, or null while a question is open. Own words go before a choice. */
export function answers(qs: Question[], chosen: ReadonlyMap<string, readonly string[]>, own?: ReadonlyMap<string, string>): Record<string, string> | null {
  const out: Record<string, string> = {};
  for (const q of qs) {
    const mine = own?.get(q.question)?.trim();
    if (mine) {
      out[q.question] = mine;
      continue;
    }
    // in the order they are shown, not the order of the clicks
    const c = q.options.map((o) => o.label).filter((l) => chosen.get(q.question)?.includes(l));
    if (!c.length) return null;
    out[q.question] = c.join(", ");
  }
  return out;
}

export const putKey = (p: Put): string => p.machine + "|" + p.uid + "|" + p.at;

/** What holds no session up and may lie there for hours, shown one at a time: replies that end with a question, and what was put aside. */
export const resting = (s: Pick<NotchState, "asks" | "put">): (Ask | Put)[] => [...s.asks.filter((a) => isWritten(a) && !a.away), ...s.put, ...s.asks.filter((a) => isWritten(a) && a.away)];
export const isAsk = (r: Ask | Put): r is Ask => "tool" in r;
/** The sign before it: filled when a session waits for the answer, empty when it works on without. */
export const signFor = (r: Ask | Put): Sign => (isAsk(r) ? "needs" : "later");
export const restKey = (r: Ask | Put): string => (isAsk(r) ? "ask " + r.id : putKey(r));

/** What was said, as an answer to what was put aside: one of its choices when nothing else was said, or the words themselves. */
export function putAnswer(p: Put, said: string): { choice: string | null; comment: string } {
  const choice = p.options.length ? meant({ question: p.ask, header: "", multi: false, options: p.options.map((o) => ({ label: o.label, description: o.what })) }, said) : null;
  return { choice, comment: choice ? "" : said.trim() };
}

/** The question put aside that words are for: the one they were meant for, as long as it waits. */
export const meantFor = (put: Put[], target: string, shown: Put | undefined): Put | undefined => put.find((p) => putKey(p) === target) ?? shown;

const words = (s: string): string[] => s.toLowerCase().normalize("NFKD").replace(/\p{M}/gu, "").match(/[\p{L}\p{N}]+/gu) ?? [];
const NUMBERS = [["1", "one", "first"], ["2", "two", "second"], ["3", "three", "third"], ["4", "four", "fourth"]];
/** Said around a name without changing what is meant. */
const AROUND = new Set(["the", "option", "number", "answer", "please", "choose", "take", "pick", "use", "i", "want", "would", "like", "think", "go", "with", "is", "fine"]);

/** The one option somebody means by what they said, or null when it is none of them, could be two, or
 * when more was said: "don't delete it before Friday" is not "Delete". */
export function meant(q: Question, said: string): string | null {
  const s = words(said);
  // "(Recommended)" is not a part of the name
  const names = q.options.map((o) => words(o.label.replace(/\(.*?\)/g, "")));
  const text = " " + s.join(" ") + " ";
  const named = names.flatMap((n, i) => (n.length && text.includes(" " + n.join(" ") + " ") ? [i] : []));
  // "Use Postgres 16" also says "Postgres": the longest name that holds the others is meant
  const longest = named.filter((i) => named.every((j) => i === j || (" " + names[i].join(" ") + " ").includes(" " + names[j].join(" ") + " ")));
  if (named.length) {
    if (longest.length !== 1) return null;
    const { label } = q.options[longest[0]];
    const own = new Set(names[longest[0]]);
    // What stands in brackets counts only where all of the label is said: "not delete" is not "Delete (not recommended)".
    const rest = words(text.replace(" " + words(label).join(" ") + " ", " "));
    return rest.every((w) => own.has(w) || AROUND.has(w)) ? label : null;
  }
  // a number counts only when little else was said
  // "the third one": that "one" is no number
  const rest = s.filter((w, i) => !AROUND.has(w) && !(w === "one" && NUMBERS.some((all) => all[2] === s[i - 1])));
  const n = rest.length === 1 ? NUMBERS.findIndex((all) => all.includes(rest[0])) : -1;
  return q.options[n]?.label ?? null;
}

/** "resets in 2 h"; empty without a time. */
export function until(at: number | null, now: number): string {
  if (at == null || at <= now) return "";
  const m = Math.ceil((at - now) / 60);
  return "resets in " + (m < 60 ? m + " min" : m < 48 * 60 ? Math.round(m / 60) + " h" : Math.round(m / 1440) + " d");
}

/** What stands behind a bar. A number that is not of today says how old it is, and no more. */
export function tail(w: LimitWindow, at: number, now: number): string {
  const h = Math.floor((now - at) / 3600);
  const more = h < 3 ? until(w.resetsAt, now) : h < 48 ? h + " h old" : Math.floor(h / 24) + " d old";
  return Math.round(w.percent) + "%" + (more ? ", " + more : "");
}
export const isOld = (at: number, now: number): boolean => now - at >= 3 * 3600;

export const level = (percent: number): "" | "warn" | "full" => (percent >= 90 ? "full" : percent >= 75 ? "warn" : "");
