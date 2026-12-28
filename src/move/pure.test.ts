import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { beforeLine, brokeLine, leftLine, onShelf, proposed, replacedLine, shelfLine } from "./pure";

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

test("files from before a move that may be another folder's are said to be", () => {
  expect(beforeLine({ path: "/w/shop before the move", files: 1 })).toBe("The file from before the last move: /w/shop before the move");
  const unsure = beforeLine({ path: "/w/shop before the move", files: 2, unsure: true });
  expect(unsure).toContain("The 2 files");
  expect(unsure).toContain("may be from another one");
});

test("questions that wait on the shelf are named before a move", () => {
  const q = (session: string | null, answered: boolean, heard: boolean, withdrawn: string | null = null) => ({
    by: { pid: 1, session, title: "", account: null, cwd: "" },
    answer: answered ? { choice: null, comment: "x", done: false, dropped: false, at: 1 } : null,
    withdrawn,
    heard,
  });
  const all = [q("me", false, false), q("me", true, false), q("me", true, true), q("me", false, false, "settled"), q("other", false, false), q(null, false, false)];
  expect(onShelf(all, "me")).toBe(2);
  expect(shelfLine(0, "this Mac")).toBe("");
  expect(shelfLine(1, "this Mac")).toContain("1 question of this session is");
  expect(shelfLine(2, "this Mac")).toContain("stay on this Mac");
});

test("what stayed behind is named", () => {
  expect(leftLine([])).toBe("");
  expect(leftLine([".env"])).toBe("Not moved, because git ignores it: .env.");
  expect(leftLine(["a", "b", "c", "d", "e", "f", "g"])).toContain("a, b, c, d, e and 2 more.");
  expect(leftLine([], true)).toBe("");
  expect(leftLine([".env", "node_modules/"], true)).toBe("Not moved, because it looks like a key, can be made again, leads out of the folder, or is in a .gitignore: .env, node_modules/.");
});

test("does not say that a move failed when that is not known", () => {
  const why = /NOT_KNOWN: &str = "([^"]+)"/.exec(readFileSync("src-tauri/src/moving.rs", "utf8"))![1];
  expect(brokeLine("Fix the build", "Desk", why)).toBe(`Moving "Fix the build" to Desk: ${why}`);
  // Nor beside it.
  expect(readFileSync("src/move/index.ts", "utf8")).not.toContain("was not moved");
});
