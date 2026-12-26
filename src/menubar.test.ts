import { expect, it } from "vitest";
import { Told, type MenuState } from "./menubar";

const line = (id: string, on: boolean | null, can = true): MenuState => ({ id, on, can });

it("the menu is told what is new, and once", () => {
  const t = new Told();
  const ids = (...now: MenuState[]) => t.news(now).map((s) => s.id);
  expect(ids(line("light", true), line("dark", false), line("find", null))).toEqual(["light", "dark", "find"]);
  expect(ids(line("light", true), line("dark", false), line("find", null))).toEqual([]);
  expect(ids(line("light", false), line("dark", true), line("find", null, false))).toEqual(["light", "dark", "find"]);
  // pressed again although it holds: the system took its tick away
  t.forget("dark");
  expect(ids(line("light", false), line("dark", true))).toEqual(["dark"]);
  t.forget();
  expect(ids(line("light", false), line("dark", true))).toEqual(["light", "dark"]);
});
