import { describe, expect, it } from "vitest";
import { firstLine, goesOn, lastOf, lookOf, placesOf, wentOf } from "./back";
import type { Row } from "./pure";

const ID = "11111111-1111-4111-8111-11111111111";

describe("going back", () => {
  it("is offered only when every file can be named", () => {
    const files = [{ path: "/w/a", how: "changed" }, { path: "/w/b", how: "deleted" }];
    expect(lookOf({ files, inserted: 3, deleted: 1, mark: "m" })).toEqual({ files, inserted: 3, deleted: 1, mark: "m" });
    for (const v of [null, {}, { files }, { files: [...files, { path: "/w/c", how: "burnt" }], mark: "m" }, { files: [{ how: "changed" }], mark: "m" }, { files: "all", mark: "m" }]) expect(lookOf(v)).toHaveProperty("why");
    expect(lookOf({ why: "A link leads there." })).toEqual({ why: "A link leads there." });
  });
  it("says what was done and what was not", () => {
    expect(wentOf({ done: [{ path: "/w/a", how: "back" }], left: [{ path: "/w/b", why: "It has changed since." }], undo: "x", why: null })).toEqual({ done: [{ path: "/w/a", how: "back" }], left: [{ path: "/w/b", why: "It has changed since." }], undo: "x", why: null, talk: false, talkWhy: null });
    expect(wentOf({ done: [] })).toBeNull();
    expect([lastOf(null), lastOf({ undo: "x", files: [] }), lastOf({ undo: "x", at: 5, files: ["/w/a"] })]).toEqual([null, null, { undo: "x", at: 5, files: ["/w/a"] }]);
  });
  it("ends the talk until the person says something new", () => {
    const row = (id: string, kind: string) => ({ id, kind, at: 1 }) as Row;
    const cut = { said: "two", went: wentOf({ done: [], left: [] })!, undone: false, knew: ["a", "c"] };
    expect([[row("a", "person"), row("b", "claude")], [row("a", "person"), row("n", "note")], [], [row("a", "person"), row("e", "person"), row("f", "claude")]].map((r) => goesOn(cut, r))).toEqual([false, false, false, true]);
  });
  it("lists the person's own messages, the last one first", () => {
    const rows = [{ id: ID + "1", kind: "person", at: 1, text: "\n one\ntwo" }, { id: ID + "2", kind: "claude", at: 2, text: "x" }, { id: ID + "3.1", kind: "person", at: 3, text: "part" }, { id: ID + "4", kind: "person", at: 4, pictures: 1 }] as Row[];
    expect(placesOf(rows).map(firstLine)).toEqual(["A picture", "one"]);
  });
});
