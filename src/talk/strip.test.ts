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
    expect(foot(SAID, BOX, ["  listening… · esc to interrupt", "  ● main", "  ◯ listening"])).toBe("  listening… · esc to interrupt\n");
    expect(of(SAID, BOX, ["  ⚠ Something new · with a dot", "  ⏸ plan mode on · of tomorrow · ↓ to…"])?.below).toEqual(["  ⚠ Something new · with a dot", "  of tomorrow"]);
    expect(of(SAID.slice(0, 3), ["", "✻ Counting… (3s)", "  ⎿  Tip: Use the tide table", ""], BOX)?.above).toEqual(["  ⎿  Tip: Use the tide table"]);
  });
  // As version 2.1.358 draws them: bench/trials/32-twice.mjs.
  it("are not the recap, which stands in the conversation", () => {
    const recap = ["", "※ recap: Two herons were counted and one is missing. (disable recaps in /config)", ""];
    expect(of(SAID, recap, BOX)).toMatchObject({ above: [], digits: [] });
    expect(of(SAID, recap, NOTE, BOX)).toMatchObject({ above: NOTE.slice(0, 2), digits: [1, 2, 0] });
    expect(of(SAID, ["", "※ Something else", ""], BOX)?.above).toEqual(["※ Something else"]);
  });
  // bench/trials/33-workflow.mjs
  it("are not a workflow that runs, alone or beside agents", () => {
    const FLOW = "  ◯ two-looks  ▰▰▰▰▰▱▱▱▱▱▱▱▱▱▱▱▱▱▱▱  1/4 · 30s · ↓ 303 tokens";
    const AGENT = "  ◯ general-purpose  Agent 0                 3s · ↓ 120 tokens";
    for (const [hint, ...list] of [
      ["  ⏸ manual mode on · ? for shortcuts · ← for agents", FLOW],
      ["  ⏸ manual mode on · ? for shortcuts · ← for agents", FLOW, FLOW],
      ["  enter to view · x to stop", "❯" + FLOW.slice(1)],
      ["  ⏸ auto mode on · ← for agents", "  ◯ garden-three-beds-continu…  ▰▰▰▰▰▰▰▰▰▰▰▰▰▱▱▱▱▱▱▱  4/6 · 3h38m · ↓ 1.4m tokens"],
      ["  ⏸ manual mode on · ? for shortcuts · ← for agents · ↓ to ma…", "  ● main", AGENT, "  ◯ two-looks        ▱▱▱▱▱▱▱▱▱▱▱▱▱▱▱▱▱▱▱▱  3s · ↓ 202 tokens"],
    ]) expect(of(SAID, BOX, ["  my own line", hint, ...list])?.below, hint).toEqual(["  my own line"]);
    // A line of the person's own that only looks a little like it stays.
    expect(of(SAID, BOX, ["  ● build  ▰▰▱"])?.below).toEqual(["  ● build  ▰▰▱"]);
  });
  it("are not the list of agents, whichever of them is chosen", () => {
    const AGENTS = ["  ◯ general-purpose  Agent 0      2s · ↓ 120 tokens", "  ◯ general-purpose  Agent 1      1s · ↓ 120 tokens", "  ↓ 4 more"];
    for (const [hint, ...list] of [
      ["  ⏸ manual mode on · ? for shortcuts · ← for agents · ↓ to manage", "  ● main", ...AGENTS],
      ["  ↑/↓ to select", "❯ ● main", ...AGENTS],
      ["  enter to view · x to stop · ctrl+x ctrl+k to stop all agents", "  ● main", "❯" + AGENTS[0].slice(1), ...AGENTS.slice(1)],
      ["  ↑/↓ to select · ctrl+x ctrl+k to stop all agents", "  ◯ main", "❯ ● general-purpose  Agent 1     10s · ↓ 120 tokens", ...AGENTS.slice(1)],
      ["  ⏸ manual mode on · /tasks to see subagents · esc to stop · ↓ to manage", "  ◯ main", ...AGENTS],
      ["  ⏸ manual mode on · /tasks to see subagents · esc to stop · …", "  ● main                    ↑ 2 more", ...AGENTS],
    ]) expect(of(SAID, BOX, ["  my own line", hint, "", ...list])?.below, hint).toEqual(["  my own line"]);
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
