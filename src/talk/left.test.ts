import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { added, leaves, leftOf, taken, without, type Left, type Who } from "./left";
import { nothing, Queue } from "./queue";

const who = (more: Partial<Who> = {}): Who => ({ machine: "local", session: "s-1", folder: "/w/shop", ...more });
const of = (draft: string, at = 1000, more: Partial<Who> = {}): Left => leaves(who(more), { ...nothing(), draft }, 0, at)!;

describe("the words of a tab that is closed", () => {
  it("come back with their session, and nothing goes by itself", () => {
    const was = new Queue(nothing(), () => {});
    was.add("first");
    was.add("/own thing", ["a.png"], true);
    was.kept.aside = "put aside";
    was.write("Look at " + was.fold("a\nb"));
    const left = added([], leaves(who(), was.kept, 1, 1000)!);
    const { mine, rest } = taken(leftOf(JSON.parse(JSON.stringify(left)), 2000), who(), 2000);
    expect([mine.length, rest]).toEqual([1, []]);
    const q = new Queue(nothing(), () => {});
    let box = "";
    q.box = (t) => (box = t);
    q.back(mine[0]);
    expect([q.unfold(box), q.kept.aside, q.all.map((w) => [w.text, w.pictures, w.foreign])]).toEqual(["Look at a\nb", "put aside", [["first", undefined, undefined], ["/own thing", undefined, true]]]);
    expect([q.held, q.next({ state: "prompt", broken: null })]).toEqual([true, null]);
    expect([without(mine[0].pictures), without(1), without(0)]).toEqual(["The 2 pictures that were with it are gone. Add them again.", "The picture that was with it is gone. Add it again.", ""]);
  });
  it("leave what the person has begun anew in the box", () => {
    const q = new Queue(nothing(), () => {});
    q.write("new " + q.fold("n\nn"));
    const was = new Queue(nothing(), () => {});
    was.kept.aside = "older";
    was.write("old " + was.fold("o\no"));
    q.back(leaves(who(), was.kept, 0, 1)!);
    expect([q.unfold(q.kept.draft), q.unfold(q.kept.aside!), q.all.map((w) => w.text), q.held]).toEqual(["new n\nn", "old o\no", ["older"], true]);
  });
  it("belong to one session on one machine, or to the folder when nothing was said", () => {
    const all = [of("a"), of("b", 1000, { machine: "peer:x" }), of("c", 1000, { session: null }), of("d", 1000, { session: null, folder: "/w/other" })];
    const get = (w: Who) => taken(all, w, 2000).mine.map((l) => l.draft);
    expect([get(who()), get(who({ folder: "/elsewhere" })), get(who({ machine: "peer:x" })), get(who({ session: null })), get(who({ session: "s-2" }))]).toEqual([["a"], ["a"], ["b"], ["c"], []]);
  });
  it("are bounded: 50 sessions, 30 days, and a size", () => {
    const day = 24 * 3600 * 1000;
    const many = Array.from({ length: 60 }, (_, i) => of("t" + i, 1000 + i, { session: "s-" + i })).reduce(added, [] as Left[]);
    expect([many.length, many[0].draft, many[49].draft]).toEqual([50, "t59", "t10"]);
    expect(leftOf([of("old", 0), of("new", 2 * day)], 30 * day).map((l) => l.draft)).toEqual(["new"]);
    const large = "x".repeat(700_000);
    expect(added([of(large, 1)], of(large + "y", 2)).map((l) => l.at)).toEqual([2]);
    expect(added([], of("x".repeat(3_000_000), 2)).length).toBe(1);
  });
  it("are nothing when nothing is written, and a broken file is nothing too", () => {
    expect(leaves(who(), { ...nothing(), draft: " \n" }, 0, 1)).toBeNull();
    for (const bad of [null, {}, [null], [{ ...of("a"), waiting: [1] }], [{ ...of("a"), pasted: { x: 1 } }], [{ ...of("a"), machine: 3 }]]) expect(leftOf(bad, 1000)).toEqual([]);
  });
  it("are taken before the tab is forgotten", () => {
    expect(readFileSync("src/talk/index.ts", "utf8")).toMatch(/"tab-gone", \(key\) => \{\s*gone\(key\);[\s\S]*kept\.delete\(key\)/);
  });
});
