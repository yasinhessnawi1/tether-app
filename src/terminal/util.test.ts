import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { broke, FrontBefore, signInUrl, cleanTitle, resumeArgs, sameSpec, startsOwnSession, clipboardText, fileUriPath, keptMeta, parseStatus, readNote, runsNow, strayNote, writeNote, type TabNote } from "./util";

describe("cleanTitle", () => {
  it.each([
    ["✳ Fix the login bug", "Fix the login bug"],
    ["⠐ Fix the login bug", "Fix the login bug"],
    ["* Fix the login bug", "Fix the login bug"],
    ["Fix the login bug", "Fix the login bug"],
    ["~/dev/tether", "~/dev/tether"],
    ["user@host: ~/x", "user@host: ~/x"],
    ["/usr/bin/vim notes.md", "/usr/bin/vim notes.md"],
    ["  two   spaces\tand a tab ", "two spaces and a tab"],
    ["line\nbreak", "line break"],
    ["✳ Claude Code", ""],
    ["claude", ""],
    ["", ""],
    ["✳ ", ""],
    ["Åpne filen", "Åpne filen"],
    // As Windows calls a terminal whose program has said nothing yet.
    ["C:\\Users\\ada\\.local\\bin\\claude.exe", ""],
    ["Administrator: C:/Program Files/PowerShell/7/pwsh.exe", ""],
    ["Look at C:\\tools\\a.exe", "Look at C:\\tools\\a.exe"],
    ["C:\\Users\\ada\\garden", "C:\\Users\\ada\\garden"],
  ])("%j -> %j", (raw, want) => {
    expect(cleanTitle(raw)).toBe(want);
  });
  it("cuts a very long title", () => {
    expect(cleanTitle("x".repeat(500)).length).toBe(120);
  });
});

describe("startsOwnSession", () => {
  it.each([
    [undefined, true],
    [[], true],
    [["-n", "My topic"], true],
    [["--resume", "abc", "--fork-session"], true],
    [["--resume", "abc"], false],
    [["--resume=abc"], false],
    [["-r", "abc"], false],
    [["--continue"], false],
    [["-c"], false],
    [["--session-id", "abc"], false],
    [["auth", "login"], false],
    [["attach", "abc"], false],
  ] as [string[] | undefined, boolean][])("%j -> %j", (args, want) => {
    expect(startsOwnSession(args)).toBe(want);
  });
});

describe("resumeArgs", () => {
  it.each([
    [undefined, ["--resume", "ID"]],
    [[], ["--resume", "ID"]],
    [["-n", "My topic"], ["--resume", "ID", "-n", "My topic"]],
    [["--resume", "old", "--fork-session"], ["--resume", "ID"]],
    [["--resume=old", "--fork-session", "--model", "opus"], ["--resume", "ID", "--model", "opus"]],
    [["--fork-session", "-r", "old"], ["--resume", "ID"]],
    [["--name", "x", "--", "Build it"], ["--resume", "ID", "--name", "x"]],
    [["--teleport", "session_01X"], ["--resume", "ID"]],
  ] as [string[] | undefined, string[]][])("%j -> %j", (args, want) => {
    expect(resumeArgs(args, "ID")).toEqual(want);
  });
});

describe("broke", () => {
  it.each([
    [0, true, 9e5, false], [1, false, 9e5, true], [1, false, 5e3, false], [137, true, 9e5, true], [139, false, 9e5, true],
    [143, true, 9e5, false], [129, true, 9e5, false], [130, false, 9e5, false], [null, true, 9e5, true], [null, false, 9e5, false],
  ] as [number | null, boolean, number, boolean][])("%j worked %j after %j ms -> %j", (code, worked, ran, want) => {
    expect(broke(code, worked, ran)).toBe(want);
  });
});

