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

describe("what only runs or listens", () => {
  const live = (n: number) => ({ what: "watcher" as const, name: `live updates for artifact https://claude.ai/artifact/Bed${n}` });
  const of = (what: "agent" | "workflow" | "command" | "watcher" | "other", name = what as string) => ({ what, name });
  it("stands behind agents and workflows, and is one line for each kind from two on", () => {
    const all = [of("command", "a"), live(1), of("watcher", "w"), of("command", "b"), of("workflow"), live(2), of("agent"), of("other")];
    const { single, folds } = apart(all);
    expect(single.map((t) => t.name)).toEqual(["workflow", "agent", "other", "w"]);
    expect(folds.map((f) => [f.kind, f.all.length])).toEqual([["commands", 2], ["live", 2]]);
  });
  it("is a line like the others when there is one", () => {
    expect(apart([of("command"), live(1), of("agent")])).toEqual({ single: [of("agent"), of("command"), live(1)], folds: [] });
  });
  it("are told from each other by the end of their address", () => {
    expect(liveName(live(7).name)).toBe("Bed7");
    expect(liveName("live updates for artifact https://claude.ai/public/artifacts/abc-1")).toBe("abc-1");
    expect(liveName("live updates for artifact The garden")).toBe("The garden");
  });
});
