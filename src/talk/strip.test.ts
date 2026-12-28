import { describe, expect, it } from "vitest";
import { choicesOf, cut, rgbOf, screenOf, textOf, type Line } from "./strip";

const RULE = "─".repeat(60);
const plain = (t: string): Line => (t ? [{ text: t, fg: "", bg: "", bold: false, dim: false, italic: false, under: false }] : []);
const SAID = ["❯ count them", "", "● I counted two.", "", "  1: one   2: two", "", "✻ Baked for 2s · done 16:11"];
const NOTE = ["A note · The tide turns at four.          [-]", "1: Look   2: Knew it   0: Dismiss", ""];
const BOX = [RULE, "❯ now the third one", RULE];
const BELOW = ["  my own line          ◐ medium · /effort", "  ⏸ manual mode on · 2 background tasks · ← for agents · ↓ to manage", "", "  ● main", "  ◯ general-purpose  Looks   3s"];
const of = (...parts: string[][]) => {
  const s = cut(parts.flat().map(plain));
  return s && { above: s.above.map(textOf), below: s.below.map(textOf), digits: s.choices.map((c) => c.digit), as: s.as };
};

const foot = (...parts: string[][]) => cut(parts.flat().map(plain))?.foot;

describe("Claude's lines around its prompt", () => {
  it("are what the page has nowhere else", () => {
    expect(of(SAID, NOTE, BOX, BELOW)).toEqual({ above: NOTE.slice(0, 2), below: ["  my own line"], digits: [1, 2, 0], as: NOTE.slice(0, 2).join("\n") });
    expect(of(SAID, [""], BOX, BELOW)).toMatchObject({ above: [], digits: [], below: ["  my own line"] });
  });
  it("show what nobody knows yet", () => {
    // What the button Speak says already: a new line would move the box while the button is held.
    for (const says of ["  listening…", "  keep holding…", "  Transcribing…  "]) {
      expect(of(SAID, BOX, [says])?.below).toEqual([]);
      expect(foot(SAID, BOX, [says])).toContain(says.trim());
    }
    expect(of(SAID, BOX, ["  listening to the rain"])?.below).toEqual(["  listening to the rain"]);
    expect(of(SAID, BOX, ["  ⚠ Something new · with a dot", "  ⏸ plan mode on · of tomorrow · ↓ to…"])?.below).toEqual(["  ⚠ Something new · with a dot", "  of tomorrow"]);
    expect(of(SAID.slice(0, 3), ["", "✻ Counting… (3s)", "  ⎿  Tip: Use the tide table", ""], BOX)?.above).toEqual(["  ⎿  Tip: Use the tide table"]);
  });
  it("are also a question in a frame, right above the box", () => {
    const frame = ["╭ Allow garden.example in the sandbox?", "╰ ctrl+x y always · ctrl+x d deny"];
    expect(of(SAID, frame, BOX)).toMatchObject({ above: frame, digits: [], as: frame.join("\n") });
    expect(of(SAID, NOTE, frame, BOX)).toMatchObject({ above: [...NOTE.slice(0, 2), ...frame], digits: [1, 2, 0] });
    // One in what was said is not one.
    expect(of(SAID, frame, [""], BOX)?.above).toEqual([]);
    expect(of(SAID, ["╭ a", "text", "╰ b"], BOX)?.above).toEqual([]);
  });
  it("are nothing where the box is not sure", () => {
    expect(of(SAID, NOTE, [RULE, "  Background", "  2 background tasks"])).toBeNull();
    expect(of(SAID, NOTE, [RULE, "  Allow it?", RULE])).toBeNull();
    expect(of(SAID, NOTE)).toBeNull();
    expect(of(["  " + RULE, "❯ x", "  " + RULE])).toBeNull();
    // The beginning of the note is not on the screen.
    expect(of(NOTE, BOX)).toMatchObject({ above: [], digits: [] });
  });
  it("give no digit that stands in what was said, or twice", () => {
    expect(of(SAID, ["Note one", "1: Look", "Note two", "1: Leave", ""], BOX)?.digits).toEqual([]);
    expect(choicesOf("1: Look and see  2: x")).toEqual([{ digit: 1, says: "Look and see" }, { digit: 2, says: "x" }]);
    for (const no of ["at 1: Look", "1. Yes", "12: x", "1: a  b", "1: a  1: b", ""]) expect(choicesOf(no)).toEqual(no === "1: a  b" ? [{ digit: 1, says: "a  b" }] : []);
  });
});

describe("the screen", () => {
  const cell = (c: string, o: Partial<Record<"rgb" | "bold" | "invisible", number>> = {}) => ({
    getWidth: () => 1, getChars: () => c, isFgRGB: () => o.rgb !== undefined, isFgPalette: () => false, getFgColor: () => o.rgb ?? 0,
    isInverse: () => 0, isBold: () => o.bold ?? 0, isDim: () => 0, isItalic: () => 0, isUnderline: () => 0, isInvisible: () => o.invisible ?? 0,
  });
  const read = (cells: ReturnType<typeof cell>[], ground: string) =>
    screenOf({ baseY: 5, getLine: (y: number) => (y === 5 ? { length: cells.length, getCell: (x: number) => cells[x], translateToString: () => cells.map((c) => c.getChars()).join("").trimEnd() } : undefined) } as never, 1, ground)[0];
  it("keeps colours that can be read, and shows what is hidden", () => {
    const line = read([cell("a", { rgb: 0xffffff }), cell("b", { rgb: 0xffffff }), cell("c", { bold: 1 }), cell("\u202e"), cell("d", { invisible: 1 }), cell("e"), cell(" ")], "#202020");
    expect(line.map((s) => [s.text, s.fg, s.bold])).toEqual([["ab", "rgb(255, 255, 255)", false], ["c", "", true], ["<U+202E> e", "", false]]);
    expect(read([cell("a", { rgb: 0xffffff })], "#fafafa")[0].fg).toBe("");
    expect(read([cell("a", { rgb: 0xffffff })], "oklch(1 0 0)")[0].fg).toBe("");
    expect(rgbOf("#0a0B0c")).toEqual([10, 11, 12]);
  });
});
