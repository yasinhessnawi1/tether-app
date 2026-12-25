import { describe, expect, it } from "vitest";
import { Places, STILL_MS, type Spot } from "./still";

const at = (y: number, more: Partial<Spot> = {}): ReadonlyMap<string, Spot> => new Map([["yes", { x: 10, y, w: 60, h: 24, ...more }]]);

describe("a button that decides", () => {
  // Each step: when, and where it stands then (null: not on screen). Then: when it is pressed, and whether that counts.
  it.each<[string, [number, ReadonlyMap<string, Spot> | null][], number, boolean]>([
    ["has just come", [[0, at(100)]], STILL_MS - 1, false],
    ["stands", [[0, at(100)]], STILL_MS, true],
    ["was never seen", [], 5000, false],
    ["was moved by a new card above it", [[0, at(100)], [2000, at(180)]], 2100, false],
    ["stands again after that", [[0, at(100)], [2000, at(180)]], 2000 + STILL_MS, true],
    ["is still being scrolled", [[0, at(100)], [500, at(90)], [600, at(80)], [700, at(70)]], 1200, false],
    ["changed its width with the splitter", [[0, at(100)], [2000, at(100, { w: 90 })]], 2300, false],
    ["was away and came back to the same place", [[0, at(100)], [2000, null], [2100, at(100)]], 2200, false],
    ["moved by less than a point", [[0, at(100)], [2000, at(100.4)]], 2010, true],
  ])("%s", (_what, steps, when, counts) => {
    const p = new Places<string>();
    for (const [t, where] of steps) p.see(t, where ?? new Map());
    expect(p.counts(when, "yes")).toBe(counts);
  });
});
