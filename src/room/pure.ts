import type { PtyInfo, RoomSaid, RoomShown } from "../api";
import { readNote } from "../terminal/util";

export interface Seat { tab: string; name: string; /** the folder its account lives in, "" for the usual one */ account: string; inRoom: boolean; unread: number; }

/** The Claude sessions of this computer: those in the room first, under the name they have there. */
export function seats(ptys: PtyInfo[], room: RoomShown): Seat[] {
  const all = ptys.flatMap((p): Seat[] => {
    const n = readNote(p.note);
    if (!n || n.pane !== "claude" || n.spec.machine !== "local" || n.spec.args?.[0] === "auth") return [];
    const m = room.members.find((x) => x.tab === p.id);
    const account = (n.spec.envConfigDir ?? "").split(/[\\/]/).filter(Boolean).pop() ?? "";
    return [{ tab: p.id, name: m?.name ?? n.title, account, inRoom: !!m, unread: m?.unread ?? 0 }];
  });
  return [...all.filter((s) => s.inRoom), ...all.filter((s) => !s.inRoom)];
}

export const heading = (s: RoomSaid): string => (s.from ?? "You") + (s.to ? " to " + s.to : "");

export function state(r: RoomShown): string {
  if (r.members.length === 0) return "Nobody is in the room yet.";
  if (r.stop) return r.stop + " The room waits for you.";
  if (r.waits) return "The agents have used up their messages and wait for you.";
  return `The agents can write ${r.left} more message${r.left === 1 ? "" : "s"} before they wait for you.`;
}
