import { describe, expect, it } from "vitest";
import type { PtyInfo, Room, RoomSaid, RoomShown } from "../api";
import { machineName } from "../names";
import { writeNote } from "../terminal/util";
import { dayName, goesOn, groups, isNew, joined, order, seats, unread } from "./pure";

const pty = (id: string, title: string, spec: object = {}): PtyInfo => ({ id, shown: true, note: writeNote({ pane: "claude", key: id, title, spec: { machine: "local", kind: "claude", cwd: "/w", ...spec } }) });
const room = (r: Partial<Room> = {}): Room => ({ id: 1, name: "Work", purpose: "", by: null, manner: "now", closed: false, members: [], waits: false, calls: false, left: 100, last: 0, at: 0, ...r });
const shown = (r: Partial<RoomShown> = {}): RoomShown => ({ members: [], rooms: [], out: [], waits: false, left: 100, most: 100, stop: null, problem: null, ideas: [], unheard: [], ...r });
const said = (n: number, from: string | null, at: number, more: Partial<RoomSaid> = {}): RoomSaid => ({ n, from, to: null, text: "x", at, ...more });

it("lists who is in a room, and the other Claude sessions that are open here", () => {
  const ptys = [
    pty("pty-1", "One"),
    pty("pty-2", "Two", { envConfigDir: "/home/a/.claude-work/" }),
    pty("pty-3", "Far", { machine: "server" }),
    pty("far-1", "Paired", { machine: "peer:abc" }),
    pty("pty-4", "Sign in", { args: ["auth", "login"] }),
    { id: "pty-5", shown: true, note: "?" },
  ];
  const members = [{ tab: "pty-2", name: "Two 2", unread: 3, rung: false, quiet: false, held: "typed" as const }];
  const all = seats(ptys, shown({ members }), room({ members: [["pty-2", 2]] }));
  expect(all.inside).toEqual([{ tab: "pty-2", name: "Two 2", machine: "", account: ".claude-work", unread: 2, quiet: false, held: "typed" }]);
  expect(all.others.map((s) => [s.tab, s.name, s.machine])).toEqual([
    ["pty-1", "One", ""],
    ["far-1", "Paired", machineName("peer:abc")],
  ]);
  // What holds it is about another room.
  expect(seats(ptys, shown({ members }), room({ members: [["pty-2", 0]] })).inside[0].held).toBeNull();
});

it("says why something is not read", () => {
  expect(unread({ unread: 0, quiet: true, held: null })).toBe("");
  expect(unread({ unread: 2, quiet: false, held: "asks" })).toBe("2 not read, waits for your answer in its tab");
  expect(unread({ unread: 1, quiet: true, held: "works" })).toBe("1 not read, hears of it when it works");
});

it("puts Everyone first, then what is new, then the rest, and the closed ones apart", () => {
  const all = [room({ id: 0, at: 1, last: 1 }), room({ id: 1, at: 9, last: 9 }), room({ id: 2, at: 5, last: 5 }), room({ id: 3, at: 7, last: 7, closed: true }), room({ id: 4, at: 3, last: 3 })];
  const { open, closed } = order(all, { 1: 9, 2: 4, 4: 3 });
  expect(open.map((r) => r.id)).toEqual([0, 2, 1, 4]);
  expect(closed.map((r) => r.id)).toEqual([3]);
  expect(isNew(room({ id: 7, last: 0 }), {})).toBe(false);
});

it("says how a room goes on", () => {
  const members: [string, number][] = [["pty-1", 0]];
  expect(goesOn(room(), null)).toContain("Nobody");
  expect(goesOn(room({ members, left: 1 }), null)).toContain("1 message left");
  expect(goesOn(room({ members, waits: true }), "A is nearly used up.")).toBe("A is nearly used up. The rooms wait for you.");
  expect(goesOn(room({ members, left: 0, waits: true }), null)).toContain("wait for you");
  expect(goesOn(room({ members, closed: true }), "A")).toContain("Closed");
});

describe("the talk", () => {
  const noon = new Date(2026, 5, 10, 12).getTime();
  it("is grouped by who writes, with the days between", () => {
    const all = groups([said(1, "A", noon), said(2, "A", noon + 1000), said(3, "A", noon + 2000, { to: "B" }), said(4, null, noon + 3000), said(5, null, noon + 20 * 60_000), said(6, null, noon + 24 * 3600_000)]);
    expect(all.map((g) => [g.from, g.said.length, g.day !== null])).toEqual([["A", 2, true], ["A", 1, false], [null, 1, false], [null, 1, false], [null, 1, true]]);
  });
  it("has no message twice", () => {
    expect(joined([said(2, "A", 0), said(3, "A", 0)], [said(3, "A", 0), said(4, "B", 0), said(1, "A", 0)]).map((s) => s.n)).toEqual([1, 2, 3, 4]);
  });
  it("names the days", () => {
    const day = new Date(2026, 5, 10).getTime();
    expect([dayName(day, noon), dayName(new Date(2026, 5, 9).getTime(), noon)]).toEqual(["Today", "Yesterday"]);
    expect(dayName(new Date(2025, 5, 9).getTime(), noon)).toContain("2025");
  });
});
