import { describe, expect, it } from "vitest";
import type { PtyInfo, RoomShown } from "../api";
import { machineName } from "../names";
import { writeNote } from "../terminal/util";
import { heading, seats, state, unread } from "./pure";

const pty = (id: string, title: string, spec: object = {}): PtyInfo => ({
  id,
  shown: true,
  note: writeNote({ pane: "claude", key: id, title, spec: { machine: "local", kind: "claude", cwd: "/w", ...spec } }),
});
const room = (r: Partial<RoomShown> = {}): RoomShown => ({ members: [], said: [], waits: false, left: 20, stop: null, problem: null, ...r });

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
    expect(seats(ptys, room({ members: [{ tab: "pty-2", name: "Two 2", unread: 3, held: "typed" }] }))).toEqual([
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
  const members = [{ tab: "pty-1", name: "A", unread: 0, held: null }];
  expect(state(room())).toContain("Nobody");
  expect(state(room({ members, left: 1 }))).toContain("1 more message before");
  expect(state(room({ members, waits: true, stop: "A is nearly used up." }))).toBe("A is nearly used up. The room waits for you.");
  expect(state(room({ members, left: 0, waits: true }))).toContain("wait for you");
});
