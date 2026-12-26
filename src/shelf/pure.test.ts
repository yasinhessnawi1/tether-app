import { describe, expect, it } from "vitest";
import { answerText, history, inTurn, isHere, onItsWay, parts, queue, soonHeard, unread, type Item } from "./pure";

const item = (o: Partial<Item>): Item => ({
  machine: "local", uid: 1, id: "Q1", kind: "question", ask: "Blue?", options: [], recommended: null, because: "",
  more: { problem: "", fix: "", effect: "", pros: [], cons: [], alternatives: [], steps: [] },
  project: "/w/shop", by: { pid: 1, session: "s", title: "Shop", account: null, cwd: "/w/shop" }, at: 1, answer: null, withdrawn: null, heard: false, tab: "pty-1", held: null, ...o,
});
const answer = (at: number, o = {}) => ({ choice: "Yes", comment: "", done: false, dropped: false, at, ...o });
const ws = { machine: "local", root: "/w/shop" };

describe("the shelf", () => {
  it("knows what belongs to the open project", () => {
    expect(isHere(item({}), { machine: "local", root: "/w/shop/src" })).toBe(true);
    expect(isHere(item({}), { machine: "local", root: "/w/shop-2" })).toBe(false);
    expect(isHere(item({}), { machine: "peer:x", root: "/w/shop" })).toBe(false);
    // a worktree lies beside its project
    expect(isHere(item({ by: { pid: 1, session: null, title: "", account: null, cwd: "/w/shop-x" } }), { machine: "local", root: "/w/shop-x" })).toBe(true);
    expect(isHere(item({}), null)).toBe(false);
  });

  it("puts this project first, and the oldest before the others", () => {
    const all = [item({ uid: 1, project: "/w/a", at: 1, by: { ...item({}).by, cwd: "/w/a" } }), item({ uid: 2, at: 9 }), item({ uid: 3, at: 5 }), item({ uid: 4, answer: answer(1) }), item({ uid: 5, withdrawn: "" })];
    expect(queue(all, ws).map((q) => q.uid)).toEqual([3, 2, 1]);
    expect(unread(all).map((q) => q.uid)).toEqual([4]);
  });

  it("keeps the history of each project", () => {
    const all = [
      item({ uid: 1, project: "/w/a", by: { ...item({}).by, cwd: "/w/a" }, answer: answer(50), heard: true }),
      item({ uid: 2, answer: answer(10), heard: true }),
      item({ uid: 3, answer: answer(20, { comment: "but dark" }) }),
      item({ uid: 4 }),
    ];
    expect(history(all, ws).map((g) => [g.project, g.items.map((q) => q.uid)])).toEqual([["/w/shop", [3, 2]], ["/w/a", [1]]]);
    expect(history(all, ws, "DARK").flatMap((g) => g.items.map((q) => q.uid))).toEqual([3]);
  });

  it("says what was answered and where that is", () => {
    expect(answerText(item({ answer: answer(1, { comment: "but dark" }) }))).toBe("Yes: but dark");
    expect(answerText(item({ answer: answer(1, { choice: null, done: true }) }))).toBe("Done");
    expect(answerText(item({ answer: answer(1, { choice: null, dropped: true }) }))).toBe("Not answered");
    expect(answerText(item({ withdrawn: "found it" }))).toBe("Withdrawn: found it");
    const at = (o: Partial<Item>) => onItsWay(item({ answer: answer(1000), ...o }), 9000, 5000);
    expect(onItsWay(item({ answer: answer(8000) }), 9000, 5000)).toBe("Sent in a moment");
    expect(at({ tab: null })).toContain("closed");
    expect(at({ held: "typed" })).toContain("prompt");
    expect(at({ held: "works" })).toContain("next step");
    expect(at({})).toBe("It was told.");
  });

  it("looks often only where a session may hear its answer soon", () => {
    const MIN = 60_000;
    const at = (o: Partial<Item>) => soonHeard(item({ answer: answer(0), ...o }), 10 * MIN);
    expect([at({}), at({ tab: null }), at({ tab: null, answer: answer(8 * MIN) }), at({ heard: true }), at({ answer: null })]).toEqual([true, false, true, false, false]);
  });

  it("looks once more when something came while it looked", async () => {
    let there = 1;
    let shown = 0;
    let go = (): void => {};
    let looks = 0;
    const look = inTurn(async () => {
      looks++;
      const read = there;
      await new Promise<void>((r) => (go = r));
      shown = read;
    });
    const first = look();
    there = 2;
    const second = look();
    void look();
    go();
    await new Promise((r) => setTimeout(r));
    go();
    await Promise.all([first, second]);
    expect([shown, looks]).toEqual([2, 2]);
    const third = look();
    go();
    await third;
    expect(looks).toBe(3);
  });

  it("shows only the parts that say something", () => {
    expect(parts({ problem: "", fix: "Do it", effect: "", pros: [], cons: ["Slow"], alternatives: [], steps: ["One"] }).map((p) => p.title)).toEqual(["The fix", "Against"]);
  });
});
