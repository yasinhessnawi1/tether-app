import { expect, test } from "vitest";
import { Ground } from "./ground";

const DARK = "\x1b[?997;1n", LIGHT = "\x1b[?997;2n";

test("a program that asks hears whether it is dark", () => {
  const g = new Ground("dark");
  expect([g.asked([996]), g.asked([6]), g.asked([])]).toEqual([DARK, null, null]);
  g.is("light");
  expect(g.asked([996])).toBe(LIGHT);
});

test("a program that asks whether the mode is known hears yes, and whether it is on", () => {
  const g = new Ground("dark");
  expect([g.known([2031]), g.known([2026])]).toEqual(["\x1b[?2031;2$y", null]);
  g.set([1004, 2031], true);
  expect(g.known([2031])).toBe("\x1b[?2031;1$y");
  g.set([2031], false);
  expect(g.known([2031])).toBe("\x1b[?2031;2$y");
});

test("a change is told once, and only to a program that listens", () => {
  const g = new Ground("dark");
  expect(g.is("light"), "nobody listens").toBe(null);
  g.set([2031], true);
  expect([g.is("light"), g.is("dark"), g.is("dark"), g.is("light")]).toEqual([null, DARK, null, LIGHT]);
  g.set([1004], false);
  expect(g.is("dark"), "another mode went off").toBe(DARK);
  g.forget();
  expect([g.is("light"), g.again(), g.known([2031])]).toEqual([null, null, "\x1b[?2031;2$y"]);
});

test("a terminal that is always dark says so, whatever the window does", () => {
  const g = new Ground("dark");
  g.set([2031], true);
  expect([g.is("dark"), g.is("dark"), g.asked([996]), g.again()]).toEqual([null, null, DARK, DARK]);
});
