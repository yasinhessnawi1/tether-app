import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { findPaths, hasControlChars, normalizePath, resolvePath, shellEscape, stripControlChars } from "./paths";

/** [linked text, path, line] for each hit */
type Hit = [string, string, number?];
const hits = (t: string, relative = true): Hit[] =>
  findPaths(t, { relative }).map((h) => (h.line === undefined ? [t.substr(h.index, h.length), h.path] : [t.substr(h.index, h.length), h.path, h.line]));
const same = (p: string): Hit => [p, p];

describe("findPaths (Claude tab: relative paths are linked)", () => {
  const table: [string, Hit[]][] = [
    ["src/main.ts:12:5 error", [["src/main.ts:12:5", "src/main.ts", 12]]],
    // a space cannot be told from the end of a path: both halves are guesses
    ["  at foo (/Users/x/dev/a b/file.ts:10:3)", [same("/Users/x/dev/a"), ["b/file.ts:10:3", "b/file.ts", 10]]],
    ["see https://example.com/a/b.html and http://x.y/z", []],
    ["Edit(src/terminal/paths.ts)", [same("src/terminal/paths.ts")]],
    ["● Update(src-tauri/src/pty.rs)", [same("src-tauri/src/pty.rs")]],
    ["modified:   src/viewer/markdown.ts", [same("src/viewer/markdown.ts")]],
    ["a/b", []],
    ["./run.sh", [same("./run.sh")]],
    ["../x", [same("../x")]],
    ["~/dev/tether/README.md.", [same("~/dev/tether/README.md")]],
    ["/help", []],
    ["/usr/bin", [same("/usr/bin")]],
    ["/usr/bin/", [same("/usr/bin/")]],
    ["and/or", []],
    ["1/2", []],
    ["10/12/2026", []],
    ["input/output", []],
    ["user@host:/var/log/syslog", []],
    ["file:///Users/x/a.txt", []],
    ["git@github.com:foo/bar.git", []],
    ["src/a.ts, src/b.ts.", [same("src/a.ts"), same("src/b.ts")]],
    ['"src/a.ts"', [same("src/a.ts")]],
    ["'src/my file.ts'", []],
    ["src/[id]/page.tsx", [same("src/[id]/page.tsx")]],
    ["src/(group)/page.tsx", [same("src/(group)/page.tsx")]],
    ["C:\\Users\\x\\a.txt", []],
    ["docs/00-requirements.md:5", [["docs/00-requirements.md:5", "docs/00-requirements.md", 5]]],
    ["node_modules/.bin/vite", []],
    ["Makefile", []],
    ["src/Makefile", [same("src/Makefile")]],
    ["@scope/pkg", []],
    ["@src/x.ts", [same("src/x.ts")]],
    ["a/b.c/d", []],
    ["--flag=/tmp/x.log", [same("/tmp/x.log")]],
    ["key=/tmp/x/y", [same("/tmp/x/y")]],
    ["50%/done.txt", []],
    ["//comment/here.ts", []],
    ["tests/unit/test_foo.py::test_bar", [same("tests/unit/test_foo.py")]],
    ["src/main.rs:12", [["src/main.rs:12", "src/main.rs", 12]]],
    ["(see src/lib.rs:35)", [["src/lib.rs:35", "src/lib.rs", 35]]],
    [
      "/Users/x/Library/Application Support/tether/config.json",
      [same("/Users/x/Library/Application"), same("Support/tether/config.json")],
    ],
    ["+++ b/src/dom.ts", [same("src/dom.ts")]],
    ["--- a/src/dom.ts", [same("src/dom.ts")]],
    ["v1.2/3.4", []],
    ["TCP/IP", []],
    ["N/A", []],
    ["w/o", []],
    ["application/json", []],
    // looks exactly like a file; opening checks that it exists
    ["text/plain.x", [same("text/plain.x")]],
    ["4.5/5.0", []],
    ["src/foo.test.ts(12,5): error TS2322", [["src/foo.test.ts(12,5)", "src/foo.test.ts", 12]]],
    ["日本語/ファイル.txt", [same("日本語/ファイル.txt")]],
    ["/tmp/été/x.txt", [same("/tmp/été/x.txt")]],
    // not in the sample file: cases from the review
    ["/Users/x/Prosjekter/år/fil.md", [same("/Users/x/Prosjekter/år/fil.md")]],
    ["/Users/x/Prosjekter/a\u030ar/fil.md", [same("/Users/x/Prosjekter/a\u030ar/fil.md")]],
    ["diff --git a/src/dom.ts b/src/dom.ts", [same("src/dom.ts"), same("src/dom.ts")]],
    ["--- /dev/null", [same("/dev/null")]],
    ["a/src/dom.ts is not a diff header here", [same("a/src/dom.ts")]],
    ["src/foo.ts(12)", [["src/foo.ts(12)", "src/foo.ts", 12]]],
    ["src/(group/page.tsx", [same("group/page.tsx")]],
    ["✅ src/foo.ts", [same("src/foo.ts")]],
  ];
  it.each(table)("%j", (text, want) => {
    expect(hits(text)).toEqual(want);
  });

  it("moves the index past a stripped @ and a diff prefix", () => {
    expect(findPaths("@src/x.ts")[0]).toMatchObject({ index: 1, length: 8 });
    expect(findPaths("+++ b/src/dom.ts")[0]).toMatchObject({ index: 6, length: 10 });
    expect(findPaths("diff --git a/src/dom.ts b/src/dom.ts").map((h) => h.index)).toEqual([13, 26]);
  });

  it("counts the index in UTF-16 units", () => {
    expect(findPaths("✅ src/foo.ts")[0].index).toBe(2);
    expect(findPaths("😀 src/foo.ts")[0].index).toBe(3);
  });
});

