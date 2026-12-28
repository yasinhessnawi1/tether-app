import type { PersonaAct, PersonaChanged, PersonaCounted, PersonaGoes, PersonaNote, PersonaOne, PersonaPart, PersonaPassed, PersonaSession, PersonaShown, PersonaState, PersonaStill, PersonaTick, PersonaTurn, PersonaUsed, PersonaWait, RightMain, RightThrough } from "../api";
import type { Sign } from "../ui/icons";

/** Only what stands in the field at first; the person gives it any name. */
export const NAME = "Varde";
export const NAME_MOST = 40;
export const MODELS = ["fable", "opus", "sonnet", "haiku"];
export const EFFORTS = ["low", "medium", "high", "max"];

export interface Draft {
  /** The folders of all accounts, in the order of the person. */
  order: readonly string[];
  /** Those of them with a tick. */
  accounts: ReadonlySet<string>;
  name: string;
  model: string;
  effort: string;
  open: ReadonlySet<string>;
}

/** All accounts: first as they stand in `order`, then the others. */
export const ordered = (order: readonly string[], all: PersonaShown["accounts"]): string[] => {
  const dirs = all.map((a) => a.configDir);
  return [...order.filter((d) => dirs.includes(d)), ...dirs.filter((d) => !order.includes(d))];
};

/** What the form begins with: what was saved. At first every account that is signed in has a tick; only saving makes it count. */
export function draftOf(s: PersonaShown): Draft {
  const b = s.bounds;
  const saved = b?.accounts ?? [];
  const on = saved.length ? saved : s.accounts.filter((a) => a.loggedIn).map((a) => a.configDir);
  const order = ordered(saved, s.accounts);
  return {
    order,
    accounts: new Set(order.filter((d) => on.includes(d))),
    name: b?.name ?? NAME,
    model: b?.model ?? MODELS[0],
    effort: b?.effort ?? "medium",
    open: new Set(s.projects.filter((p) => p.open).map((p) => p.id)),
  };
}

/** The first thing that is missing, or null: then it can be saved. */
export function missing(d: Draft): string | null {
  const name = d.name.trim();
  if (!d.accounts.size) return "Tick at least one account first.";
  if (!name) return "Give it a name first.";
  if ([...name].length > NAME_MOST) return `The name is longer than ${NAME_MOST} characters.`;
  if (!d.open.size) return "Tick at least one project first.";
  return null;
}

/** The choices of a list, with the saved one when it is none of them. */
export const withOwn = (all: readonly string[], own: string): string[] => (all.includes(own) ? [...all] : [own, ...all]);

/** The newest work first. */
export const sorted = (all: readonly PersonaTick[]): PersonaTick[] => [...all].sort((a, b) => b.seen - a.seen || a.name.localeCompare(b.name) || a.id.localeCompare(b.id));

/** Where a project lies. What was added to it must be seen, so all of its folders are counted. */
export function folderLine(p: Pick<PersonaTick, "folders">): string {
  const [first, ...more] = p.folders;
  return first ? `${first.machine}, ${first.folder}${more.length ? ` and ${count(more.length, "more folder")}` : ""}` : "";
}
export const folderList = (p: Pick<PersonaTick, "folders">): string => p.folders.map((f) => `${f.machine}, ${f.folder}`).join("\n");

/** What the settings say before anything else. `on`: the switch. */
export const setupTexts = (on: boolean): string[] => [
  "Choose which accounts it thinks on, what it is called, and which projects it may see. Nothing starts by itself. " +
    (on ? "It is switched on, so it starts when you click into the field or send something." : "When you have saved, switch it on at the top. From then on it starts when you click into the field or send something.") +
    " Until then this tab only shows an overview that Tether makes without a model.",
  "Talking to it uses the accounts you tick, one at a time. Once in a longer talk it also uses it without a click: after 50 quiet minutes Tether asks it for a note for the next talk, and then it ends. " + USED_WHAT,
  "What you say to it, and what it reads, stands as plain text in two places on this computer: in Tether's own folder, under persona, and in Claude's transcript, under projects in the folder of each account it has been on, or was only started on. Tether does not show that transcript among your sessions. Both stay when you switch it off.",
];

