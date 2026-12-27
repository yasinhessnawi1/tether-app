import { expect, it } from "vitest";
import { Usage, along, inOrder, shifted } from "./usage";

const tabs = ["a", "b", "c", "d"];

it("sorts by use", () => {
  const u = new Usage();
  u.spend("a", 900);
  u.spend("b", 300);
  u.spend("c", 200);
  expect(tabs.reduce((n, t) => n + u.share(t, tabs), 0)).toBeCloseTo(1);
  expect(u.sorted(["d", "c", "b", "a"])).toEqual(["a", "b", "c", "d"]);
});
it("what was used long ago fades", () => {
  const u = new Usage();
  u.spend("a", 3600);
  u.spend("b", 1800);
  u.spend("b", 1800);
  u.spend("b", 1800);
  expect(u.share("b", ["a", "b"])).toBeGreaterThan(0.6);
});
it("comes back after a restart, and survives nonsense", () => {
  const u = new Usage();
  u.spend("a", 900);
  u.spend("b", 100);
  expect(new Usage(u.text()).text()).toBe(u.text());
  // as 0.22 wrote it
  expect(new Usage('{"total":1000,"rows":[["a",900,0],["b",100,900]]}').share("a", ["a", "b"])).toBe(0.9);
  for (const bad of [null, "", "[]", '{"total":-1,"rows":[]}', '{"total":5,"rows":[["a","x",0],null]}']) expect(new Usage(bad).share("a", ["a"])).toBe(0);
  u.keep(["b"]);
  expect(u.share("b", ["a", "b"])).toBe(1);
});
it.each([
  [["a", "b", "c"], ["c", "a", "b"], ["c", "a", "b"]],
  [["a", "x", "b"], ["b", "a"], ["b", "a", "x"]],
  [["x", "a"], ["a"], ["x", "a"]],
  [["a", "b"], [], ["a", "b"]],
  [["a"], ["gone", "a"], ["a"]],
])("%j remembered as %j", (keys, saved, want) => expect(inOrder(keys, saved)).toEqual(want));

it.each([
  ["ArrowRight", [1, 2, 2]],
  ["ArrowLeft", [0, 0, 1]],
  ["Home", [0, 0, 0]],
  ["End", [2, 2, 2]],
  ["a", [null, null, null]],
])("%s along three tabs", (key, want) => {
  expect([0, 1, 2].map((at) => along(3, at, key))).toEqual(want);
  expect(along(0, -1, key)).toBeNull();
});
it("a tab moves by one place, and not past the ends", () => {
  expect(shifted(["a", "b", "c"], "b", -1)).toEqual(["b", "a", "c"]);
  expect(shifted(["a", "b", "c"], "b", 1)).toEqual(["a", "c", "b"]);
  expect(shifted(["a", "b"], "a", -1)).toEqual(["a", "b"]);
  expect(shifted(["a", "b"], "b", 1)).toEqual(["a", "b"]);
});