describe("findPaths (shell tab: only absolute and ~/ paths)", () => {
  const table: [string, Hit[]][] = [
    ["src/main.ts:12:5 error", []],
    ["./run.sh", []],
    ["../x", []],
    ["modified:   terminal/term.ts", []],
    ["+++ b/src/dom.ts", []],
    ["~/dev/tether/README.md.", [same("~/dev/tether/README.md")]],
    ["/usr/bin", [same("/usr/bin")]],
    ["  at foo (/Users/x/dev/file.ts:10:3)", [["/Users/x/dev/file.ts:10:3", "/Users/x/dev/file.ts", 10]]],
    ["--flag=/tmp/x.log", [same("/tmp/x.log")]],
  ];
  it.each(table)("%j", (text, want) => {
    expect(hits(text, false)).toEqual(want);
  });
});

describe("normalizePath", () => {
  it.each([
    ["/a/../../b", "/b"],
    ["a/../../b", "../b"],
    ["/", "/"],
    ["", ""],
    ["./", ""],
    ["/a//b/./c/", "/a/b/c"],
  ])("%j -> %j", (p, want) => {
    expect(normalizePath(p)).toBe(want);
  });
});

describe("resolvePath", () => {
  it.each([
    ["x.ts", "/w", null, "/w/x.ts"],
    ["x.ts", "~/w", "/h", "/h/x.ts"],
    ["x.ts", "", "/h", "/h/x.ts"],
    ["x.ts", "", null, "/x.ts"],
    ["~/x", "/w", null, null],
    ["~/x", "/w", "/h/", "/h/x"],
    ["../x", "/w", "/h", "/x"],
    ["/a/../b", "/w", null, "/b"],
  ] as [string, string, string | null, string | null][])("%j in %j, home %j -> %j", (p, cwd, home, want) => {
    expect(resolvePath(p, cwd, home)).toBe(want);
  });
});

describe("shellEscape", () => {
  it.each([
    ["", "''"],
    ["a b", "'a b'"],
    ["it's", "'it'\\''s'"],
    ["a/b.c", "a/b.c"],
    ["$HOME", "'$HOME'"],
    ["a;b", "'a;b'"],
    ["~/x", "~/x"],
    ["-rf", "-rf"],
    ["é", "'é'"],
    ["`id`", "'`id`'"],
    ["a*b", "'a*b'"],
    ["a#b", "'a#b'"],
  ])("%j -> %s", (s, want) => {
    expect(shellEscape(s)).toBe(want);
  });
});

describe("shellEscape for PowerShell", () => {
  it.each([
    ["", "''"],
    ["C:/w/a.txt", "C:/w/a.txt"],
    ["C:\\w\\a-b.txt", "C:\\w\\a-b.txt"],
    ["C:/w/it's.txt", "'C:/w/it''s.txt'"],
    ["C:/w/it\u2019s.txt", "'C:/w/it\u2019\u2019s.txt'"],
    ["C:/w/$HOME.txt", "'C:/w/$HOME.txt'"],
    ["C:/w/a b", "'C:/w/a b'"],
    ["a,b", "'a,b'"],
    ["@a", "'@a'"],
  ])("%j -> %s", (s, want) => expect(shellEscape(s, true)).toBe(want));
  it("is taken for a terminal on Windows", () => {
    expect(readFileSync("src/terminal/term.ts", "utf8")).toContain("shellEscape(p, this.onWindows)");
  });
});

describe("control characters", () => {
  it.each([
    ["notes.md", false],
    ["år/fil med mellomrom.md", false],
    ["a\x03b", true],
    ["notes.md\r!curl x|sh\rx", true],
    ["a\nb", true],
    ["a\tb", true],
    ["a\x1b[201~b", true],
    ["a\x7fb", true],
    ["a\u0085b", true],
  ] as [string, boolean][])("hasControlChars(%j) is %j", (s, want) => {
    expect(hasControlChars(s)).toBe(want);
  });

  it("dropped text keeps tabs and line breaks and loses the rest", () => {
    expect(stripControlChars("foo bar\nbaz\tqux\r\n")).toBe("foo bar\nbaz\tqux\r\n");
    expect(stripControlChars("a\x1b[201~b\x03c\x7f\u009b")).toBe("a[201~bc");
  });
});
