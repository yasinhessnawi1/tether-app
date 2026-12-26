import type { PtyInfo, RoomShown, SessionInfo } from "../api";
import { terminalOf } from "../devices/pure";
import { readNote } from "../terminal/util";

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
