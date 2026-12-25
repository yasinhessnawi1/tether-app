import { describe, expect, it } from "vitest";
import { capEntries, displayName, hasControlChars, mentionPath, pathsBelow, relativeTo, sortEntries, unlisted, workspaceKey } from "./paths";

describe("relativeTo", () => {
  const table: [string, string, string | null][] = [
    ["/a/b", "/a/b/c.txt", "c.txt"],
    ["/a/b", "/a/b/c/d.txt", "c/d.txt"],
    ["/a/b/", "/a/b/c.txt", "c.txt"],
    ["/a/b", "/a/b", "."],
    ["/a/b", "/a/bc/d.txt", null],
    ["/a/b", "/a", null],
    ["/a/b", "/x/y", null],
    ["/", "/etc/hosts", "etc/hosts"],
    ["", "/etc/hosts", null],
  ];
  for (const [root, p, want] of table) it(root + " <- " + p, () => expect(relativeTo(root, p)).toBe(want));
});

it("finds the folders that were opened while the tree was read", () => {
  type Node = Parameters<typeof unlisted>[0][number];
  const dir = (path: string, children: Node[] | null, o: Partial<Node> = {}): Node => ({ entry: { path, isDir: true }, children, loading: false, error: null, ...o });
  const tree = [
    dir("/a", [dir("/a/x", null), dir("/a/closed", null)]),
    dir("/empty", []),
    dir("/busy", null, { loading: true }),
    dir("/bad", null, { error: "not allowed" }),
    dir("/closed", [dir("/closed/open", null)]),
    { ...dir("/file", null), entry: { path: "/file", isDir: false } },
  ];
  const open = new Set(["/a", "/a/x", "/empty", "/busy", "/bad", "/closed/open", "/file"]);
  expect(unlisted(tree, open).map((n) => n.entry.path)).toEqual(["/a/x"]);
});

describe("hasControlChars and displayName", () => {
  it("accepts ordinary names, also with spaces and non-ASCII letters", () => {
    for (const n of ["notes.md", "a b.txt", "blåbær.md", "日本.txt", "a'b\"c"]) expect(hasControlChars(n)).toBe(false);
  });
  it("finds Enter, Ctrl+C, ESC, DEL and C1 controls", () => {
    for (const n of ["a\rb", "a\nb", "a\x03b", "a\x1bb", "a\x7fb", "a\x9bb", "\x00"]) expect(hasControlChars(n)).toBe(true);
  });
  it("shows control characters", () => {
    expect(displayName("notes.md\r!curl x|sh\rx")).toBe("notes.md�!curl x|sh�x");
    expect(displayName("plain.txt")).toBe("plain.txt");
  });
});

describe("mentionPath", () => {
  const file = (path: string, machine = "local") => ({ machine, path });
  it("is relative to the Claude tab's folder", () => {
    expect(mentionPath(file("/w/a/src/x.ts"), { machine: "local", cwd: "/w/a" })).toBe("src/x.ts");
  });
  it("is absolute outside that folder", () => {
    expect(mentionPath(file("/w/b/src/x.ts"), { machine: "local", cwd: "/w/a" })).toBe("/w/b/src/x.ts");
  });
  it("is absolute for the folder itself", () => {
    expect(mentionPath(file("/w/a"), { machine: "local", cwd: "/w/a" })).toBe("/w/a");
  });
  it("is absolute on another machine and without a tab", () => {
    expect(mentionPath(file("/w/a/x.ts", "vm"), { machine: "local", cwd: "/w/a" })).toBe("/w/a/x.ts");
    expect(mentionPath(file("/w/a/x.ts"), null)).toBe("/w/a/x.ts");
  });
});

describe("workspaceKey and pathsBelow", () => {
  it("separates machines", () => {
    expect(workspaceKey("local", "/w/a")).not.toBe(workspaceKey("vm", "/w/a"));
  });
  it("keeps only paths under the folder", () => {
    const all = ["/w/a", "/w/a/src", "/w/a/src/lib", "/w/ab", "/w/b"];
    expect([...pathsBelow(all, "/w/a")]).toEqual(["/w/a/src", "/w/a/src/lib"]);
  });
});

describe("sortEntries and capEntries", () => {
  it("puts folders first and sorts names without case, digits by value", () => {
    const list = [
      { name: "b.txt", isDir: false },
      { name: "src", isDir: true },
      { name: "A.txt", isDir: false },
      { name: "file10", isDir: false },
      { name: "file2", isDir: false },
      { name: "Docs", isDir: true },
    ];
    expect(sortEntries(list).map((e) => e.name)).toEqual(["Docs", "src", "A.txt", "b.txt", "file2", "file10"]);
  });
  it("puts .docs above every other folder, but not a file of that name", () => {
    const e = (name: string, isDir: boolean) => ({ name, isDir });
    expect(sortEntries([e(".claude", true), e("a", true), e(".docs", true)]).map((x) => x.name)).toEqual([".docs", ".claude", "a"]);
    expect(sortEntries([e(".docs", false), e("a", true)]).map((x) => x.name)).toEqual(["a", ".docs"]);
  });
  it("cuts at the limit and reports that more exist", () => {
    expect(capEntries([1, 2, 3], 3)).toEqual({ entries: [1, 2, 3], more: false });
    expect(capEntries([1, 2, 3, 4], 3)).toEqual({ entries: [1, 2, 3], more: true });
    expect(capEntries([], 3)).toEqual({ entries: [], more: false });
  });
});
