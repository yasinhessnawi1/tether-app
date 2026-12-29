import { describe, expect, it } from "vitest";
import { asMessage, editsOf, gitOf, linesOf, markOf, noted, type Note } from "./changes";
import type { Row } from "./pure";

const edit = (n: number, file: string, patch: unknown, more: Partial<Row> = {}, input: object = {}): Row[] => [
  { id: "t" + n, at: 0, kind: "tool", name: "Edit", shape: "change", call: "c" + n, more: { file_path: file, ...input } },
  { id: "r" + n, at: 0, kind: "result", call: "c" + n, more: { structuredPatch: patch }, ...more },
];
const said = (id: string): Row => ({ id, at: 0, kind: "person", text: "go" });

describe("changes from git", () => {
  it("tells no git, no change and an answer that nobody can read apart", () => {
    expect(gitOf({ git: false })).toEqual({ git: false, files: [], more: 0 });
    expect(gitOf({ git: true, files: [], more: 0 })).toEqual({ git: true, files: [], more: 0 });
    expect([gitOf(null), gitOf({}), gitOf({ git: true })]).toEqual([null, null, null]);
  });
  it("takes only what fits", () => {
    const f = gitOf({ git: true, more: 2, files: [{ path: "a", how: "odd", plus: 1, minus: "x", parts: [{ old: 1, new: 1, lines: ["+a", 4] }] }, { how: "new" }] });
    expect(f).toEqual({ git: true, more: 2, files: [{ path: "a", how: "changed", plus: 1, minus: 0, why: "", parts: [{ old: 1, new: 1, lines: ["+a"] }] }] });
  });
});

describe("changes from Claude's edits", () => {
  const one = [{ oldStart: 3, newStart: 3, lines: [" a", "-b", "+c"] }];
  const rows = [said("p1"), ...edit(1, "/w/a.ts", one), said("p2"), ...edit(2, "/w/a.ts", one), ...edit(3, "/other/b.ts", one), ...edit(4, "/w/bad.ts", one, { failed: true })];
  it("of this turn, and of the session", () => {
    expect(editsOf(rows, true, "/w").map((f) => [f.path, f.plus, f.minus, f.parts.length])).toEqual([["a.ts", 1, 1, 1], ["/other/b.ts", 1, 1, 1]]);
    expect(editsOf(rows, false, "/w/").map((f) => [f.path, f.plus, f.parts.length])).toEqual([["a.ts", 2, 2], ["/other/b.ts", 1, 1]]);
  });
  it("shows a new file whole, and says when lines are missing", () => {
    const [f] = editsOf(edit(1, "/w/n", [], {}, { content: "x\ny\n" }), false, "/w");
    expect([f.how, f.plus, f.parts]).toEqual(["new", 2, [{ old: 0, new: 1, lines: ["+x", "+y"] }]]);
    const cut = edit(1, "/w/n", one);
    cut[1].more!.patchCut = true;
    expect(editsOf(cut, false, null)[0].why).toMatch(/Not all/);
    expect(editsOf(edit(1, "/w/n", null), false, null)[0].why).toMatch(/does not say/);
  });
});

describe("lines and comments", () => {
  it("numbers each line where it stands", () => {
    expect(linesOf({ old: 5, new: 7, lines: [" a", "-b", "+c", "+d", " e", "\\ No newline at end of file"] }).map((l) => l.sign + l.at)).toEqual([" 7", "-6", "+8", "+9", " 10", "\\0"]);
  });
  it("keeps one comment for a line, and writes them as one message", () => {
    const n = (at: number, text: string, sign: Note["sign"] = "+"): Note => ({ path: "a.ts", at, sign, line: "  x()", text });
    let notes = noted([], n(9, "Why?"));
    notes = noted(notes, n(2, " Old ", "-"));
    notes = noted(notes, n(9, "Why this?"));
    expect(asMessage(notes)).toBe("Comments on the changes:\n\na.ts:2 (a line that is gone, by its old number)\n> x()\nOld\n\na.ts:9\n> x()\nWhy this?");
    expect(noted(notes, n(9, " "))).toHaveLength(1);
    expect(asMessage([n(1, "a")])).toMatch(/^A comment on a change:/);
  });
  it("knows when a file has changed since", () => {
    const f = { path: "a", how: "changed" as const, plus: 1, minus: 0, why: "", parts: [{ old: 1, new: 1, lines: ["+a"] }] };
    expect(markOf(f)).toBe(markOf({ ...f }));
    expect(markOf(f)).not.toBe(markOf({ ...f, parts: [{ old: 1, new: 1, lines: ["+b"] }] }));
  });
});
