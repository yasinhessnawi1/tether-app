import { describe, expect, it, test } from "vitest";
import { artifactUrl, changedSince, mainCheckout, statusFile, upwards, behind, board, projectPage, setUpTask, setUpText, updateTask } from "./pure";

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
  const at = (o: Partial<Parameters<typeof behind>[0]> = {}) => behind({ files: [file("STATE.md", 1000)], specs: [], tool: true, built: 2000, hash: "abc", online: "abc\n", ...o });

  it("is quiet while the page holds what the notes say", () => {
    expect(at()).toBeNull();
    expect(at({ files: [file("STATE.md", 6000)] })).toBeNull(); // written together
    expect(at({ files: [file("docs.py", 99_000), file("extra.md", 99_000), file("CONTINUATION.md", 99_000)] })).toBeNull();
    expect(at({ online: null, hash: "x" })).toBeNull();
  });

  it("says what is older", () => {
    expect(at({ files: [file("README.md", 9000)] })).toBe("notes"); // the title and the goal
    expect(at({ files: [file("ROADMAP.md", 9000)] })).toBe("notes");
    expect(at({ files: [file("MAINTENANCE.md", 9000)] })).toBe("notes");
    expect(at({ specs: [file("a.md", 9000)], online: "x" })).toBe("notes");
    expect(at({ specs: [file("old.md", 9000, true)] })).toBeNull();
    expect(at({ online: "def" })).toBe("online");
  });

  it("goes by the names the Status button knows where there is no docs.py", () => {
    for (const name of ["CONTINUATION.md", "00_PROJECT_STATUS.md", "status.md", "STATE.md", "README.md"]) {
      expect(statusFile([file(name, 1)]), name).not.toBeNull();
      expect(at({ tool: false, online: null, files: [file(name, 9000)] }), name).toBe("notes");
    }
    expect(at({ tool: false, online: null, files: [file("ideas.md", 9000)] })).toBeNull();
  });
});

test("a project's page is known by its path", () => {
  expect(projectPage("/h/dev/app/.docs/dashboard/index.html")).toEqual({ root: "/h/dev/app", docs: "/h/dev/app/.docs" });
  expect(projectPage("C:/dev/app/.docs/dashboard/index.html")).toEqual({ root: "C:/dev/app", docs: "C:/dev/app/.docs" });
  for (const other of ["/h/app/index.html", "/h/app/dashboard/index.html", "/h/app/.docs/dashboard/other.html", "/h/app/.docs/dashboard/index.html/x", "/h/app/x.docs/dashboard/index.html", ""]) {
    expect(projectPage(other), other).toBeNull();
  }
});

test("the button stands for the project's own page first", () => {
  const at = (o: Partial<Parameters<typeof board>[0]>) => board({ dir: "/p/.docs", page: false, url: false, none: false, ...o });
  expect(at({ page: true, url: true })).toBe("page");
  expect(at({ page: true })).toBe("page");
  expect(at({ url: true })).toBe("online");
  expect(at({})).toBe("unbuilt");
  expect(at({ dir: "", none: true })).toBe("none");
  expect(at({ dir: "" })).toBeNull(); // a plain folder, or a machine that is away
});

test("the person is told what happens to notes that are there", () => {
  expect(setUpText(true)).toMatch(/written anew/);
  expect(setUpText(true)).toMatch(/archive/);
  expect(setUpText(false)).not.toMatch(/archive/);
  for (const t of [setUpText(true), setUpText(false)]) expect(t).toContain("CLAUDE.md");
});

describe("what is typed into a session", () => {
  const dir = "/w/.docs";
  const unpublished = [updateTask(dir, { tool: true, url: false }), updateTask(dir, { tool: false, url: false }), updateTask(dir, { tool: false, url: true }), setUpTask("/w", "/g/guide.md")];

  it("is one line, so that nothing is sent by it", () => {
    for (const t of [...unpublished, updateTask(dir, { tool: true, url: true })]) expect(t).not.toMatch(/[\r\n]/);
  });

  it("asks to publish only what is published already", () => {
    expect(updateTask(dir, { tool: true, url: true })).toContain("update the artifact named in dashboard/artifact-url.txt");
    for (const t of unpublished) expect(t).not.toMatch(/artifact|docs\.py published/);
    expect(unpublished[0]).toContain("Do not publish");
    expect(unpublished[3]).toContain("Do not publish");
  });

  it("names the tool only where it is there", () => {
    expect(updateTask(dir, { tool: false, url: false })).not.toContain("docs.py");
    expect(setUpTask("/w", "/g/guide.md")).toContain("/g/guide.md");
  });
});
