import type { Held, PtyInfo, RoomSaid, RoomShown, SessionInfo } from "../api";
import { terminalOf } from "../devices/pure";
import { machineName } from "../names";
import { readNote } from "../terminal/util";

export interface Seat { tab: string; name: string; /** the machine it runs on, "" for this one */ machine: string; /** the folder its account lives in, "" for the usual one */ account: string; inRoom: boolean; unread: number; held: Held | null; }

/** The Claude sessions that are open here, also those on paired machines: those in the room first, under the name they have there. */
export function seats(ptys: PtyInfo[], room: RoomShown): Seat[] {
  const all = ptys.flatMap((p): Seat[] => {
    const n = readNote(p.note);
    if (!n || n.pane !== "claude" || (n.spec.machine !== "local" && !n.spec.machine.startsWith("peer:")) || n.spec.args?.[0] === "auth") return [];
    const m = room.members.find((x) => x.tab === p.id);
    const account = (n.spec.envConfigDir ?? "").split(/[\\/]/).filter(Boolean).pop() ?? "";
    return [{ tab: p.id, name: m?.name ?? n.title, machine: n.spec.machine === "local" ? "" : machineName(n.spec.machine), account, inRoom: !!m, unread: m?.unread ?? 0, held: m?.unread ? m.held : null }];
  });
  return [...all.filter((s) => s.inRoom), ...all.filter((s) => !s.inRoom)];
}

/** What a session has not read, and why not. */
export function unread(s: Seat): string {
  if (!s.unread) return "";
  const why = { works: "hears of it at its next step or when its turn ends", asks: "waits for your answer in its tab", typed: "something may be typed at its prompt" };
  return s.unread + " not read" + (s.held ? ", " + why[s.held] : "");
}

export const heading = (s: RoomSaid): string => (s.from ?? "You") + (s.to ? " to " + s.to : "");

export function state(r: RoomShown): string {
  if (r.members.length === 0) return "Nobody is in the room yet.";
  if (r.stop) return r.stop + " The room waits for you.";
  if (r.waits) return "The agents have used up their messages and wait for you.";
  return `The agents can write ${r.left} more message${r.left === 1 ? "" : "s"} before they wait for you.`;
}

/** Which of these sessions could be asked something now: in the room and at their prompt. By their place in the list. */
export function free(sessions: readonly Pick<SessionInfo, "machine" | "sessionId" | "live">[], ptys: PtyInfo[], room: RoomShown): Map<number, { tab: string; name: string }> {
  const out = new Map<number, { tab: string; name: string }>();
  // one message to take it, one to say where it is written down
  if (room.waits || room.left < 2) return out;
  sessions.forEach((s, i) => {
    if (s.live?.status !== "idle" && s.live?.status !== "shell") return;
    const there = ptys.filter((p) => readNote(p.note)?.spec.machine === s.machine);
    const tab = terminalOf(there, { sessionId: s.sessionId, pid: s.live.pid })?.id;
    const m = room.members.find((x) => x.tab === tab);
    // Not where the end of its answer asks the person something either.
    if (m && !m.held && ![...out.values()].some((x) => x.tab === m.tab)) out.set(i, { tab: m.tab, name: m.name });
  });
  return out;
}