/** Above the accounts: how it goes from one to the next, and what that means for them. */
export const ACCOUNT_TEXTS = [
  "It stays on one account until 90% of its 5-hour or weekly limit is used, or the limit is met. Then it goes on by itself, in the same conversation, on the first one in this order that has room. When all are full it waits, and goes on when the first one is free.",
  "What you say, and what it reads of your projects, then also belongs to each account with a tick, and Anthropic's terms do not say whether changing accounts this way is allowed.",
  "When you take away the tick of an account that has the talk in its folder, the talk ends at once and the next one is a new conversation. What was said until then stays in that folder. An account it was never started on has nothing of it, and the talk goes on.",
];

/** About accounts with a tick that cannot be used as they are. */
export const signedOut = (s: Pick<PersonaShown, "accounts">, on: ReadonlySet<string>): string | null => {
  const ticked = s.accounts.filter((a) => on.has(a.configDir));
  const out = ticked.filter((a) => !a.loggedIn).map((a) => a.name);
  if (!out.length) return null;
  const are = `${list(out)} ${out.length > 1 ? "are" : "is"} signed out, so `;
  return out.length === ticked.length ? `${are}it cannot start. Log in first.` : `${are}passed over until you log in.`;
};

const DOING: Record<PersonaSession["doing"], string> = {
  works: "Works",
  rests: "Rests",
  "rests, with work in the background": "Rests, more in the background",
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
  if (s.waits !== null && s.state === "asleep") return `${name} waits. ${s.waits} It goes on by itself when one has room, while Tether runs.`;
  const words: Record<PersonaState["state"], string> = {
    asleep: s.tab === null ? `${name} is asleep.` : `${name} has ended by itself. Its last words stand in the terminal.`,
    starts: `${name} starts.`,
    slow: `${name} takes long to start. Claude may be asking something in the terminal.`,
    asks: `${name} waits for you: Claude asks something in the terminal.`,
    noTools: `The tools of ${name} did not start, so it cannot look at anything.`,
    works: `${name} thinks.`,
    ready: `${name} listens.`,
  };
  return words[s.state];
}

/** Beside those words. */
export const signOf = (s: PersonaState): Sign => (needsTerminal(s.state) ? (s.state === "noTools" ? "error" : "needs") : s.state === "works" || s.state === "starts" ? "work" : s.state === "ready" ? "done" : s.waits !== null ? "limit" : s.tab === null ? "ended" : "error");

/** These show the terminal by themselves: the answer is there, or the reason. */
export const needsTerminal = (s: PersonaState["state"]): boolean => s === "slow" || s === "asks" || s === "noTools";

/** Today's count. It decides nothing, so it promises nothing. */
export const USED_WHAT = "What it has used is shown by list price. With a subscription that is not a bill: it only says how much it weighs on the limits of the account.";
export const usedLine = (u: PersonaUsed, account: string | null = null): string => [account ? `on ${account}` : "", u.turns || u.usd ? `about $${u.usd.toFixed(2)} today, list price` : ""].filter(Boolean).join(", ");

/** The buttons beside it. sleep: it is awake and does nothing. stop: it thinks. */
export const buttonsOf = (s: PersonaState["state"]): { stop: boolean; sleep: boolean; again: boolean } => ({ stop: s === "works", sleep: s !== "asleep" && s !== "works", again: s === "noTools" });

/** A click into the field starts it when it is on. Whether it can start may have changed since the last look: Tether knows, and says why not. */
export const mayWake = (s: PersonaShown | null, state: PersonaState | null): boolean => !!s?.on && s.setUp && state?.state === "asleep";

/** What an empty talk says, and the line under the field. */
export const emptyLine = (name: string, on: boolean, project?: string): string => `Nothing has been said yet. ${name} knows ${project === undefined ? "the projects you ticked" : project + " and no other project"}. ${on ? "It starts when you click into the field or write." : "It is off. Switch it on, and it starts when you write."}`;
export const hintLine = (on: boolean): string => (on ? "Enter sends · Shift+Enter: new line · what you paste counts as shown, not as said" : "It is off, so nothing can be sent yet.");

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

/** opens: it can still be opened. name: what it stands for, "" when nobody has said. */
export type Piece = { text: string } | { ref: string; name: string; opens: boolean };

