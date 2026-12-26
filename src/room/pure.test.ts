import { describe, expect, it } from "vitest";
import type { PtyInfo, RoomShown } from "../api";
import { machineName } from "../names";
import { writeNote } from "../terminal/util";
import { free, heading, seats, state, unread } from "./pure";

const pty = (id: string, title: string, spec: object = {}): PtyInfo => ({
  id,
  shown: true,
  note: writeNote({ pane: "claude", key: id, title, spec: { machine: "local", kind: "claude", cwd: "/w", ...spec } }),
});
const room = (r: Partial<RoomShown> = {}): RoomShown => ({ members: [], said: [], waits: false, left: 100, most: 100, stop: null, problem: null, ideas: [], unheard: [], ...r });

describe("seats", () => {
  it("lists the Claude sessions that are open here, members first", () => {
    const ptys = [
      pty("pty-1", "One"),
      pty("pty-2", "Two", { envConfigDir: "/home/a/.claude-work/" }),
      pty("pty-3", "Far", { machine: "server" }),
      pty("far-1", "Paired", { machine: "peer:abc" }),
      pty("pty-4", "Sign in", { args: ["auth", "login"] }),
      { id: "pty-5", shown: true, note: "?" },
    ];
    expect(seats(ptys, room({ members: [{ tab: "pty-2", name: "Two 2", unread: 3, rung: false, held: "typed" }] }))).toEqual([
      { tab: "pty-2", name: "Two 2", machine: "", account: ".claude-work", inRoom: true, unread: 3, held: "typed" },
      { tab: "pty-1", name: "One", machine: "", account: "", inRoom: false, unread: 0, held: null },
      { tab: "far-1", name: "Paired", machine: machineName("peer:abc"), account: "", inRoom: false, unread: 0, held: null },
    ]);
  });
});

it("says who wrote to whom", () => {
  expect(heading({ from: null, to: null, text: "x", at: 0 })).toBe("You");
  expect(heading({ from: "A", to: "B", text: "x", at: 0 })).toBe("A to B");
});

it("says why something is not read", () => {
  const seat = { tab: "pty-1", name: "A", machine: "", account: "", inRoom: true };
  expect(unread({ ...seat, unread: 0, held: null })).toBe("");
  expect(unread({ ...seat, unread: 1, held: null })).toBe("1 not read");
  expect(unread({ ...seat, unread: 2, held: "asks" })).toBe("2 not read, waits for your answer in its tab");
});

it("says how it stands", () => {
  const members = [{ tab: "pty-1", name: "A", unread: 0, rung: false, held: null }];
  expect(state(room())).toContain("Nobody");
  expect(state(room({ members, left: 1 }))).toContain("1 more message before");
  expect(state(room({ members, waits: true, stop: "A is nearly used up." }))).toBe("A is nearly used up. The room waits for you.");
  expect(state(room({ members, left: 0, waits: true }))).toContain("wait for you");
});

describe("who can be asked", () => {
  const s = (sessionId: string, pid: number, status = "idle", machine = "local") => ({ machine, sessionId, live: { pid, status, kind: "interactive", name: null, jobId: null, bridgeSessionId: null } });
  const far = { ...pty("far-1", "Far", { machine: "peer:abc", args: ["--resume", "c"] }) };
  const ptys = [{ ...pty("pty-1", "One"), pid: 11 }, { ...pty("pty-2", "Two"), pid: 12 }, { ...pty("pty-3", "Three"), pid: 13 }, far];
  const members = ["pty-1", "pty-2", "far-1"].map((tab) => ({ tab, name: tab + "!", unread: 0, rung: false, held: null }));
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
    expect(seats(ptys, room({ members: held })).every((x) => x.held === null)).toBe(true);
  });
  it("takes nobody when the room stands still or is nearly at its end", () => {
    const all = [s("a", 11)];
    expect(free(all, ptys, room({ members, waits: true })).size).toBe(0);
    expect(free(all, ptys, room({ members, left: 1 })).size).toBe(0);
    expect(free(all, ptys, room({ members, left: 2 })).size).toBe(1);
    expect(free(all, ptys, room()).size).toBe(0);
  });
});
