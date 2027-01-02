import { describe, expect, it } from "vitest";
import { apart, liveName, shownOf } from "./runs";

const of = (n: number) => Array.from({ length: n }, (_, i) => ({ id: "t" + i }));
const ids = (n: number, lines: number, open: string | null = null) => shownOf(of(n), lines, open).map((t) => t.id).join(" ");

describe("what runs, under the box", () => {
  it("shows all of it where it fits", () => {
    expect(ids(3, 4)).toBe("t0 t1 t2");
    expect(ids(6, 20)).toBe("t0 t1 t2 t3 t4 t5");
  });
  it("keeps a line for the rest, and always one that runs", () => {
    expect(ids(3, 3)).toBe("t0");
    expect(ids(5, 5)).toBe("t0 t1 t2");
    expect(ids(9, 20)).toBe("t0 t1 t2 t3 t4 t5");
    expect(ids(4, 0)).toBe("t0");
  });
  it("shows the one that is open", () => {
    expect(ids(5, 5, "t4")).toBe("t0 t1 t4");
    expect(ids(5, 5, "t1")).toBe("t0 t1 t2");
    expect(ids(5, 5, "gone")).toBe("t0 t1 t2");
  });
});

describe("pages that a session listens to", () => {
  const live = (n: number) => ({ name: `live updates for artifact https://claude.ai/artifact/Bed${n}` });
  const agent = { name: "Looks for frost" };
  it("are one line from two on, and never push the work away", () => {
    expect(apart([live(1), agent, live(2)])).toEqual({ work: [agent], live: [live(1), live(2)] });
    expect(apart([live(1), agent])).toEqual({ work: [live(1), agent], live: [] });
    expect(apart([{ name: "Says live updates for artifact" }, live(1), live(2)]).work).toHaveLength(1);
  });
  it("are told from each other by the end of their address", () => {
    expect(liveName(live(7).name)).toBe("Bed7");
    expect(liveName("live updates for artifact https://claude.ai/public/artifacts/abc-1")).toBe("abc-1");
    expect(liveName("live updates for artifact The garden")).toBe("The garden");
  });
});
