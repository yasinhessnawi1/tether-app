import type { PersonaShown, PersonaSession, PersonaState, PersonaStill, PersonaTick, PersonaWait } from "../api";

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

/** What it does now, in words. */
export function stateLine(s: PersonaState, name: string): string {
  const words: Record<PersonaState["state"], string> = {
    asleep: s.tab === null ? `${name} is asleep.` : `${name} has ended by itself. Its last words stand below.`,
    starts: `${name} starts.`,
    asks: `${name} is not ready yet. Claude asks something below.`,
    noTools: `The tools of ${name} did not start, so it cannot look at anything.`,
    works: `${name} works.`,
    ready: `${name} is ready.`,
  };
  const used = s.usd == null ? "" : ` This talk has used $${s.usd.toFixed(2)} by list price.`;
  return words[s.state] + used;
}

/** The buttons beside it. */
export const buttonsOf = (s: PersonaState["state"]): { start: boolean; stop: boolean; again: boolean } => ({ start: s === "asleep", stop: s !== "asleep", again: s === "noTools" });

/** The same as long as it would look the same: the time of the look alone changes nothing. */
export const looks = (s: PersonaShown): string => JSON.stringify({ ...s, overview: { ...s.overview, at: "" } });
