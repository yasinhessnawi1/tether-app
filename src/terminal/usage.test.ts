import { expect, it } from "vitest";
import { Usage, inOrder } from "./usage";

const tabs = ["a", "b", "c", "d"];

it("the tab that is used most stands out, the one nobody opens steps back", () => {
  const u = new Usage();
  tabs.forEach((t) => u.opened(t));
  expect(tabs.map((t) => u.weight(t, tabs))).toEqual(["", "", "", ""]);
  u.spend("a", 900);
  u.spend("b", 300);
  u.spend("c", 200);
  expect(tabs.map((t) => u.weight(t, tabs))).toEqual(["main", "", "", "minor"]);
  expect(tabs.reduce((n, t) => n + u.share(t, tabs), 0)).toBeCloseTo(1);
  expect(u.sorted(["d", "c", "b", "a"])).toEqual(["a", "b", "c", "d"]);
});
it("a new tab is not called little used", () => {
  const u = new Usage();
  for (const t of ["a", "b", "c"]) u.spend(t, 600);
  u.opened("d");
  expect(u.weight("d", tabs)).toBe("");
  u.spend("a", 700);
  expect(u.weight("d", tabs)).toBe("minor");
});
it("what was used long ago fades", () => {
  const u = new Usage();
  u.spend("a", 3600);
  u.spend("b", 1800);
  u.spend("b", 1800);
  u.spend("b", 1800);
  expect(u.share("b", ["a", "b"])).toBeGreaterThan(0.6);
});
it("with one or two tabs all are equal", () => {
  const u = new Usage();
  u.spend("a", 9000);
  u.opened("b");
  expect(u.weight("a", ["a", "b"])).toBe("");
});
it("comes back after a restart, and survives nonsense", () => {
  const u = new Usage();
  u.spend("a", 900);
  u.spend("b", 100);
  expect(new Usage(u.text()).text()).toBe(u.text());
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
