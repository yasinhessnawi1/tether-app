// Who needs the person: one queue out of all the places that know of it. No page in here, so the rules
// can be tested as a table.
import { details, folder, isForm, isWritten, messageOf, questionsOf, visible, waits, wants, writtenOf, type Ask } from "../notch/pure";
import { quoted } from "../ui/messages-pure";

/** A session of the list whose sign says that it waits, or that something broke. */
export interface FromList { machine: string; id: string; title: string; error: boolean; /** since when the registry says that it waits; 0: it does not. That outlasts a restart, what a tab says does not. */ since: number; /** its account is signed out, as Tether itself found out */ signedOut?: string | null }
/** A tab whose program says so of itself. What it says is only text: any printed file can send it. */
export interface FromTab { tab: string; machine: string; /** null until its session is known */ id: string | null; title: string; error: boolean; msg: string; since: number; /** what Tether itself says of it */ why?: string }

export interface Sources { asks: readonly Ask[]; list: readonly FromList[]; tabs: readonly FromTab[]; /** a room of the agents has used up its messages */ room: boolean }

/** hook: Claude's own question, which stops it. terminal: what a program says. written: the question a reply ended with, which can lie there for hours. */
export type Kind = "hook" | "terminal" | "written";
export interface Wait {
  key: string;
  kind: Kind;
  title: string;
  text: string;
  error: boolean;
  /** When it began, in ms; 0 where nobody says. */
  at: number;
  /** The question itself, where Tether has it. */
  ask: Ask | null;
  session: { machine: string; id: string } | null;
  /** Its terminal here. */
  tab: string | null;
  /** What was asked, to know something new from the same again. */
  mark: Mark;
}
export interface Mark { ask: string; said: string; since: number }

export const ROOM = "room";
/** The machine belongs to it: an id could stand on two. */
export const keyOf = (machine: string, id: string): string => machine + "|" + id;

const LONGEST = 200;
const short = (s: string): string => {
  const line = s.replace(/\s+/g, " ").trim();
  return line.length > LONGEST ? line.slice(0, LONGEST) + "…" : line;
};

/** What Claude's own question says, as it is. */
export function askText(a: Ask): string {
  const by = a.agent ? "agent " + visible(a.agent) + ": " : "";
  if (a.ignored) return "Claude still asks. Your answer was not taken.";
  const written = writtenOf(a);
  if (written) return short(visible(written));
  const qs = questionsOf(a);
  if (qs) return by + short(visible(qs[0].question)) + (qs.length > 1 ? ` (and ${qs.length - 1} more)` : "");
  if (isForm(a)) return by + visible(wants(a)) + (a.long ? "" : ": " + short(visible(messageOf(a))));
  const what = a.long || a.tool === "ExitPlanMode" || a.tool.startsWith("mcp__") ? "" : short(details(a));
  return by + visible(wants(a)) + (what && what !== "{}" ? ": " + what : "");
}

const RANK: Record<Kind, number> = { hook: 0, terminal: 1, written: 2 };

/**
 * One row for each session, whatever knows of it. `seen`: when Tether first saw each, for those that
 * do not say since when.
 */
export function queue(s: Sources, seen: ReadonlyMap<string, number> = new Map()): Wait[] {
  const out = new Map<string, Wait>();
  const ofTab = new Map(s.tabs.map((t) => [t.tab, t.id === null ? "tab|" + t.tab : keyOf(t.machine, t.id)]));
  const titles = new Map(s.list.map((l) => [keyOf(l.machine, l.id), l.title]));
  for (const a of s.asks) {
    if (!waits(a)) continue;
    // The tab knows better which session it shows: one that went on under another id is still the same.
    const key = (a.tab !== null && ofTab.get(a.tab)) || (a.session ? keyOf(a.machine, a.session) : "tab|" + (a.tab ?? a.id));
    const had = out.get(key);
    const kind: Kind = isWritten(a) ? "written" : "hook";
    // Of two in one session the one that stops it, then the older one.
    if (had && (RANK[had.kind] < RANK[kind] || (had.kind === kind && had.at <= a.at))) continue;
    out.set(key, {
      key, kind, ask: a, at: a.at, tab: a.tab, error: false,
      title: titles.get(key) ?? folder(a.cwd),
      text: askText(a),
      session: a.session ? { machine: a.machine, id: a.session } : null,
      mark: { ask: a.at + (a.ignored ? " still" : ""), said: "", since: 0 },
    });
  }
  for (const t of s.tabs) {
    const key = ofTab.get(t.tab)!;
    const said = t.msg.trim();
    const had = out.get(key);
    if (had && had.kind !== "written") {
      had.tab ??= t.tab;
      if (!titles.has(key)) had.title = t.title;
      continue;
    }
    out.set(key, {
      key, kind: "terminal", ask: had?.ask ?? null, at: t.since, tab: t.tab, error: t.error,
      title: titles.get(key) ?? t.title,
      text: t.why ?? (said ? "says " + quoted(short(said)) : t.error ? "Stopped with an error in its tab" : "Waits for you in its tab"),
      session: t.id === null ? null : { machine: t.machine, id: t.id },
      mark: { ask: "", said, since: 0 },
    });
  }
  for (const l of s.list) {
    const key = keyOf(l.machine, l.id);
    const had = out.get(key);
    const again = l.signedOut ? "Sign in again: " + l.signedOut : "";
    if (had && had.kind !== "written") {
      if (had.kind !== "terminal") continue;
      if (again) had.text = again;
      had.at ||= l.since;
      had.mark.since ||= l.since;
      continue;
    }
    out.set(key, {
      key, kind: "terminal", ask: had?.ask ?? null, at: l.since, tab: had?.tab ?? null, error: l.error,
      title: l.title,
      text: again || (l.error ? "Stopped with an error in its terminal" : "Waits for you in its terminal"),
      session: { machine: l.machine, id: l.id },
      mark: { ask: "", said: "", since: l.since },
    });
  }
  // No one session: the agents of a room stand still together.
  if (s.room) out.set(ROOM, { key: ROOM, kind: "hook", title: "Agents", text: "They wait for you in a room, and go on when you write or say so", error: false, at: 0, ask: null, session: null, tab: null, mark: { ask: "room", said: "", since: 0 } });
  const all = [...out.values()].map((w) => ({ ...w, at: w.at || (seen.get(w.key) ?? 0) }));
  // One of which nothing is known has only just come.
  const when = (w: Wait) => w.at || Infinity;
  return all.sort((a, b) => RANK[a.kind] - RANK[b.kind] || (when(a) === when(b) ? 0 : when(a) - when(b)) || (a.key < b.key ? -1 : 1));
}

