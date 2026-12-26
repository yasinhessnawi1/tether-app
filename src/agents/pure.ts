import type { Held, PtyInfo, Room, RoomSaid, RoomShown } from "../api";
import { machineName } from "../names";
import { readNote } from "../terminal/util";

export interface Seat { tab: string; name: string; /** the machine it runs on, "" for this one */ machine: string; /** the folder its account lives in, "" for the usual one */ account: string; /** of this room */ unread: number; quiet: boolean; held: Held | null }

const claudeOf = (p: PtyInfo): { title: string; machine: string; account: string } | null => {
  const n = readNote(p.note);
  if (!n || n.pane !== "claude" || (n.spec.machine !== "local" && !n.spec.machine.startsWith("peer:")) || n.spec.args?.[0] === "auth") return null;
  return { title: n.title, machine: n.spec.machine === "local" ? "" : machineName(n.spec.machine), account: (n.spec.envConfigDir ?? "").split(/[\\/]/).filter(Boolean).pop() ?? "" };
};

/** Who is in this room, and which other Claude sessions are open here. By name. */
export function seats(ptys: PtyInfo[], shown: RoomShown, room: Room): { inside: Seat[]; others: Seat[] } {
  const inside: Seat[] = [];
  const others: Seat[] = [];
  for (const p of ptys) {
    const n = claudeOf(p);
    if (!n) continue;
    const m = shown.members.find((x) => x.tab === p.id);
    const here = room.members.find(([tab]) => tab === p.id);
    const seat = { tab: p.id, name: m?.name ?? n.title, machine: n.machine, account: n.account, unread: here?.[1] ?? 0, quiet: m?.quiet ?? true, held: here?.[1] ? (m?.held ?? null) : null };
    (here ? inside : others).push(seat);
  }
  const byName = (a: Seat, b: Seat) => a.name.localeCompare(b.name);
  return { inside: inside.sort(byName), others: others.sort(byName) };
}

/** What a session has not read, and why not. */
export function unread(s: Pick<Seat, "unread" | "quiet" | "held">): string {
  if (!s.unread) return "";
  const why = { works: "hears of it at its next step or when its turn ends", asks: "waits for your answer in its tab", typed: "something may be typed at its prompt" };
  return s.unread + " not read, " + (s.quiet ? "hears of it when it works" : s.held ? why[s.held] : "hears of it in a moment");
}

export const EVERYONE = 0;
export const mannerLine = (r: Pick<Room, "manner">): string => (r.manner === "now" ? "A message wakes who rests" : "Nobody is woken, heard at work");

/** The rooms as the list has them. `seen`: the last message that the person had in sight, by room. */
export function order(rooms: readonly Room[], seen: Readonly<Record<string, number>>): { open: Room[]; closed: Room[] } {
  const rank = (r: Room) => (r.id === EVERYONE ? 0 : isNew(r, seen) ? 1 : 2);
  const latest = (a: Room, b: Room) => b.at - a.at || b.id - a.id;
  return {
    open: rooms.filter((r) => !r.closed).sort((a, b) => rank(a) - rank(b) || latest(a, b)),
    closed: rooms.filter((r) => r.closed).sort(latest),
  };
}

export const isNew = (r: Pick<Room, "id" | "last">, seen: Readonly<Record<string, number>>): boolean => r.last > (seen[r.id] ?? 0);

/** How many more the agents may write here, and what they wait for. */
export function goesOn(r: Pick<Room, "members" | "waits" | "left" | "closed">, stop: string | null): string {
  if (r.closed) return "Closed. Nobody writes here.";
  if (r.members.length === 0) return "Nobody is in it yet.";
  if (stop) return stop + " The rooms wait for you.";
  if (r.waits) return "The agents have used up their messages here and wait for you.";
  return `${r.left} message${r.left === 1 ? "" : "s"} left before they wait for you.`;
}

export interface Group { /** the day it begins with, when it is another one than before */ day: number | null; from: string | null; said: RoomSaid[] }

/** So long after the one before, the same writer gets a line of its own again. */
const APART_MS = 5 * 60_000;
const dayOf = (at: number): number => new Date(at).setHours(0, 0, 0, 0);

/** One writer after the other, with the days between. */
export function groups(said: readonly RoomSaid[]): Group[] {
  const out: Group[] = [];
  let before: RoomSaid | null = null;
  for (const s of said) {
    const day = !before || dayOf(before.at) !== dayOf(s.at) ? dayOf(s.at) : null;
    if (day !== null || before!.from !== s.from || before!.to !== s.to || s.card || s.at - before!.at > APART_MS) out.push({ day, from: s.from, said: [s] });
    else out[out.length - 1].said.push(s);
    before = s;
  }
  return out;
}

/** What was read together with what came after it, without one twice. */
export function joined(had: readonly RoomSaid[], more: readonly RoomSaid[]): RoomSaid[] {
  const known = new Set(had.map((s) => s.n));
  return [...had, ...more.filter((s) => !known.has(s.n))].sort((a, b) => a.n - b.n);
}

export function dayName(at: number, now = Date.now()): string {
  const days = Math.round((dayOf(now) - at) / 86_400_000);
  if (days === 0) return "Today";
  if (days === 1) return "Yesterday";
  return new Date(at).toLocaleDateString([], { weekday: "long", day: "numeric", month: "long", ...(new Date(at).getFullYear() === new Date(now).getFullYear() ? {} : { year: "numeric" }) });
}
