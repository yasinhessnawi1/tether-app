import { describe, expect, it } from "vitest";
import { edited, moved, parseButtons, shifted, shownFor, twins, type Button } from "./buttons";

const a = { id: "a", name: "Prod", url: "https://example.com/" };
const b = { id: "b", name: "Dev", url: "http://localhost:5173/" };
const REPO = "https://github.com/acme/shop";
const HERE = "local|/work/shop";
const THERE = "peer:abc|/home/me/shop";

const btn = (id: string, over: Partial<Button> = {}): Button => ({ id, name: "N" + id, url: "https://example.com/" + id, place: HERE, pos: 0, repo: REPO, ...over });
const ids = (list: Button[]) => list.map((x) => x.id).join("");

describe("project buttons", () => {
  it("reads what older versions wrote, and drops what is no button", () => {
    expect(parseButtons(JSON.stringify({ p: [a, b] }))).toEqual({ p: [a, b] });
    expect(parseButtons(JSON.stringify({ p: [a, null, { id: "x" }, { ...b, name: "" }], q: 3, r: [] }))).toEqual({ p: [a] });
    for (const bad of [null, "", "[]", "nonsense", "3"]) expect(parseButtons(bad)).toEqual({});
  });

  it("belong to their place, in their order", () => {
    const all = [btn("b", { pos: 1 }), btn("a", { pos: 1 }), btn("c"), btn("x", { place: "local|/work/other", repo: null })];
    expect(ids(shownFor(all, HERE, null))).toBe("cab");
    expect(ids(shownFor(all, "local|/none", null))).toBe("");
  });

  it("follow the repository to another computer, not to another folder of this one", () => {
    const all = [btn("a"), btn("b", { place: THERE, repo: REPO.toUpperCase().replace("HTTPS://GITHUB.COM", "https://github.com") }), btn("c", { place: "local|/work/shop-2" }), btn("d", { place: "peer:abc|/x", repo: null })];
    expect(ids(shownFor(all, HERE, REPO))).toBe("ab");
    expect(ids(shownFor(all, THERE, REPO))).toBe("abc");
    expect(ids(shownFor(all, HERE, null))).toBe("a");
  });

  it("of an ssh machine stay there", () => {
    const all = [btn("a"), btn("s", { place: "box|/srv/shop" })];
    expect(ids(shownFor(all, HERE, REPO))).toBe("a");
    expect(ids(shownFor(all, "box|/srv/shop", REPO))).toBe("s");
  });

  it("are shown once when two computers have the same, and change together", () => {
    const same = { name: "Prod", url: "https://example.com/" };
    const all = [btn("1", { ...same, place: THERE }), btn("2", { ...same, pos: 1 }), btn("3", { place: THERE, pos: 2 })];
    expect(ids(shownFor(all, HERE, REPO))).toBe("23");
    expect(ids(twins(all, HERE, REPO, all[1]))).toBe("21");
    expect(ids(twins(all, HERE, REPO, all[2]))).toBe("3");
    // both for one folder: made here, and on another computer that looked at it
    const both = [btn("1", same), btn("2", same), btn("3", { pos: 1 })];
    expect(ids(shownFor(both, HERE, null))).toBe("13");
    expect(ids(twins(both, HERE, null, both[0]))).toBe("12");
    // and moved together, or the hidden one would stand in the old place
    const after = shifted(both, HERE, null, "1", 1);
    expect(after.map((x) => x.id + x.pos).sort()).toEqual(["11", "21", "30"]);
    expect(ids(shownFor(after, HERE, null))).toBe("31");
  });

  it("are saved also when they were removed elsewhere while the form was open", () => {
    const to = { name: "Live", url: "https://example.com/live" };
    const had = btn("a");
    expect(edited([had, btn("b")], HERE, REPO, had, to)).toEqual([{ ...had, ...to }]);
    expect(edited([btn("b")], HERE, REPO, had, to)).toEqual([{ ...had, ...to }]);
  });

  it("move within the edges, and only what changes is written", () => {
    const row = [btn("a", { pos: 0 }), btn("b", { pos: 1 }), btn("c", { pos: 2 })];
    expect(moved(row, "b", -1).map((x) => x.id + x.pos)).toEqual(["b0", "a1"]);
    expect(moved(row, "a", -1)).toEqual([]);
    expect(moved(row, "c", 1)).toEqual([]);
    expect(moved(row, "x", 1)).toEqual([]);
    // from two computers, with equal places
    const flat = [btn("a"), btn("b"), btn("c")];
    expect(ids(shownFor(moved(flat, "c", -1).concat(btn("a")), HERE, null))).toBe("acb");
  });
});
