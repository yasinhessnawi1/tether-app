import { expect, test } from "vitest";
import { isLow, isSmall, moved, room, within } from "./room";

const auto = { hand: null, both: false, last: "claude" } as const;
const columns = (claude: number, text: number) => Math.floor((claude - 24) / (0.618 * text));

test("a file and Claude share the room as the design says", () => {
  // The window, the size of all text (the sidebar grows with it), the text of the terminal; the file in px and Claude in columns.
  const rows: [number, number, number, number, number][] = [
    [1440, 1, 13, 480, 79],
    [1440, 1.1, 14, 480, 70],
    [1440, 1.25, 16, 408, 64],
    [1280, 1, 13, 442, 64],
  ];
  for (const [width, z, text, file, cols] of rows) {
    const work = width - 300 * z;
    const r = room({ work, text, ...auto });
    expect([r.show, r.tight, Math.round(work - r.claude), columns(r.claude + 0.001, text)], width + " at " + z).toEqual(["both", false, file, cols]);
  }
});

test("where the two do not fit, the one asked for last shows", () => {
  const at = (work: number, text: number, last: "file" | "claude", both = false) => {
    const r = room({ work, text, hand: null, both, last });
    return [r.show, r.tight];
  };
  expect([at(1440 - 450, 20, "claude"), at(1440 - 450, 20, "file")]).toEqual([["claude", true], ["file", true]]);
  expect(at(1440, 20, "file"), "without the sidebar").toEqual(["both", false]);
  expect(at(1280 - 330, 14, "claude")).toEqual(["claude", true]);
  expect(at(600, 13, "claude")).toEqual(["claude", true]);
  expect(at(600, 13, "claude", true), "side by side all the same").toEqual(["both", true]);
});

test("a wide window gives Claude its 80 columns and the file the rest", () => {
  const r = room({ work: 1700, text: 13, ...auto });
  expect(columns(r.claude + 0.001, 13)).toBe(80);
  expect(r.tight).toBe(false);
});

test("side by side in little room leaves both something", () => {
  for (const work of [540, 600, 700, 900]) {
    const { claude } = room({ work, text: 13, hand: null, both: true, last: "file" });
    expect(claude, String(work)).toBeGreaterThanOrEqual(380);
    expect(work - claude, String(work)).toBeGreaterThanOrEqual(160);
  }
});

test("a width set by hand wins, as far as both can still be used", () => {
  const hand = (work: number, part: number, text = 13) => room({ work, text, hand: part, both: false, last: "file" });
  expect(hand(1000, 0.7)).toEqual({ tight: false, show: "both", claude: 700 });
  expect(hand(1000, 0.1).claude).toBe(380);
  expect(hand(1000, 0.95).claude).toBe(840);
  expect(hand(1000, 0.5, 26), "at any text size").toEqual({ tight: false, show: "both", claude: 500 });
  expect(hand(500, 0.5).show, "no room for two at all").toBe("file");
});

test("a small window is one under 900 px, and earlier with large text", () => {
  const rows: [number, number, boolean][] = [[900, 100, false], [899, 100, true], [900, 90, false], [990, 110, false], [989, 110, true], [1440, 150, false], [1440, 175, true], [1800, 200, false]];
  for (const [width, size, small] of rows) expect(isSmall(width, size), width + " at " + size).toBe(small);
});

test("folds the lower part of a low sidebar, sooner with large text", () => {
  // A window of 900 x 592 leaves 528: with both parts no session would be in sight.
  expect(isLow(528, 100)).toBe(true);
  expect(isLow(599, 100)).toBe(true);
  expect(isLow(600, 100)).toBe(false);
  expect(isLow(800, 150)).toBe(true);
});

test.each([
  ["ArrowLeft", true, 284],
  ["ArrowRight", true, 316],
  ["ArrowUp", true, null],
  ["ArrowUp", false, 284],
  ["ArrowDown", false, 316],
  ["ArrowRight", false, null],
  ["Home", true, 180],
  ["End", false, 400],
  ["a", true, null],
])("%s moves a splitter that stands (%s) to %s", (key, upright, to) => expect(moved({ now: 300, min: 180, max: 400 }, key, upright)).toBe(to));
test("a splitter stops at its ends", () => {
  expect([moved({ now: 185, min: 180, max: 400 }, "ArrowLeft", true), moved({ now: 395, min: 180, max: 400 }, "ArrowRight", true)]).toEqual([180, 400]);
  expect([within({ now: 0, min: 10, max: 90 }, 5), within({ now: 0, min: 10, max: 90 }, 50.4), within({ now: 0, min: 10, max: 5 }, 50)]).toEqual([10, 50, 10]);
});
