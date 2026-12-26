import { describe, expect, it } from "vitest";
import { isWeb, piles, projects, waiting, type Item } from "./cards";

const card = (uid: number, more: Partial<Item> = {}): Item => ({ uid, machine: "local", kind: "finished", title: "t" + uid, text: "x", link: null, project: "/code/shop", by: { pid: 1, session: "a", title: "Shop", account: null, cwd: "/code/shop" }, at: uid * 1000, seen: false, done: false, tab: null, ...more });
const ids = (all: Item[]) => all.map((c) => c.uid);

describe("news", () => {
  const other = { pid: 2, session: "b", title: "Shop", account: null, cwd: "/w/tide" };
  const all = [card(1), card(4, { done: true, seen: true }), card(2, { machine: "peer:x", project: "/w/shop", by: other }), card(3, { project: "/w/tide", by: other, seen: true })];

  it("is newest first, and what is put away is apart", () => {
    const p = piles(all, "", "");
    expect(p.now.map((x) => ids(x.cards))).toEqual([[3, 2, 1]]);
    expect(ids(p.earlier)).toEqual([4]);
    expect(piles([], "", "").now).toEqual([]);
  });

  it("is grouped by session or by project, and shows one project", () => {
    expect(piles(all, "session", "").now.map((x) => ids(x.cards))).toEqual([[3], [2], [1]]);
    expect(piles(all, "project", "").now.map((x) => [x.title, ids(x.cards)])).toEqual([["tide", [3]], ["shop", [2, 1]]]);
    expect(piles(all, "", "tide").now.map((x) => ids(x.cards))).toEqual([[3]]);
    expect(projects(all)).toEqual(["shop", "tide"]);
  });

  it("counts what was not on the screen", () => expect(waiting(all)).toBe(2));

  it("knows an address from a file", () => {
    expect(["https://a.test", "HTTP://a.test", "/a/https://b", "javascript:alert(1)", "C:\\a.md"].map(isWeb)).toEqual([true, true, false, false, false]);
  });
});