describe("a session that comes back after a start", () => {
  const start = () => {
    const f = new FrontBefore("x");
    f.placed("a"); // the first one that was there again
    return f;
  };
  it("stands in front again when it did before, and nobody has gone anywhere", () => {
    expect(start().takes("b", "a", false)).toBe(false);
    expect(start().takes("x", "a", false)).toBe(true);
    expect(new FrontBefore("x").takes("x", null, false)).toBe(true);
  });
  it("leaves the person where they are", () => {
    const typed = start();
    typed.moved();
    expect(typed.takes("x", "a", false)).toBe(false);
    expect(start().takes("x", "b", false)).toBe(false);
    expect(start().takes("x", null, true)).toBe(false);
  });
  it("does not forget that the person went somewhere", () => {
    const f = start();
    expect(f.takes("c", "b", false)).toBe(false);
    f.placed("b");
    expect(f.takes("x", "b", false)).toBe(false);
  });
  it("takes the place of its own tab", () => {
    expect(start().takes("b", "b", false)).toBe(true);
  });
});

describe("sameSpec", () => {
  it("same account and arguments", () => {
    expect(sameSpec({ envConfigDir: "/a", args: ["--resume", "x"] }, { envConfigDir: "/a", args: ["--resume", "x"] })).toBe(true);
    expect(sameSpec({ envConfigDir: null }, { args: [] })).toBe(true);
  });
  it("another account", () => {
    expect(sameSpec({ envConfigDir: "/a", args: ["--resume", "x"] }, { envConfigDir: "/b", args: ["--resume", "x"] })).toBe(false);
    expect(sameSpec({ envConfigDir: null, args: [] }, { envConfigDir: "/b", args: [] })).toBe(false);
  });
  it("other arguments", () => {
    expect(sameSpec({ args: ["--resume", "x"] }, { args: ["--resume", "x", "--fork-session"] })).toBe(false);
    expect(sameSpec({ args: ["--resume", "x"] }, { args: ["--resume", "y"] })).toBe(false);
  });
});

const b64 = (t: string) => btoa(String.fromCharCode(...new TextEncoder().encode(t)));

describe("parseStatus", () => {
  it("reads the state and the message", () => {
    expect(parseStatus("state=idle:app=x")).toEqual({ state: "idle", msg: "" });
    expect(parseStatus("state=blocked:app=x:kind=permission:msg=" + b64("approve Bash: rør"))).toEqual({ state: "blocked", msg: "approve Bash: rør" });
  });
  it("does not trust the message", () => {
    expect(parseStatus("state=working:msg=" + b64("a\x1b[31mb\nc\u202ed"))?.msg).toBe("a [31mb c d");
    expect(parseStatus("state=working:app=claude-code:id=a3ad:title=TG9v")).toBeNull();
    expect(parseStatus("state=working:msg=%%%")).toEqual({ state: "working", msg: "" });
    expect(parseStatus("state=working:msg=" + b64("x".repeat(500)))?.msg).toHaveLength(201);
  });
  it.each(["", "?", "app=x", "state=", "state=toString", "state=idle:msg=" + "A".repeat(5000)])("is null for %j", (d) => {
    expect(parseStatus(d)).toBeNull();
  });
});

describe("clipboardText", () => {
  it("reads a write to the clipboard", () => {
    expect(clipboardText("c;" + b64("blåbær\n2"))).toBe("blåbær\n2");
    expect(clipboardText(";" + b64("x"))).toBe("x");
  });
  it.each(["c;?", "c;", "p;" + "eA==", "c;%%", "eA==", "c;" + "A".repeat(1_400_001)])("ignores %#", (d) => {
    expect(clipboardText(d)).toBeNull();
  });
});

describe("fileUriPath", () => {
  it("takes the path only", () => {
    expect(fileUriPath("file:///w/a%20b.md")).toBe("/w/a b.md");
    expect(fileUriPath("file://host/w/a.md#L3")).toBe("/w/a.md");
  });
  it.each(["https://x/y", "javascript:alert(1)", "file:relative", "file:///%zz"])("is null for %s", (u) => {
    expect(fileUriPath(u)).toBeNull();
  });
});

