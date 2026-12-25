import type { PersonaPart, PersonaSession, PersonaShown, PersonaState, PersonaStill, PersonaTick, PersonaTurn, PersonaUsed, PersonaWait } from "../api";

/** Only what stands in the field at first; the person gives it any name. */
export const NAME = "Varde";
export const NAME_MOST = 40;
export const MODELS = ["fable", "opus", "sonnet", "haiku"];
export const EFFORTS = ["low", "medium", "high", "max"];

export interface Draft {
  /** The folder of the account; null until the person chooses one. */
  account: string | null;
  name: string;
  model: string;
  effort: string;
  open: ReadonlySet<string>;
}

/** What the form begins with: what was saved, and nothing chosen for the person. */
export function draftOf(s: PersonaShown): Draft {
  const b = s.bounds;
  const there = b?.account != null && s.accounts.some((a) => a.configDir === b.account);
  return {
    account: there ? b!.account : null,
    name: b?.name ?? NAME,
    model: b?.model ?? MODELS[0],
    effort: b?.effort ?? "medium",
    open: new Set(s.projects.filter((p) => p.open).map((p) => p.id)),
  };
}

/** The first thing that is missing, or null: then it can be saved. */
export function missing(d: Draft): string | null {
  const name = d.name.trim();
  if (d.account === null) return "Choose an account first.";
  if (!name) return "Give it a name first.";
  if ([...name].length > NAME_MOST) return `The name is longer than ${NAME_MOST} characters.`;
  if (!d.open.size) return "Tick at least one project first.";
  return null;
}

/** The choices of a list, with the saved one when it is none of them. */
export const withOwn = (all: readonly string[], own: string): string[] => (all.includes(own) ? [...all] : [own, ...all]);

/** The newest work first. */
export const sorted = (all: readonly PersonaTick[]): PersonaTick[] => [...all].sort((a, b) => b.seen - a.seen || a.name.localeCompare(b.name) || a.id.localeCompare(b.id));

const DOING: Record<PersonaSession["doing"], string> = {
  works: "Works",
  rests: "Rests",
  asks: "Asks you",
  "broke off": "Broke off",
  ended: "Ended",
  "not known": "Not known",
};
export const doingWord = (d: PersonaSession["doing"]): string => DOING[d] ?? "Not known";

const KIND: Record<PersonaWait["kind"], string> = { question: "Question", open: "Open question", stopping: "Stands still until you answer", permission: "Asks for permission" };
export const kindWord = (w: Pick<PersonaWait, "kind" | "called">): string => (w.called ? w.called + ", " : "") + (w.called ? KIND[w.kind].toLowerCase() : KIND[w.kind]);

const count = (n: number, one: string): string => `${n} ${one}${n === 1 ? "" : "s"}`;

/** "3 hours", as a length of time. */
export function howLong(ms: number): string {
  const hours = Math.max(0, Math.floor(ms / 3_600_000));
  return hours < 1 ? "less than an hour" : hours < 48 ? count(hours, "hour") : count(Math.floor(hours / 24), "day");
}

const list = (all: string[]): string => (all.length < 2 ? all.join("") : all.slice(0, -1).join(", ") + " and " + all[all.length - 1]);

/** The one line about sessions that stand still, or null. */
export function stillLine(all: readonly PersonaStill[], now: number): string | null {
  if (!all.length) return null;
  const names = [...new Set(all.map((s) => s.name))];
  const shown = names.length > 4 ? [...names.slice(0, 3), count(names.length - 3, "more project")] : names;
  const newest = Math.max(...all.map((s) => s.since));
  return `${list(shown)} ${names.length > 1 ? "have" : "has"} stood still for ${howLong(now - newest)}${all.length > 1 ? " or longer" : ""}.`;
}