/**
 * An answer with its short names. One that is not known, or from before `since`, opens nothing any more;
 * `then` are the names that were kept with the answer.
 */
export function pieces(text: string, at: number, known: Readonly<Record<string, { name: string }>>, since: number, then: Readonly<Record<string, string>> = {}): Piece[] {
  const has = (o: object, key: string) => Object.prototype.hasOwnProperty.call(o, key);
  const out: Piece[] = [];
  let from = 0;
  for (const m of text.matchAll(/(^|[^\w-])([sqd]-[0-9a-f]{4,32})(?![\w-])/g)) {
    const [, before, ref] = m;
    const opens = at >= since && has(known, ref);
    if (!opens && !has(then, ref)) continue;
    const begin = (m.index ?? 0) + before.length;
    if (begin > from) out.push({ text: text.slice(from, begin) });
    out.push({ ref, name: (opens && known[ref].name) || (has(then, ref) ? then[ref] : ""), opens });
    from = begin + ref.length;
  }
  if (from < text.length) out.push({ text: text.slice(from) });
  return out;
}

/** The name behind a short one. That of a session or a question is what the session says. */
export const refName = (p: { ref: string; name: string }): string => (!p.name ? "" : p.ref.startsWith("d-") ? p.name : `it says: ${p.name}`);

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

