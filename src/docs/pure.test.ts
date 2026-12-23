import { describe, expect, it, test } from "vitest";
import { artifactUrl, changedSince, mainCheckout, statusFile, upwards, behind, updateTask } from "./pure";

const f = (name: string, mtime = 0, isDir = false) => ({ name, path: "/p/.docs/" + name, isDir, mtime });

test("a worktree leads to its main checkout, a submodule does not", () => {
  expect(mainCheckout("gitdir: /h/dev/app/.git/worktrees/app-fix\n")).toBe("/h/dev/app");
  expect(mainCheckout("gitdir: ../.git/modules/lib\n")).toBeNull();
  expect(mainCheckout("")).toBeNull();
});

test("folders above are looked at up to the home folder", () => {
  expect(upwards("/h/me/dev/app/src/", "/h/me")).toEqual(["/h/me/dev/app/src", "/h/me/dev/app", "/h/me/dev"]);
  expect(upwards("/srv/app", "/h/me")).toEqual(["/srv/app"]);
  expect(upwards("/h/me", "/h/me")).toEqual(["/h/me"]);
});

test("the status page goes by the names in use", () => {
  expect(statusFile([f("README.md"), f("CONTINUATION.md"), f("STATE.md")])?.name).toBe("STATE.md");
  expect(statusFile([f("README.md"), f("CONTINUATION.md")])?.name).toBe("CONTINUATION.md");
  expect(statusFile([f("00_PROJECT_STATUS.md"), f("STATE.md", 0, true)])?.name).toBe("00_PROJECT_STATUS.md");
  expect(statusFile([f("notes.txt")])).toBeNull();
});

test("only a Claude artifact is a dashboard", () => {
  expect(artifactUrl("https://claude.ai/artifact/Abc123\n")).toBe("https://claude.ai/artifact/Abc123");
  for (const bad of ["", "x", "http://claude.ai/artifact/a", "https://claude.ai.example.com/artifact/a", "https://claude.ai/settings", "https://a@claude.ai/artifact/a", "https://claude.ai/artifact/a/../../logout"]) {
    expect(artifactUrl(bad), bad).toBeNull();
  }
});

test("what changed is newest first, without folders and hidden files", () => {
  const all = [f("a.md", 5), f("b.md", 9), f("old.md", 1), f("specs", 9, true), f(".DS_Store", 9)];
  expect(changedSince(all, 4).map((e) => e.name)).toEqual(["b.md", "a.md"]);
});

describe("behind", () => {
  const file = (name: string, mtime: number, isDir = false) => ({ name, path: "/p/" + name, isDir, mtime });
  const at = (o: Partial<Parameters<typeof behind>[0]> = {}) => behind({ files: [file("STATE.md", 1000)], specs: [], built: 2000, hash: "abc", online: "abc\n", ...o });

  it("is quiet while the page holds what the notes say", () => {
    expect(at()).toBeNull();
    expect(at({ files: [file("STATE.md", 6000)] })).toBeNull(); // written together
    expect(at({ files: [file("README.md", 99_000), file("docs.py", 99_000)] })).toBeNull();
    expect(at({ online: null, hash: "x" })).toBeNull();
  });

  it("says what is older", () => {
    expect(at({ files: [file("ROADMAP.md", 9000)] })).toBe("notes");
    expect(at({ specs: [file("a.md", 9000)], online: "x" })).toBe("notes");
    expect(at({ specs: [file("old.md", 9000, true)] })).toBeNull();
    expect(at({ online: "def" })).toBe("online");
  });

  it("is one line, so that nothing is sent by it", () => expect(updateTask("/w/.docs")).not.toContain("\n"));
});
