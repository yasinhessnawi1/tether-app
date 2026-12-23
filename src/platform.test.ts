import { expect, test } from "vitest";
import { basename, dirname, isAbsolute, joinPath, slashes } from "./dom";
import { mainCheckout, upwards } from "./docs/pure";
import { answerFile, projects } from "./idea/pure";
import { appKeys } from "./platform";
import { keyAction } from "./terminal/keys";
import { findPaths, resolvePath } from "./terminal/paths";
import { fileUriPath } from "./terminal/util";
import { fileUrlOf } from "./viewer/pure";
import { resolveRef } from "./viewer/ui";

const key = (k: string, mods = "") => ({
  type: "keydown", key: k, code: "Key" + k.toUpperCase(),
  altKey: mods.includes("alt"), ctrlKey: mods.includes("ctrl"), metaKey: mods.includes("meta"), shiftKey: mods.includes("shift"),
});

test("a Windows path is split and joined like any other", () => {
  const p = "C:/Users/a b/x.ts";
  expect([basename(p), dirname(p), dirname("C:/x"), dirname("C:/x/y")]).toEqual(["x.ts", "C:/Users/a b", "C:/", "C:/x"]);
  expect([joinPath("C:/x", "y"), joinPath("C:/x", "D:/y")]).toEqual(["C:/x/y", "D:/y"]);
  expect(["/a", "C:/", "C:", "a/b", "~/a"].map(isAbsolute)).toEqual([true, true, false, false, false]);
  expect([slashes("C:\\a\\b"), slashes("~\\a"), slashes("\\\\srv\\x"), slashes("/a\\b")]).toEqual(["C:/a/b", "~/a", "//srv/x", "/a\\b"]);
  expect([resolveRef("C:/x/y", "../z.md"), resolveRef("C:/x", "file:///D:/a%20b.md")]).toEqual(["C:/x/z.md", "D:/a b.md"]);
  expect([resolvePath("..\\a.ts".replace("\\", "/"), "C:/x/y", null), resolvePath("~/a", "", "C:/Users/me")]).toEqual(["C:/x/a.ts", "C:/Users/me/a"]);
  expect([fileUrlOf("C:/a b#c"), fileUrlOf("/a b")]).toEqual(["file:///C:/a%20b%23c", "file:///a%20b"]);
  expect([fileUriPath("file:///C:/a%20b"), fileUriPath("file:///a")]).toEqual(["C:/a b", "/a"]);
  expect(mainCheckout("gitdir: C:/dev/app/.git/worktrees/x\n")).toBe("C:/dev/app");
  expect(upwards("C:/Users/me/dev/app", "C:/Users/me")).toEqual(["C:/Users/me/dev/app", "C:/Users/me/dev"]);
});

test("paths in the output of Windows programs are links", () => {
  const at = (text: string) => findPaths(text, { windows: true }).map((h) => [text.slice(h.index, h.index + h.length), h.path, h.line]);
  expect(at("Read(C:\\Users\\me\\a.ts:12)")).toEqual([["C:\\Users\\me\\a.ts:12", "C:/Users/me/a.ts", 12]]);
  expect(at("wrote src\\main.ts.")).toEqual([["src\\main.ts", "src/main.ts", undefined]]);
  expect(at("see https://a.b/c.html and d:/x/y.md")).toEqual([["d:/x/y.md", "d:/x/y.md", undefined]]);
  expect(findPaths("a\\b.ts")).toEqual([]);
});

test("elsewhere than on a Mac the terminal keeps Ctrl and a letter", () => {
  const at = (k: string, mods: string, hasSelection = false) => keyAction(key(k, mods), { kind: "claude", hasSelection, mac: false }).do;
  expect([at("c", "ctrl"), at("c", "ctrl", true), at("C", "ctrl shift"), at("v", "ctrl"), at("V", "ctrl shift")]).toEqual(["pass", "copy", "swallow", "paste", "paste"]);
  expect([at("w", "ctrl"), at("b", "ctrl"), at("f", "ctrl"), at("F", "ctrl shift")]).toEqual(["pass", "pass", "pass", "find"]);
  // AltGr, which types @ and { on a Norwegian keyboard, comes as Ctrl and Alt
  expect(at("2", "ctrl alt")).toBe("pass");
  expect([appKeys(key("w", "ctrl"), false, false), appKeys(key("w", "ctrl shift"), false, false), appKeys(key("w", "ctrl shift alt"), false, false)]).toEqual([false, true, false]);
  expect([appKeys(key("w", "meta"), false, true), appKeys(key("w", "meta shift"), false, true), appKeys(key("n", "meta shift"), true, true)]).toEqual([true, false, true]);
});

test("the helper writes its answer to a folder that is there, and nowhere else", () => {
  expect(answerFile("t.json", "/Users/me")).toEqual({ path: "/private/tmp/t.json", rule: "Edit(//private/tmp/t.json)" });
  expect(answerFile("t.json", "C:/Users/me")).toEqual({ path: "C:/Users/me/AppData/Local/Temp/t.json", rule: "Edit(//c/Users/me/AppData/Local/Temp/t.json)" });
  const s = (cwd: string) => ({ machine: "local", cwd, updatedAt: 1, program: false, cwdMissing: false, sessionId: cwd, title: "" }) as never;
  expect(projects([s("C:/dev/a"), s("C:/Users/me/AppData/Local/Temp/x"), s("/private/tmp/y"), s("/dev/b")], "C:/Users/me")).toEqual(["C:/dev/a", "/dev/b"]);
});
