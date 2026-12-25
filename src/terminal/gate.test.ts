import { describe, expect, it } from "vitest";
import { CAREFUL_MS, Gate, inputPress, keyPress, standsAt, type At, type Press } from "./gate";

const key = (k: string, more: { repeat?: boolean; ctrlKey?: boolean } = {}): Press => keyPress({ key: k, code: k.length === 1 ? "Key" + k.toUpperCase() : k, ctrlKey: false, repeat: false, ...more });

describe("where a program stands", () => {
  it.each([
    ["claude", true, "blocked", "question"],
    ["claude", true, "error", "question"],
    ["claude", true, null, "unknown"],
    ["claude", true, "clear", "unknown"],
    ["claude", true, "working", "rest"],
    ["claude", true, "idle", "rest"],
    ["claude", true, "done", "rest"],
    ["claude", false, null, "rest"],
    ["shell", true, null, "rest"],
  ] as const)("%s, running %s, says %s", (kind, running, state, at) => {
    expect(standsAt(kind, running, state)).toBe(at);
  });
});

describe("the moment after another session came to the front", () => {
  const soon = CAREFUL_MS - 1;
  it.each<[string, Press, At, number, boolean]>([
    ["a letter at a question", key("y"), "question", soon, false],
    ["Escape at a question", key("Escape"), "question", soon, false],
    ["a paste at a question", inputPress("paste"), "question", soon, false],
    ["dictated text at a question", inputPress("text", "insertText"), "question", soon, false],
    ["an accent that begins at a question", inputPress("compose"), "question", soon, false],
    ["a letter when nothing is known", key("1"), "unknown", soon, false],
    ["Enter in one that works", key("Enter"), "rest", soon, false],
    ["Ctrl+M in one that works", key("m", { ctrlKey: true }), "rest", soon, false],
    ["a line break from an input method", inputPress("text", "insertLineBreak"), "rest", soon, false],
    ["a letter in one that works", key("a"), "rest", 0, true],
    ["a paste in one that works", inputPress("paste"), "rest", 0, true],
    ["only Shift", key("Shift"), "question", 0, true],
    ["a letter at a question, later", key("y"), "question", CAREFUL_MS, true],
    ["Enter, later", key("Enter"), "rest", CAREFUL_MS, true],
  ])("%s", (_what, p, at, after, lets) => {
    const g = new Gate();
    g.changed(1000);
    expect(g.lets(p, at, 1000 + after)).toBe(lets);
  });

  it("drops a key that was down before, until it is let go", () => {
    const g = new Gate();
    expect(g.lets(key("a"), "rest", 900)).toBe(true);
    g.changed(1000);
    for (const t of [1010, 5000, 60_000]) expect(g.lets(key("a", { repeat: true }), "rest", t)).toBe(false);
    expect(g.lets(key("a"), "rest", 60_100)).toBe(true);
    expect(g.lets(key("a", { repeat: true }), "rest", 60_200)).toBe(true);
  });

  it("does not take the repeats of a key that was dropped", () => {
    const g = new Gate();
    g.changed(0);
    expect(g.lets(key("Enter"), "rest", 100)).toBe(false);
    expect(g.lets(key("Enter", { repeat: true }), "rest", 2000)).toBe(false);
    expect(g.lets(key("Enter"), "rest", 2100)).toBe(true);
  });

  it("is not in the way when nothing changed", () => {
    const g = new Gate();
    expect([g.lets(key("Enter"), "question", 0), g.careful("question", 0)]).toEqual([true, false]);
    g.changed(0);
    expect([g.careful("question", 10), g.careful("rest", 10), g.careful("unknown", CAREFUL_MS)]).toEqual([true, false, false]);
  });
});
