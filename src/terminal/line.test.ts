import { expect, it } from "vitest";
import type { SessionInfo } from "../api";
import { ENDS_MS, farRow, overSsh, pauseOf, startedId, startsNew, untilFree, type There } from "./line";

function line(at: (now: number) => There, closed = Infinity) {
  const seen = { now: 0, looks: 0, stuck: [] as number[] };
  return {
    seen,
    look: async () => (seen.looks++, at(seen.now)),
    waits: () => seen.now < closed,
    stuck: () => void seen.stuck.push(seen.now),
    sleep: async (ms: number) => void (seen.now += ms),
    now: () => seen.now,
  };
}
const HOUR = 3600_000;

it("waits for a line that is away for hours, and asks seldom", async () => {
  const l = line((t) => (t > 8 * HOUR ? "free" : "away"));
  expect(await untilFree(l)).toBe(true);
  expect(l.seen.now).toBeLessThan(8 * HOUR + 2 * pauseOf(99));
  expect(l.seen.looks).toBeLessThan(110);
  expect(l.seen.stuck).toEqual([]);
});

it("starts nothing beside the old Claude, and says once that it does not end", async () => {
  const l = line((t) => (t > 3 * HOUR ? "free" : "runs"));
  expect(await untilFree(l)).toBe(true);
  expect(l.seen.now).toBeGreaterThan(3 * HOUR);
  expect(l.seen.stuck).toHaveLength(1);
  expect(l.seen.stuck[0]).toBeGreaterThanOrEqual(ENDS_MS);
});

it("is over quickly after a short break, and when the tab is closed", async () => {
  const short = line((t) => (t > 8000 ? "free" : t > 3000 ? "runs" : "away"));
  expect(await untilFree(short)).toBe(true);
  expect(short.seen.now).toBeLessThan(20_000);
  const closed = line(() => "away", HOUR);
  expect(await untilFree(closed)).toBe(false);
  expect(closed.seen.now).toBeLessThan(HOUR + pauseOf(99) + 1);
});

it("goes on as slowly as it was when the line breaks again at once", async () => {
  const l = line(() => "free");
  await untilFree(l, 6);
  expect(l.seen.now).toBe(pauseOf(6));
});

it.each([
  [[], true, null],
  [["--model", "opus", "--", "do it"], true, null],
  [["--session-id", "a"], false, "a"],
  [["--resume", "a", "--model", "opus"], false, "a"],
  [["--resume", "a", "--fork-session"], false, null],
  [["--teleport", "a"], false, null],
  [["--continue"], false, null],
  [["auth", "login"], false, null],
])("%j begins a new one: %s, and names %s", (args, anew, id) => expect([startsNew(args), startedId(args)]).toEqual([anew, id]));

it("knows its session again after a /clear, by its process", () => {
  const row = (machine: string, sessionId: string, pid: number | null) => ({ machine, sessionId, live: pid && { pid } }) as SessionInfo;
  const all = [row("local", "a", 5), row("box", "a", 7), row("box", "b", 5), row("box", "c", null)];
  expect(farRow(all, "box", { id: "a" })).toBe(all[1]);
  expect(farRow(all, "box", { id: "a", pid: 5 })).toBe(all[2]);
  expect(farRow(all, "box", { id: "a", pid: 9 })).toBe(all[1]);
  expect(farRow(all, "box", { id: "c" })).toBeUndefined();
  expect(["local", "peer:x", "box"].map(overSsh)).toEqual([false, false, true]);
});