// ---------------------------------------------------------------- later

/** Put aside by the person. `quiet`: since then it was not seen to wait. */
export interface Aside extends Mark { at: number; quiet?: number }
export type Later = Record<string, Aside>;

/** So long a session must be seen not to wait before the next time counts as new. */
export const QUIET_MS = 5000;
const FORGET_MS = 30 * 24 * 3600_000;
const MOST = 200;

/** Nothing new since. What one side does not say (words that come a moment later, a start of which the time is not known) is no difference. */
export function same(was: Mark, now: Mark): boolean {
  if (now.ask) return now.ask === was.ask;
  const differs = (a: string | number, b: string | number) => !!a && !!b && a !== b;
  return !differs(was.said, now.said) && !differs(was.since, now.since);
}

/** What stays put aside. `known`: the sessions that were looked at now, waiting or not; of others nothing is said. */
export function laterNow(had: Later, all: readonly Wait[], known: ReadonlySet<string>, now: number): Later {
  const out: Later = {};
  const by = new Map(all.map((w) => [w.key, w]));
  for (const [key, a] of Object.entries(had)) {
    const w = by.get(key);
    if (w) {
      if (!same(a, w.mark)) continue;
      const { quiet: _, ...rest } = a;
      out[key] = { ...rest, said: a.said || w.mark.said, since: a.since || w.mark.since };
    } else if (known.has(key)) {
      const quiet = a.quiet ?? now;
      if (now - quiet < QUIET_MS) out[key] = { ...a, quiet };
    } else if (now - a.at < FORGET_MS) out[key] = a;
  }
  return out;
}

export function putAside(had: Later, w: Wait, now: number): Later {
  const all = Object.entries({ ...had, [w.key]: { ...w.mark, at: now } });
  return Object.fromEntries(all.sort((a, b) => b[1].at - a[1].at).slice(0, MOST));
}

export function parseLater(raw: string | null): Later {
  const out: Later = {};
  try {
    const v: unknown = JSON.parse(raw ?? "{}");
    if (!v || typeof v !== "object" || Array.isArray(v)) return out;
    for (const [k, a] of Object.entries(v as Record<string, Partial<Aside> | null>)) {
      if (a && typeof a.ask === "string" && typeof a.said === "string" && typeof a.since === "number" && typeof a.at === "number") out[k] = { ask: a.ask, said: a.said, since: a.since, at: a.at };
    }
  } catch {
    /* nothing is put aside */
  }
  return out;
}

// ---------------------------------------------------------------- the rows on screen

/** So long after the last move of the pointer the rows still stand. */
export const HOLD_MS = 1000;

/** Rows do not move away under a hand: while the pointer moves in the sidebar and a moment longer, and while a button is down. */
export class Hold {
  private until = 0;
  private down = false;

  moved(now: number): void {
    this.until = now + HOLD_MS;
  }
  pressed(now: number, down: boolean): void {
    this.down = down;
    this.moved(now);
  }
  /** Who types does not point at anything. */
  typed(): void {
    this.until = 0;
    this.down = false;
  }
  /** How long still, in ms; 0: nothing holds. A button that is down says when it is let go. */
  left(now: number): number {
    return this.down ? Infinity : Math.max(0, this.until - now);
  }
}

export const ROWS = 3;
export interface Row { wait: Wait; /** it needs the person no more, and leaves when nothing holds */ gone: boolean }
/** Which rows are drawn. While something holds, those that stand there stay, also when there are none: a new one would move the whole list. */
export function drawn(shown: readonly Wait[], now: readonly Wait[], held: boolean, all = false): Row[] {
  if (!held) return (all ? now : now.slice(0, ROWS)).map((wait) => ({ wait, gone: false }));
  const by = new Map(now.map((w) => [w.key, w]));
  return shown.map((w) => ({ wait: by.get(w.key) ?? w, gone: !by.has(w.key) }));
}
