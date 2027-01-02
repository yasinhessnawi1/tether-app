import { describe, expect, it } from "vitest";
import { Faces } from "./face";
import type { Facts, State } from "./pure";
import { nothing, Queue, restored } from "./queue";

const at = (state: State, broken: string | null = null) => ({ state, broken });

describe("messages that wait", () => {
  it("sends nothing while the line is down, and keeps it", () => {
    const q = new Queue(nothing(), () => {});
    q.write("half a line");
    q.add("And this");
    expect(q.next({ ...at("prompt"), away: true })).toBeNull();
    expect([q.all.length, q.kept.draft, q.held]).toEqual([1, "half a line", false]);
    expect(q.next(at("prompt"))?.text).toBe("And this");
  });

  it("go one by one, and only when Claude rests at its prompt", () => {
    const q = new Queue(nothing(), () => {});
    q.add("one");
    q.add("two");
    for (const s of ["starting", "answers", "asks", "failed", "ended"] as const) expect(q.next(at(s)), s).toBeNull();
    expect([q.next(null), q.next(at("prompt", "x"))]).toEqual([null, null]);
    expect(q.next(at("prompt"))?.text).toBe("one");
    expect(q.take(1)?.text).toBe("one");
    expect(q.next(at("prompt"))?.text).toBe("two");
  });
  it("stay after Stop until the person says so", () => {
    const q = new Queue(nothing(), () => {});
    q.hold(true);
    expect(q.held, "nothing is there to hold").toBe(false);
    q.add("one");
    q.hold(true);
    expect(q.next(at("prompt"))).toBeNull();
    q.hold(false);
    expect(q.next(at("prompt"))?.text).toBe("one");
  });
  it("never go twice, whoever sends them", () => {
    const q = new Queue(nothing(), () => {});
    q.add("one");
    q.going = true;
    expect(q.next(at("prompt"))).toBeNull();
  });
  it("leave the box that is shown by then, unless more was written", () => {
    const q = new Queue(nothing(), () => {});
    const shown: string[] = [];
    q.box = (s) => shown.push(s);
    q.write("one");
    q.sent("one");
    q.write("one and more");
    q.sent("one");
    expect([shown, q.kept.draft]).toEqual([[""], "one and more"]);
  });
  it("can be moved and taken back", () => {
    let saved = 0;
    const q = new Queue(nothing(), () => saved++);
    for (const t of ["a", "b", "c"]) q.add(t);
    q.up(3);
    q.up(1);
    expect(q.all.map((w) => w.text)).toEqual(["a", "c", "b"]);
    expect([q.take(9), q.take(3)?.text, q.all.length, saved]).toEqual([null, "c", 2, 6]);
  });
  it("wait for the person after a new start, and what is broken is nothing", () => {
    expect(restored({ draft: "d", waiting: [{ id: 7, text: "x" }, { text: 3 }, null, { text: " " }], held: false })).toEqual({ ...nothing(), draft: "d", waiting: [{ id: 1, text: "x" }], held: true });
    expect(restored({ waiting: [{ text: "", pictures: ["a.png"] }, { text: "/x", foreign: true }], aside: "later", pasted: { m: "long", n: 3 } })).toEqual({ draft: "", waiting: [{ id: 1, text: "", pictures: ["a.png"] }, { id: 2, text: "/x", foreign: true }], held: true, aside: "later", pasted: { m: "long" } });
    for (const bad of [null, "x", { waiting: {}, draft: 1 }]) expect(restored(bad)).toEqual(nothing());
  });
});

it("a long paste stands small in the box, and goes whole", () => {
  const q = new Queue(nothing(), () => {});
  const mark = q.fold("a\nb\n$& c");
  expect(mark).toBe("[Pasted text 1, 3 lines]");
  q.write("Look at " + mark + " and say");
  expect(q.unfold(q.kept.draft)).toBe("Look at a\nb\n$& c and say");
  expect(q.fold("x")).toBe("[Pasted text 2, 1 letters]");
  q.sent("Look at a\nb\n$& c and say");
  expect([q.kept.draft, q.kept.pasted]).toEqual(["", {}]);
});

it("what did not work out keeps the terminal until the person has been there", () => {
  const f = { state: "prompt", broken: null } as Facts;
  const none = { here: false, ignored: false };
  const why: string[] = [];
  const faces = new Faces("view", (w) => why.push(w));
  faces.see(f, none, 0);
  faces.failed("no proof", "Look there");
  faces.see(f, none, 10);
  expect(faces.now()).toEqual({ face: "terminal", why: "Look there", asks: true });
  expect(faces.toggle()).toBe(true);
  expect(faces.toggle()).toBe(false);
  faces.see(f, none, 20);
  expect([faces.now().face, why]).toEqual(["view", ["no proof"]]);
});

describe("something picked for the box", () => {
  it("puts what was written aside, and loses none of it", () => {
    const q = new Queue(nothing(), () => {});
    expect(q.picked("/deploy ")).toBe("/deploy ");
    expect(q.kept.aside).toBeNull();
    q.write("half a line");
    expect([q.picked("/deploy "), q.kept.aside]).toEqual(["/deploy ", "half a line"]);
    // One is put aside already.
    q.write("and another\n");
    expect([q.picked("/deploy "), q.kept.aside]).toEqual(["and another\n/deploy ", "half a line"]);
  });
  it("takes the place of the words it was looked for with", () => {
    const q = new Queue(nothing(), () => {});
    q.write("/dep");
    expect([q.picked("/deploy "), q.kept.aside]).toEqual(["/deploy ", null]);
  });
  it("leaves the long texts with what was put aside", () => {
    const q = new Queue(nothing(), () => {});
    const mark = q.fold("a\nb");
    q.write("Look at " + mark);
    q.write(q.picked("/deploy "));
    q.sent("/deploy ");
    expect(q.unfold(q.kept.aside!)).toBe("Look at a\nb");
  });
});
