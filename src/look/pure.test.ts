import { describe, expect, it } from "vitest";
import { Once, SIZES, asSize, nextSize, pixels, readSites, sizeKey, siteName } from "./pure";

describe("the size of text", () => {
  it("goes in steps and stops at both ends", () => {
    const up = [90];
    for (let i = 0; i < 8; i++) up.push(nextSize(up[up.length - 1], 1));
    expect(up).toEqual([...SIZES, 200, 200]);
    expect([nextSize(200, -1), nextSize(90, -1), nextSize(175, 0), nextSize(90, 0)]).toEqual([175, 90, 100, 100]);
    expect([asSize("110"), asSize("111"), asSize(null), asSize("large"), nextSize(3, 1)]).toEqual([110, 100, 100, 100, 110]);
  });

  it("gives terminal and files whole pixels, two steps away from the rest at most", () => {
    const row = (apart: number) => SIZES.map((s) => pixels(s, apart));
    expect(row(0)).toEqual([12, 13, 14, 16, 20, 23, 26]);
    expect(row(1)).toEqual([13, 14, 16, 20, 23, 26, 26]);
    expect(row(-1)).toEqual([12, 12, 13, 14, 16, 20, 23]);
    expect(row(2)).toEqual([14, 16, 20, 23, 26, 26, 26]);
    expect(row(-2)).toEqual([12, 12, 12, 13, 14, 16, 20]);
    expect([row(9), row(-9)]).toEqual([row(2), row(-2)]);
  });

  it("is kept for a site", () => {
    expect(readSites('{"a.example":125,"b.example":300,"c.example":"110"}')).toEqual({ "a.example": 125 });
    expect([readSites(null), readSites("no"), readSites("null"), readSites("[]")]).toEqual([{}, {}, {}, {}]);
    expect([siteName("https://a.example/x?y"), siteName("http://localhost:5173/"), siteName("nothing")]).toEqual(["a.example", "localhost:5173", ""]);
  });
});

describe("the keys for it", () => {
  const press = (key: string, code: string, mods: string) => ({
    key, code, metaKey: mods.includes("cmd"), ctrlKey: mods.includes("ctrl"), altKey: mods.includes("alt"), shiftKey: mods.includes("shift"),
  });
  const rows: [string, string, string, string, number | null, number | null][] = [
    // keyboard, key, code, modifiers, on a Mac, elsewhere
    ["American", "=", "Equal", "cmd", 1, null],
    ["American, with Shift", "+", "Equal", "cmd shift", 1, null],
    ["American", "-", "Minus", "cmd", -1, null],
    ["American", "0", "Digit0", "cmd", 0, null],
    ["American", "=", "Equal", "ctrl", null, 1],
    ["American", "-", "Minus", "ctrl", null, -1],
    ["American", "0", "Digit0", "ctrl", null, 0],
    ["Claude's undo", "_", "Minus", "ctrl shift", null, null],
    ["Claude's undo, as some say it", "-", "Minus", "ctrl shift", null, null],
    ["Norwegian", "+", "Minus", "cmd", 1, null],
    ["Norwegian", "-", "Slash", "cmd", -1, null],
    ["Norwegian", "+", "Minus", "ctrl", null, 1],
    ["Norwegian", "-", "Slash", "ctrl", null, -1],
    ["Norwegian, the key of the American =", "\\", "Equal", "cmd", null, null],
    ["Norwegian, = above the 0", "=", "Digit0", "cmd shift", null, null],
    ["French, where the 0 needs Shift", "à", "Digit0", "cmd", 0, null],
    ["numpad", "+", "NumpadAdd", "cmd", 1, null],
    ["numpad", "-", "NumpadSubtract", "ctrl", null, -1],
    ["numpad", "0", "Numpad0", "ctrl", null, 0],
    ["AltGr", "+", "Minus", "ctrl alt", null, null],
    ["no modifier", "+", "Minus", "", null, null],
    ["both", "+", "Minus", "cmd ctrl", null, null],
    ["a letter", "b", "KeyB", "cmd", null, null],
  ];
  for (const [what, key, code, mods, mac, other] of rows)
    it(`${what}: ${mods} ${key}`, () => {
      expect([sizeKey(press(key, code, mods), true), sizeKey(press(key, code, mods), false)]).toEqual([mac, other]);
    });

  it("count once when the menu brings them too", () => {
    const rows: [string, ["key" | "menu", number, number][], boolean[]][] = [
      ["one press, both ways", [["key", 1, 0], ["menu", 1, 30]], [true, false]],
      ["the menu first", [["menu", 1, 0], ["key", 1, 5]], [true, false]],
      ["two quick presses, both ways", [["key", 1, 0], ["menu", 1, 10], ["key", 1, 120], ["menu", 1, 130]], [true, false, true, false]],
      ["two quick presses, one way", [["key", 1, 0], ["key", 1, 90]], [true, true]],
      ["larger and then smaller", [["key", 1, 0], ["menu", -1, 50]], [true, true]],
      ["a line of the menu, later", [["key", 1, 0], ["menu", 1, 250]], [true, true]],
    ];
    for (const [what, some, want] of rows) {
      const once = new Once();
      expect(some.map(([way, step, at]) => once.first(way, step, at)), what).toEqual(want);
    }
  });
});
