import { describe, expect, it } from "vitest";
import type { PtyInfo, RoomShown } from "../api";
import { writeNote } from "../terminal/util";
import { free } from "./pure";

const pty = (id: string, title: string, spec: object = {}): PtyInfo => ({
  id,
  shown: true,
  note: writeNote({ pane: "claude", key: id, title, spec: { machine: "local", kind: "claude", cwd: "/w", ...spec } }),
});
const room = (r: Partial<RoomShown> = {}): RoomShown => ({ members: [], rooms: [], out: [], waits: false, left: 100, most: 100, stop: null, problem: null, ideas: [], unheard: [], ...r });

describe("who can be asked", () => {
  const s = (sessionId: string, pid: number, status = "idle", machine = "local") => ({ machine, sessionId, live: { pid, status, kind: "interactive", name: null, jobId: null, bridgeSessionId: null } });
  const far = { ...pty("far-1", "Far", { machine: "peer:abc", args: ["--resume", "c"] }) };
  const ptys = [{ ...pty("pty-1", "One"), pid: 11 }, { ...pty("pty-2", "Two"), pid: 12 }, { ...pty("pty-3", "Three"), pid: 13 }, far];
  const members = ["pty-1", "pty-2", "far-1"].map((tab) => ({ tab, name: tab + "!", unread: 0, rung: false, quiet: false, held: null }));
  it("takes those in the room that wait at their prompt", () => {
    const all = [s("x", 13), s("a", 11), { ...s("b", 12), live: null }, s("b", 12, "busy"), s("a2", 11), s("c", 11, "idle", "peer:abc"), s("d", 12, "idle", "peer:other")];
    expect([...free(all, ptys, room({ members }))]).toEqual([
      [1, { tab: "pty-1", name: "pty-1!" }],
      [5, { tab: "far-1", name: "far-1!" }],
    ]);
  });
  it("leaves alone one that has asked the person something, or has a draft", () => {
    const held = members.map((m) => ({ ...m, held: m.tab === "pty-1" ? ("asks" as const) : null }));
    expect(free([s("a", 11), s("b", 12)], ptys, room({ members: held })).size).toBe(1);
  });
  it("takes nobody when the room stands still or is nearly at its end", () => {
    const all = [s("a", 11)];
    expect(free(all, ptys, room({ members, waits: true })).size).toBe(0);
    expect(free(all, ptys, room({ members, left: 1 })).size).toBe(0);
    expect(free(all, ptys, room({ members, left: 2 })).size).toBe(1);
    expect(free(all, ptys, room()).size).toBe(0);
  });
});