/** What the overview leaves out, in words. */
export function leftOut(o: PersonaShown["overview"]): string[] {
  return [
    o.hidden_projects ? `${count(o.hidden_projects, "more project")} without a tick.` : "",
    o.quiet_left_out ? `${count(o.quiet_left_out, "quiet project")} left out.` : "",
    o.not_reached.length ? `Not reached: ${o.not_reached.join(", ")}.` : "",
  ].filter(Boolean);
}

export function accountLine(a: PersonaShown["overview"]["accounts"][number]): string {
  const used = [a.five_hour != null ? `5 hours ${a.five_hour}%` : "", a.week != null ? `week ${a.week}%` : ""].filter(Boolean);
  return a.name + ": " + (used.join(", ") || "not known");
}

// ---------------------------------------------------------------- the one that is awake

/** What it does now, in words. `on`: the switch. */
export function stateLine(s: PersonaState, name: string, on = true): string {
  if (!on && s.state === "asleep") return `${name} is off.`;
  const words: Record<PersonaState["state"], string> = {
    asleep: s.tab === null ? `${name} is asleep.` : `${name} has ended by itself. Its last words stand in the terminal.`,
    starts: `${name} starts.`,
    asks: `${name} waits for you: Claude asks something in the terminal.`,
    noTools: `The tools of ${name} did not start, so it cannot look at anything.`,
    works: `${name} thinks.`,
    ready: `${name} listens.`,
  };
  return words[s.state];
}

/** Today's count. It decides nothing, so it promises nothing. */
export const usedLine = (u: PersonaUsed): string => (u.turns || u.usd ? `about $${u.usd.toFixed(2)} today, list price` : "");

/** The buttons beside it. sleep: it is awake and does nothing. stop: it thinks. */
export const buttonsOf = (s: PersonaState["state"]): { stop: boolean; sleep: boolean; again: boolean } => ({ stop: s === "works", sleep: s !== "asleep" && s !== "works", again: s === "noTools" });

/** A click into the field starts it only when nothing is in the way. */
export const mayWake = (s: PersonaShown | null, state: PersonaState | null): boolean => !!s?.on && s.canStart && state?.state === "asleep";

// ---------------------------------------------------------------- the field

export const LONGEST = 20_000;

/** What was pasted or dropped. own: the person said that these are their words. */
export interface Block { text: string; own: boolean }

/** The message as it goes out: what was pasted first, as it stands above the field. */
export function partsOf(blocks: readonly Block[], typed: string): PersonaPart[] {
  const all: PersonaPart[] = blocks.map((b) => (b.own ? { typed: b.text } : { pasted: b.text }));
  return [...all, { typed }].filter((p) => textOf(p).trim() !== "");
}

export const textOf = (p: PersonaPart): string => ("typed" in p ? p.typed : p.pasted);

/** Why it cannot be sent, or null. */
export function tooLong(parts: readonly PersonaPart[]): string | null {
  const long = parts.reduce((n, p) => n + [...textOf(p)].length, 0);
  return long > LONGEST ? `A message has at most ${LONGEST} characters. This one has ${long}.` : null;
}

interface Key { key: string; shiftKey: boolean; isComposing: boolean; keyCode: number; altKey: boolean; ctrlKey: boolean; metaKey: boolean }

/** What a key does in the field. Enter that ends a word of an input method sends nothing. */
export function keyDoes(e: Key, thinks: boolean): "send" | "stop" | null {
  if (e.isComposing || e.keyCode === 229) return null;
  if (e.key === "Enter" && !e.shiftKey && !e.altKey && !e.ctrlKey && !e.metaKey) return "send";
  return e.key === "Escape" && thinks ? "stop" : null;
}

/** A button that has just appeared under the pointer takes no click yet. */
export const CALM_MS = 600;
export const calm = (since: number, now: number): boolean => now - since >= CALM_MS;

// ---------------------------------------------------------------- the talk

export type Piece = { text: string } | { ref: string };

