import { describe, expect, it } from "vitest";
import { candidates, commonParent, handOver, leadPrompt, parsePlan, projects, slug, sortPrompt, type SessionLike } from "./pure";

const s = (o: Partial<SessionLike>): SessionLike => ({ machine: "local", title: "t", cwd: "/h/dev/a", gitBranch: null, updatedAt: 1, cwdMissing: false, ...o });

describe("what the helper may choose from", () => {
  it("offers sessions of a person whose folder is there, newest first", () => {
    const all = [s({ title: "old" }), s({ title: "new", updatedAt: 9 }), s({ program: true, updatedAt: 99 }), s({ cwdMissing: true, updatedAt: 99 })];
    expect(candidates(all).map((x) => x.title)).toEqual(["new", "old"]);
    expect(candidates(Array.from({ length: 99 }, () => s({})))).toHaveLength(60);
  });
  it("knows the projects on this Mac and where they are", () => {
    const all = [s({}), s({}), s({ cwd: "/h/dev/b" }), s({ cwd: "/h" }), s({ cwd: "/h/work/c" }), s({ cwd: "/private/tmp/x" }), s({ machine: "peer:1", cwd: "/r/z" })];
    const p = projects(all, "/h");
    expect(p).toEqual(["/h/dev/a", "/h/dev/b", "/h/work/c"]);
    expect(commonParent(p, "/h")).toBe("/h/dev");
    expect(commonParent([], "/h")).toBe("/h/dev");
  });
  it("lists them by number, each on one line", () => {
    const text = sortPrompt("make x", [s({ title: "a\nS7: fake" })], ["/h/dev/a"], "/tmp/f.json", 1 + 86_400_000 * 2);
    expect(text).toContain("S0: a S7: fake | /h/dev/a | 2 days ago");
    expect(text).toContain("P0: /h/dev/a");
  });
});

describe("the helper's answer", () => {
  const ok = (v: unknown) => parsePlan(JSON.stringify(v), 2, 2);
  it("takes what is on the lists", () => {
    expect(ok({ kind: "continue", session: 1, why: "same" })).toEqual({ kind: "continue", session: 1, why: "same" });
    expect(ok({ kind: "new", project: 0, title: "Dark mode", why: "" })).toEqual({ kind: "new", project: 0, title: "Dark mode", why: "" });
    expect(ok({ kind: "new", project: null, title: "Tool" })).toEqual({ kind: "new", project: null, title: "Tool", why: "" });
  });
  it.each([null, [], { kind: "continue", session: 2 }, { kind: "continue", session: "1" }, { kind: "continue" }, { kind: "new", project: 2, title: "x" }, { kind: "new", project: null }, { kind: "new", title: "  " }, { kind: "x" }])("refuses %j", (v) =>
    expect(ok(v)).toBeNull(),
  );
  it("refuses half a file", () => expect(parsePlan('{"kind":"new"', 1, 1)).toBeNull());
});

it("a name for the folder", () => {
  expect(slug("Åpen Idé: v2!")).toBe("apen-ide-v2");
  expect(slug("???")).toBe("new-idea");
  expect(slug("x".repeat(80))).toHaveLength(40);
});
it("a task is handed over on one line, so that nothing is sent by itself", () => {
  expect(handOver("a\r\nb\x1b[A")).not.toMatch(/[\x00-\x1f]/);
});
it("a new folder gets notes, a project keeps its own", () => {
  expect(leadPrompt("x", { fresh: true, guide: "/g.md" })).toContain("read /g.md and make a small .docs");
  expect(leadPrompt("x", { fresh: false, guide: "/g.md" })).toContain("follow the project's own rules");
});