describe("tab notes", () => {
  const note: TabNote = {
    pane: "claude",
    key: "new:1:2",
    title: "Fiks blåbær",
    subtitle: "Main",
    spec: { machine: "local", kind: "claude", cwd: "/w", envConfigDir: null, args: ["--resume", "x"] },
    extra: { machine: "local", cwd: "/w", session: null, keepWorkspace: false },
  };
  it("come back as they were written", () => {
    expect(readNote(writeNote(note))).toEqual({ v: 1, ...note });
  });
  it("keep the tick that a session calls", () => {
    const back = (n: TabNote) => keptMeta(readNote(writeNote(n))!);
    expect(back({ ...note, calls: true })).toEqual({ key: note.key, title: note.title, subtitle: note.subtitle, calls: true });
    expect(back(note).calls).toBeUndefined();
  });
  it.each([
    "",
    "null",
    "{}",
    JSON.stringify({ ...note, v: 2 }),
    JSON.stringify({ v: 1, ...note, pane: "editor" }),
    JSON.stringify({ v: 1, ...note, pane: "shell" }),
    JSON.stringify({ v: 1, ...note, key: 3 }),
    JSON.stringify({ v: 1, ...note, spec: { machine: "local", kind: "claude" } }),
  ])("null for %s", (t) => expect(readNote(t)).toBeNull());
  it("that cannot be read still give the terminal a tab", () => {
    expect(strayNote("pty-1", "")).toEqual({ pane: "shell", key: "stray:pty-1", title: "From an earlier Tether", spec: { kind: "shell", machine: "local", cwd: "" } });
    expect(strayNote("pty-1", JSON.stringify({ v: 2, ...note }))).toMatchObject({ pane: "shell", title: note.title, spec: { kind: "shell", machine: "local", cwd: "/w" } });
    // Left on the screen of the device that opened it.
    const far = JSON.stringify({ v: 2, spec: { machine: "peer:x" } });
    expect([strayNote("pty-1", far), strayNote("far-1", far)?.spec.machine]).toEqual([null, "peer:x"]);
    expect(readFileSync("src/main.ts", "utf8")).toContain("const n = readNote(p.note) ?? strayNote(p.id, p.note);");
  });
});

describe("what runs in a terminal now", () => {
  const was = { machine: "peer:box", kind: "claude" as const, cwd: "/w", envConfigDir: "/a", args: ["--model", "opus"] };
  // the machine that runs it calls itself local
  const note = (envConfigDir: string | null, args = ["--resume", "x"]): TabNote => ({ pane: "claude", key: "k", title: "T", spec: { machine: "local", kind: "claude", cwd: "/w2", envConfigDir, args }, account: "Work" });
  it("is the same program after most replays", () => {
    expect(runsNow(was, note("/a"), false)).toBeNull();
    expect(runsNow({ ...was, envConfigDir: undefined }, note(null), false)).toBeNull();
    expect(runsNow(was, null, true)).toBeNull();
    expect(runsNow(was, { ...note("/b"), pane: "shell" }, true)).toBeNull();
  });
  it("has moved, also while this page did not look", () => {
    const spec = { machine: "peer:box", kind: "claude", cwd: "/w2", envConfigDir: "/b", args: ["--resume", "x"] };
    expect(runsNow(was, note("/b"), true)).toEqual({ spec, moved: true });
    expect(runsNow(was, note("/b"), false)).toEqual({ spec, moved: true });
  });
  it("goes on under its own account when the limit is over", () => {
    expect(runsNow(was, note("/a"), true)).toMatchObject({ moved: false, spec: { machine: "peer:box", envConfigDir: "/a", args: ["--resume", "x"] } });
  });
});

it("only Claude's own sign-in page opens by itself", () => {
  const ok = "https://claude.ai/oauth/authorize?code=true&login_hint=a%40example.com";
  expect(signInUrl(";" + ok)).toBe(ok);
  expect(signInUrl("id=1;https://platform.claude.com/oauth/authorize?x=1")).toBe("https://platform.claude.com/oauth/authorize?x=1");
  for (const bad of ["", "http://claude.ai/oauth/authorize", "https://claude.ai.example.com/oauth/authorize", "https://evil-claude.ai/oauth/authorize",
    "https://a@claude.ai/oauth/authorize", "https://claude.ai:8443/oauth/authorize", "https://claude.ai/settings", "javascript:alert(1)"]) {
    expect(signInUrl(";" + bad), bad).toBeNull();
  }
});
