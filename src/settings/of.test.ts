import { expect, it } from "vitest";
import type { SettingOf } from "../api";
import { controlOf, hintOf, partsOf, shapeOf } from "./of-pure";

const one = (more: Partial<SettingOf>): SettingOf => ({ word: "w", name: "N", part: "look", value: "", now: "", to: [], where: "", ...more });
const to = (...words: string[]): [string, string][] => words.map((w) => [w, w]);

it("has the parts of the window that the device has, and what is new there last", () => {
  expect(partsOf([one({ part: "later" }), one({ part: "about" }), one({ part: "look" }), one({ part: "about" })])).toEqual([["look", "Look"], ["about", "About"], ["later", "later"]]);
  expect(partsOf([one({ part: "constructor" })])).toEqual([["constructor", "constructor"]]);
  expect(partsOf([])).toEqual([]);
});

it("draws each kind of choice, also one it does not know", () => {
  expect(controlOf(one({}))).toBe("text");
  expect(controlOf(one({ to: to("on", "off") }))).toBe("tick");
  expect(controlOf(one({ to: to("light", "dark") }))).toBe("pick");
  expect(controlOf(one({ to: to("only when I ask for it aloud", "never in my whole life") }))).toBe("list");
  expect(controlOf(one({ to: to("1", "2", "3", "4", "5", "6") }))).toBe("list");
});

it("says where what is only shown is done, and what is not as it was chosen", () => {
  expect(hintOf(one({ where: "tether pair" }))).toBe("Only shown here. Where it is done, on that device: tether pair.");
  expect(hintOf(one({ where: "on that device itself" }))).toBe("Only changed on that device itself.");
  expect(hintOf(one({ to: to("on", "off"), value: "on", now: "on" }))).toBe("");
  expect(hintOf(one({ to: to("on", "off"), value: "on", now: "on, but this system does not start it" }))).toContain("does not start it");
});

it("keeps its controls while only what is chosen changes", () => {
  expect(shapeOf([one({ value: "a", now: "a" })])).toBe(shapeOf([one({ value: "b", now: "b" })]));
  expect(shapeOf([one({ to: to("a") })])).not.toBe(shapeOf([one({ to: to("a", "b") })]));
});