const CLOCK = /^[A-Z][a-z]{2} (\d{1,2}) ([A-Z][a-z]{2}) (\d{4}) (\d{2}):(\d{2})$/;
/** A time of the overview, or null when it is no such time. */
function clockOf(t: string): Date | null {
  const [, day, month, year, hour, minute] = CLOCK.exec(t) ?? [];
  const at = MONTHS.findIndex((m) => m.slice(0, 3) === month);
  return minute && at >= 0 ? new Date(Number(year), at, Number(day), Number(hour), Number(minute)) : null;
}
/** As short as it can be: "18:09", "yesterday 12:01", "24 Dec 12:01". What is no such time stays as it is. */
export function shortTime(t: string, now: number): string {
  const then = clockOf(t);
  if (!then) return t;
  const is = new Date(now);
  const time = t.slice(-5);
  const away = (days: number) => dayKey(then.getTime()) === dayKey(new Date(is.getFullYear(), is.getMonth(), is.getDate() + days).getTime());
  if (away(0)) return time;
  return `${away(-1) ? "yesterday" : away(1) ? "tomorrow" : `${then.getDate()} ${MONTHS[then.getMonth()].slice(0, 3)}${then.getFullYear() === is.getFullYear() ? "" : " " + then.getFullYear()}`} ${time}`;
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
  const limit = e.until ? `Its account met a usage limit, until ${timeOf(e.until, now)}.` : "Its account met a usage limit.";
  return limit + (e.begun ? " It had begun with this one, so it is not sent again by itself." : "");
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

// ---------------------------------------------------------------- what somebody else wrote

const FILES: Record<string, string> = { "bounds.json": "Its settings and the projects it may see", "varde.json": "Its character", "projects.json": "Which folders belong to which project", "list.json": "Our list, and its note for the next talk", "notes.json": "How you want it, by what it noted" };

/** The file with the names of what was forgotten. It has no text to compare. */
export const FORGOTTEN = "forgotten.jsonl";

/** The words around a file that somebody changed. Of a talk and of the memory only what Tether has not written is shown. */
export function changedWords(c: PersonaChanged): { what: string; none: string; is: string; back: string } {
  if (c.file.startsWith("talks/")) return { what: "The talk. It holds lines that Tether has not written. They count for nothing until you decide.", none: "The talk without these lines.", is: "The lines that were added or changed", back: "Take these lines out" };
  if (c.file.startsWith("memory/")) return { what: "Its memory of your talks. It holds pieces that Tether has not written. They count for nothing until you decide. What was changed in it is back from the talk.", none: "The memory without these pieces.", is: "The pieces that were added or changed", back: "Take these pieces out" };
  if (c.file === FORGOTTEN) return { what: "The list of what you had forgotten is gone or was changed. Old copies could bring words back. Until you click, a message that its memory does not have is held back: the talk says where one is, without its words. Nothing old comes into the memory. After that, all that stands in the files is there again.", none: "", is: "", back: "" };
  return { what: `${FILES[c.file] ?? "A file of it"}. What you agreed to last stays in force until you decide.`, none: "Nothing yet.", is: "What stands in the file", back: c.was === null ? "Take the file away" : "Put back what counts" };
}

// ---------------------------------------------------------------- what it knows

const NOTE_IS: Record<PersonaNote["state"], string> = {
  tried: "In use. After 30 days it ends, unless you keep it",
  kept: "In use, and it stays",
  back: "You took it back",
  old: "Not in use: you did not keep it within 30 days",
  full: "Not in use: newer ones took its place",
  closed: "Not in use: its project has no tick",
};

/** What a note is now, in words. */
export const noteLine = (n: PersonaNote, now: number): string =>
  [NOTE_IS[n.state], n.days > 1 && `You said it on ${n.days === 2 ? "two" : n.days} days, by what it says`, n.project && `Only for ${n.project}`, `Said ${timeOf(n.at, now)}`].filter(Boolean).join(". ") + ".";

/** What can be done with it, besides to forget it. */
export function noteActs(n: PersonaNote): { label: string; does: "keep" | "back" | "use" }[] {
  const back = { label: "Take back", does: "back" } as const;
  if (n.state === "tried") return [{ label: "Keep", does: "keep" }, back];
  if (n.state === "kept" || n.state === "closed") return [back];
  return [{ label: "Use it again", does: "use" }];
}

/** The ones that stand under this message, with Undo. */
export const notedAt = (all: readonly PersonaNote[], n: number): PersonaNote[] => all.filter((x) => x.turn === n && (x.state === "tried" || x.state === "kept"));

/** The person had its words forgotten. */
export const isForgotten = (t: Pick<PersonaTurn, "speaker" | "parts">): boolean => t.speaker === "owner" && !t.parts.length;

/** What stands in place of its words. */
export const goneLine = (t: Pick<PersonaTurn, "at" | "aside">, now: number): string =>
  t.aside ? `This message from ${timeOf(t.at, now)} is held back, because the list of what you had forgotten is not whole. Decide about the list above.` : `You had this message forgotten. It was from ${timeOf(t.at, now)}.`;

/** What goes when a message is forgotten, and what does not. Each is a paragraph. */
export function goesLines(g: PersonaGoes, name: string): string[] {
  const quoted = (all: string[]) => all.map((t) => `“${t}”`).join(", ");
  return [
    "Your message, its answer and what the memory has of them are deleted. This cannot be undone.",
    g.notes.length > 0 && `This goes with it, because it was noted there: ${quoted(g.notes)}.`,
    g.passed.length > 0 && `${name} left this for the one above all projects then, and it goes too: ${quoted(g.passed)}. If that one has read it, it may still have it in its talk.`,
    g.items.length > 0 && `${name} put this on our list then, and it goes too: ${quoted(g.items)}.`,
    g.closing && `The note that ${name} wrote for itself at the end of that talk goes too.`,
    g.damaged && "The damaged files of its memory go too, because nobody can take single words out of them.",
    "What you two said about it in other messages stays there. So does what you put on the list yourself.",
  ].filter((t): t is string => !!t);
}

export const STAYS_WITH_CLAUDE = "Claude's own record of that talk still has the text. Tether does not write into Claude's files. Later talks may have parts of it in theirs, and so may your backups. It lies here:";
export const IN_HEAD = (name: string): string => `${name} may still have it in its head until its talk begins anew.`;

// ---------------------------------------------------------------- the side

const PASSED_IS: Record<PersonaPassed["kind"], string> = { needs: "Says that something is missing", done: "Says that something is done", doubt: "Says that something looks wrong" };

/** Under a note that a keeper left. `above`: the name of the one it is for. */
export const passedLine = (p: PersonaPassed, above: string, now: number): string =>
  [
    `${p.from}, ${timeOf(p.at, now)}`,
    PASSED_IS[p.kind],
    p.told !== null ? `${above} got it ${timeOf(p.told, now)}` : p.open ? `${above} gets it with your next message there` : `${above} does not get it: a project in it has no tick`,
  ].join(". ") + ".";

const MODES: [keyof PersonaCounted["sum"]["messages"], string][] = [["auto", "in auto mode"], ["acceptEdits", "with edits accepted"], ["plan", "in plan mode"], ["default", "in the default mode"], ["bypass", "without permission prompts"], ["other", "in another mode"]];

/** What was counted, in two lines. Empty: nothing yet. */
export function countedLines(c: PersonaCounted): string[] {
  const { messages, pushes, stops, away } = c.sum;
  const all = (o: object) => Object.values(o).reduce((a: number, b: number) => a + b, 0);
  const [stood, wrote, gone] = [all(stops), all(messages), all(away)];
  if (!c.since || !(stood || wrote || gone || pushes)) return [];
  const [, month, day] = c.since.split("-").map(Number);
  const some = (rows: [number, string][]) => list(rows.filter(([n]) => n > 0).map(([n, what]) => `${n} ${what}`));
  // Less than a percent is still something.
  const part = (n: number, of: number) => (n * 100 < of ? "under 1%" : `${Math.floor((n * 100) / of)}%`);
  const at = some([[stops.permission, "at a permission or a plan"], [stops.question, "at a question"], [stops.limit, "at a limit"], [stops.broke, "after an answer that broke off"], [stops.tasks, "with open tasks on their own list"], [stops.unclear, "with no sign whether work is left"]]);
  const room = list(([[away.fine, "fine"], [away.tight, "short of memory"], [away.full, "out of memory"], [away.asleep, "asleep"], [away.notKnown, "not known"]] as [number, string][]).filter(([n]) => n > 0).map(([n, what]) => `${part(n, gone)} ${what}`));
  const modes = list(MODES.filter(([k]) => messages[k] > 0).map(([k, name]) => `${part(messages[k], wrote)} ${name}`));
  return [
    `Since ${day} ${MONTHS[month - 1].slice(0, 3)} ` + (stood ? `sessions stood still for 15 minutes ${count(stood, "time")}: ${at}.` : "no session stood still for 15 minutes."),
    [gone > 0 && `You were away for ${howLong(gone * 1000)}, and this computer was ${room}.`, wrote > 0 && `You sent ${count(wrote, "message")}: ${modes}.`, `Sessions pushed about ${count(pushes, "time")}.`].filter(Boolean).join(" "),
  ];
}

export interface Waits extends PersonaWait { project: string }

/** What waits in every project: first what stops a session, then as the overview orders it. */
export function waitsOf(o: PersonaShown["overview"]): Waits[] {
  const all = o.projects.flatMap((p) => p.waits.map((w) => ({ ...w, project: p.name })));
  const stops = (w: Waits) => w.kind === "stopping" || w.kind === "permission";
  return [...all.filter(stops), ...all.filter((w) => !stops(w))];
}

export interface Busy extends PersonaSession { project: string }

/** The sessions that do something now, or cannot go on, and those that ask while no question of theirs is known. */
export function busyOf(o: PersonaShown["overview"]): { asks: Busy[]; now: Busy[] } {
  const all = o.projects.flatMap((p) => p.sessions.map((s) => ({ ...s, project: p.name })));
  const asked = new Set(o.projects.filter((p) => p.waits.filter((w) => w.kind === "stopping" || w.kind === "permission").length >= p.sessions.filter((s) => s.doing === "asks").length).map((p) => p.name));
  const first = (s: Busy) => (s.doing === "broke off" ? 0 : s.limit_until ? 1 : 2);
  const now = all.filter((s) => s.doing !== "asks" && (["works", "broke off", "rests, with work in the background"].includes(s.doing) || !!s.limit_until));
  return { asks: all.filter((s) => s.doing === "asks" && !asked.has(s.project)), now: now.sort((a, b) => first(a) - first(b)) };
}

/** What a closed line says of its project. Nothing that needs the person is only inside. */
export function projectSays(p: PersonaShown["overview"]["projects"][number], now: number): string {
  const n = (what: PersonaSession["doing"]) => p.sessions.filter((s) => s.doing === what).length;
  const waits = p.waits.length + (p.more_waits ?? 0);
  const works = n("works");
  const all = [waits && `${waits} ${waits === 1 ? "waits" : "wait"}`, p.notes?.needs_you && "its notes need you", n("asks") && !waits && `${n("asks")} asks`, n("broke off") && `${n("broke off")} broke off`, works && `${works} ${works === 1 ? "works" : "work"}`, n("rests, with work in the background") && "work in the background"].filter(Boolean);
  if (all.length) return all.join(", ");
  const last = [...p.sessions].sort((a, b) => (clockOf(b.last_worked)?.getTime() ?? 0) - (clockOf(a.last_worked)?.getTime() ?? 0))[0];
  return last ? `last work ${shortTime(last.last_worked, now)}` : "no session in the last month";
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

/** Beside a name in the row. */
export const nameNote = (o: PersonaOne, awake: boolean): string => [awake && "awake", o.waits && "waits for you"].filter(Boolean).join(", ");

/** Whether GitHub itself guards the first branch. */
export function mainLine(m: RightMain): string {
  const b = m.branch ? `“${m.branch}”` : "the main branch";
  if (m.is === "yes") return `GitHub protects ${b}.`;
  if (m.is === "part") return `GitHub protects ${b} only in part: some may pass it by.`;
  if (m.is === "no") return `GitHub does not protect ${b}. Everything that Tether does not see can land there.`;
  return `Whether GitHub protects ${b} is not known.`;
}

/** Where the person protects the first branch, when GitHub does not do that yet. */
export const protectionPage = (repo: string, m: RightMain): string | null =>
  (m.is === "no" || m.is === "part") && /^[\w.-]+\/[\w.-]+$/.test(repo) ? `https://github.com/${repo}/settings/branches` : null;

/** What happens to one that has no mark. */
export const unmarked = (w: { free: boolean }): string => (w.free ? "Not marked: goes through" : "Not marked: waits");

/** How many still wait for a mark. */
export function notMarked(ways: { key: string; free: boolean }[], marks: ReadonlyMap<string, unknown>): string {
  const n = ways.filter((w) => !w.free && !marks.has(w.key)).length;
  return n ? `${n} not marked, so ${n === 1 ? "it waits" : "they wait"}.` : "";
}

/** One line of what a right let through. */
export function throughLine(t: RightThrough, now: number): string {
  const what = { push: `Push of ${t.branch}`, pull: `Pull request from ${t.branch}`, merge: `Merge of ${t.of} into ${t.branch}`, deploy: `Deploy: ${t.of}` }[t.what] ?? t.what;
  return `${timeOf(t.at, now)}: ${what}${t.commit ? ` at ${t.commit.slice(0, 7)}` : ""}, from ${t.folder}`;
}

/** Under a session that was told to go on. */
export function actLine(a: PersonaAct, now: number): string {
  const open = `${a.open} ${a.open === 1 ? "task" : "tasks"} open`;
  const is = { will: "Nobody knows whether it arrived.", told: a.works ? "It works on that now." : "It has stopped again.", not: "It was not told: something came in between.", stopped: "You stopped it. It is told nothing more until you write to it yourself.", before: "You stopped it before it began. It is told nothing more until you write to it yourself." }[a.state];
  const did = a.state === "not" || a.state === "will" || a.state === "before" ? "wanted it to go on" : "told it to go on";
  return `${a.who} ${did}, ${timeOf(a.at, now)}, with ${open}. ${is}`;
}

/** The ticked projects and what is given to them: those with a right first. */
export function rightsOf(s: Pick<PersonaShown, "projects" | "rights">): { first: PersonaShown["projects"]; rest: PersonaShown["projects"] } {
  const open = s.projects.filter((p) => p.open || s.rights[p.id]);
  return { first: open.filter((p) => s.rights[p.id]), rest: open.filter((p) => !s.rights[p.id]) };
}

/** The ticked projects without a keeper, the most used first. Only the first few that were worked in are proposed. */
export function askedFor(all: PersonaShown["projects"]): { first: PersonaShown["projects"]; rest: PersonaShown["projects"] } {
  const none = all.filter((p) => p.open && !p.has_keeper).sort((a, b) => b.sessions - a.sessions || b.seen - a.seen);
  const first = none.filter((p) => p.sessions > 0).slice(0, 3);
  return { first, rest: none.filter((p) => !first.includes(p)) };
}
