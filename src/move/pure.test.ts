import { expect, test } from "vitest";
import { leftLine, proposed, replacedLine } from "./pure";

test("the same place below the other home folder", () => {
  expect(proposed("/Users/me/dev/shop", "/Users/me", "/home/me")).toBe("/home/me/dev/shop");
  expect(proposed("/Users/me/dev/shop", "/Users/me/", "C:\\Users\\Me")).toBe("C:/Users/Me/dev/shop");
  expect(proposed("/Users/metoo/shop", "/Users/me", "/home/me")).toBe("/home/me/shop");
  expect(proposed("/srv/shop/", "/Users/me", "/home/me")).toBe("/home/me/shop");
});

test("what was replaced is said", () => {
  expect(replacedLine(0)).toBe("");
  expect(replacedLine(1)).toContain("1 file there was replaced");
  expect(replacedLine(4)).toContain("4 files there were replaced");
});

test("what stayed behind is named", () => {
  expect(leftLine([])).toBe("");
  expect(leftLine([".env"])).toBe("Not moved, because git ignores it: .env.");
  expect(leftLine(["a", "b", "c", "d", "e", "f", "g"])).toContain("a, b, c, d, e and 2 more.");
  expect(leftLine([], true)).toBe("");
  expect(leftLine([".env", "node_modules/"], true)).toBe("Not moved, because it looks like a key, can be made again, leads out of the folder, or is in a .gitignore: .env, node_modules/.");
});