/** An answer with its short names. One that is not known, or from before `since`, stays text. */
export function pieces(text: string, at: number, known: Readonly<Record<string, unknown>>, since: number): Piece[] {
  const out: Piece[] = [];
  let from = 0;
  for (const m of at < since ? [] : text.matchAll(/(^|[^\w-])([sqd]-[0-9a-f]{4,32})(?![\w-])/g)) {
    const [, before, ref] = m;
    if (!Object.prototype.hasOwnProperty.call(known, ref)) continue;
    const begin = (m.index ?? 0) + before.length;
    if (begin > from) out.push({ text: text.slice(from, begin) });
    out.push({ ref });
    from = begin + ref.length;
  }
  if (from < text.length) out.push({ text: text.slice(from) });
  return out;
}

const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/** The same for all times of one day. */
export function dayKey(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

export function dayLine(ms: number, now: number): string {
  const d = new Date(ms);
  if (dayKey(ms) === dayKey(now)) return "Today";
  const n = new Date(now);
  if (dayKey(ms) === dayKey(new Date(n.getFullYear(), n.getMonth(), n.getDate() - 1).getTime())) return "Yesterday";
  return `${DAYS[d.getDay()]} ${d.getDate()} ${MONTHS[d.getMonth()]}${d.getFullYear() === n.getFullYear() ? "" : " " + d.getFullYear()}`;
}

/** "21:40", and the day when it is another one. */
export function timeOf(ms: number, now: number): string {
  const d = new Date(ms);
  const time = `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  return dayKey(ms) === dayKey(now) ? time : `${d.getDate()} ${MONTHS[d.getMonth()].slice(0, 3)} ${time}`;
}

/** What has become of a message, in words; null: nothing has to be said. */
export function turnLine(t: PersonaTurn, now: number): string | null {
  if (t.state === "waits") return "Waits for its turn.";
  if (t.state === "sent" || t.state === "answers") return null;
  const e = t.end;
  if (!e || e.end === "answered") return null;
  if (e.end === "stopped") return "You stopped it here.";
  if (e.end === "blocked") return "Claude did not take this message.";
  if (e.end === "failed") return e.why;
  return e.until ? `Its account is at a usage limit until ${timeOf(e.until, now)}.` : "Its account is at a usage limit.";
}

/** What can be done with a message that has not been answered. */
export function turnActs(t: PersonaTurn): { back: string | null; send: string | null } {
  if (t.state === "waits") return { back: "Take back", send: null };
  if (t.state !== "held") return { back: null, send: null };
  // One that reached Claude cannot be taken back; only the question goes away.
  const reached = t.answer !== null || t.end?.end === "limit" || t.end?.end === "blocked";
  return { back: reached ? "Leave it" : "Take back", send: "Send again" };
}

/** Who a message is from, when it is not the person. */
export const fromLine = (t: Pick<PersonaTurn, "speaker">): string | null => (t.speaker === "owner" ? null : t.speaker === "tether" ? "Tether asked for a note for the next talk." : "Not from you: this stood in the session, and Tether did not send it.");

// ---------------------------------------------------------------- the side

export interface Waits extends PersonaWait { project: string }

/** What waits in every project: first what stops a session, then as the overview orders it. */
export function waitsOf(o: PersonaShown["overview"]): Waits[] {
  const all = o.projects.flatMap((p) => p.waits.map((w) => ({ ...w, project: p.name })));
  const stops = (w: Waits) => w.kind === "stopping" || w.kind === "permission";
  return [...all.filter(stops), ...all.filter((w) => !stops(w))];
}

/** The ids with this one a place further up. */
export function movedUp(ids: readonly string[], id: string): string[] {
  const at = ids.indexOf(id);
  const out = [...ids];
  if (at > 0) [out[at - 1], out[at]] = [out[at], out[at - 1]];
  return out;
}

/** The same as long as it would look the same: the time of the look and the count alone change nothing. */
export const looks = (s: PersonaShown): string => JSON.stringify({ ...s, overview: { ...s.overview, at: "" }, today: null });
