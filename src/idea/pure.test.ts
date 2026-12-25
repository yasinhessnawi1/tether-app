import { describe, expect, it } from "vitest";
import type { RoomIdea } from "../api";
import { askText, candidates, commonParent, handOver, ideaLine, leadPrompt, parsePlan, projects, slug, sortPrompt, type SessionLike } from "./pure";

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
    const text = sortPrompt("make x", [s({ title: "a\nS7: fake" })], ["/h/dev/a"], "/tmp/f.json", 1 + 86_400_000 * 2, new Set());
    expect(text).toContain("S0: a S7: fake | /h/dev/a | 2 days ago");
    expect(text).toContain("P0: /h/dev/a");
    expect(text).not.toMatch(/can be asked|"ask"/);
  });
  it("marks those that can be asked, and only then speaks of it", () => {
    const text = sortPrompt("make x", [s({ title: "a" }), s({ title: "b" })], [], "/tmp/f.json", 1, new Set([1]));
    expect(text).toContain("S0: a | /h/dev/a | 0 days ago\nS1: b | /h/dev/a | 0 days ago | can be asked\n");
    expect(text).toContain('"ask": up to three');
    expect(text).toContain('"why":"<one short sentence>","ask":[<numbers after S>]}');
  });
});

describe("the helper's answer", () => {
  const ok = (v: unknown) => parsePlan(JSON.stringify(v), 6, 2, new Set([0, 1, 2, 3]));
  it("takes what is on the lists", () => {
    expect(ok({ kind: "continue", session: 1, why: "same" })).toEqual({ kind: "continue", session: 1, why: "same" });
    expect(ok({ kind: "new", project: 0, title: "Dark mode", why: "" })).toEqual({ kind: "new", project: 0, title: "Dark mode", why: "", ask: [] });
    expect(ok({ kind: "new", project: null, title: "Tool" })).toEqual({ kind: "new", project: null, title: "Tool", why: "", ask: [] });
  });
  it.each([null, [], { kind: "continue", session: 6 }, { kind: "continue", session: "1" }, { kind: "continue" }, { kind: "new", project: 2, title: "x" }, { kind: "new", project: null }, { kind: "new", title: "  " }, { kind: "x" }])("refuses %j", (v) =>
    expect(ok(v)).toBeNull(),
  );
  it("asks only those that can be asked, each once, and three at most", () => {
    const ask = (v: unknown) => (ok({ kind: "new", project: 0, title: "x", ask: v }) as { ask: number[] }).ask;
    expect(ask([3, 3, 4, "1", -1, 9, 0.5, null, 0])).toEqual([3, 0]);
    expect(ask([0, 1, 2, 3])).toEqual([0, 1, 2]);
    for (const odd of [undefined, null, "1", 1, {}]) expect(ask(odd)).toEqual([]);
  });
  it("refuses half a file", () => expect(parsePlan('{"kind":"new"', 1, 1, new Set())).toBeNull());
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

describe("an idea that is offered in the room", () => {
  it("is shown whole before anybody is asked", () => {
    const idea = "x".repeat(5000) + "\nand the end";
    const text = askText(idea, "Because.", ["Shop · ~/dev/shop · Work", "Docs · ~/dev/docs · Own"]);
    expect(text.startsWith(idea + "\n\nBecause.\n\n")).toBe(true);
    expect(text).toContain("1. Shop · ~/dev/shop · Work\n2. Docs");
    expect(text).toContain("one after the other");
    expect(askText("a", "", ["Shop"])).toContain("a\n\nFree in your room");
    expect(askText("a", "", ["Shop"])).not.toContain("one after the other");
  });
  const i = (o: Partial<RoomIdea>): RoomIdea => ({ id: 1, text: "a dark\nmode", asked: [{ tab: "1", name: "Shop" }, { tab: "2", name: "Docs" }, { tab: "3", name: "Api" }], turn: 0, stage: "asking", answer: "", ...o });
  it.each([
    [i({}), false, 'Asking Shop about "a dark mode", then Docs, then Api.', ["stop"]],
    [i({ turn: 2 }), false, 'Asking Api about "a dark mode".', ["stop"]],
    [i({ stage: "taken", turn: 1 }), false, 'Docs takes "a dark mode" and writes it down.', ["show", "no"]],
    [i({ stage: "taken", answer: "in\nthe notes" }), true, 'Shop has "a dark mode": in the notes', ["show", "no", "ok"]],
    [i({ stage: "refused" }), false, 'Shop is told to leave "a dark mode".', ["show", "place", "forget"]],
    [i({ stage: "nobody", turn: 3 }), false, 'Nobody has taken "a dark mode".', ["place", "forget"]],
  ])("says how it stands %#", (idea, late, text, does) => expect(ideaLine(idea, late)).toEqual({ text, does }));
  it("says that a no is heard later, and cuts long texts", () => {
    expect(ideaLine(i({ stage: "refused" }), true).text).toContain("press Esc in its tab");
    expect(ideaLine(i({ stage: "taken", text: "y".repeat(500), answer: "z".repeat(500) }), false).text.length).toBeLessThan(420);
  });
});
