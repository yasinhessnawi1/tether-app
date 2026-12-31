import { describe, expect, it } from "vitest";
import { OldCopies, oldCopyText } from "./oldcopy";

describe("a file whose machine does not answer", () => {
  it("is told once for what is opened at the same moment, and again later", () => {
    const o = new OldCopies();
    const told: string[] = [];
    o.tell = (m, p) => told.push(m + p);
    o.saw("a", "/1", null, 1_000);
    o.saw("a", "/2", 5, 1_000);
    o.saw("a", "/3", 5, 1_500);
    o.saw("b", "/4", 5, 1_500);
    o.saw("a", "/5", 5, 4_000);
    expect(told).toEqual(["a/2", "b/4", "a/5"]);
  });
  it("names the machine, the file and that it may be older", () => {
    const text = oldCopyText("Box", "C:\\work\\plan.pdf", Date.UTC(2026, 0, 5, 12));
    expect(text).toMatch(/^Box does not answer\. "plan\.pdf" is shown as it was fetched last, written .*2026.*older/);
  });
});
