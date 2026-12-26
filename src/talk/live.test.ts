import { describe, expect, it } from "vitest";
import { blocks, grown, isLive, liveRows, type Row } from "./pure";

describe("what Claude writes now", () => {
  it("grows by its parts, and goes when the transcript has it", () => {
    let l = grown([], [{ id: 1, from: 0, to: 5, text: "Hello" }]);
    l = grown(l, [{ id: 1, from: 5, to: 9, text: " ü!" }, { id: 2, from: 0, to: 1, text: "M" }]);
    expect(l.map((t) => t.text)).toEqual(["Hello ü!", "M"]);
    expect(grown(l, [{ id: 2, from: 1, to: 2, text: "o" }])).toEqual([{ id: 2, to: 2, text: "Mo" }]);
    expect(grown(l, [])).toEqual([]);
  });

  it("stands at the end as Claude's words", () => {
    const rows: Row[] = [{ id: "a", at: 0, kind: "person", text: "Hi" }];
    const all = blocks([...rows, ...liveRows([{ id: 3, to: 2, text: "Yo" }, { id: 4, to: 1, text: " " }])]);
    expect(all.map((b) => [b.kind, isLive(b.id)])).toEqual([["said", false], ["text", true]]);
  });
});
