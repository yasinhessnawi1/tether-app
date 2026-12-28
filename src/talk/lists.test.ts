import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { ranThere, asksOf, skillsOf, staysFor, asText, atOnce, changes, commandsOf, files, findSaid, gaveOf, isForeign, isLong, mayWalk, mention, modeName, nearest, nowOf, ownWay, findOffers, pick, pluginsOf, rulesOf, saidOf, saysOf, serversOf, settingsOf, signs, tasksOf, tokens, useOf, wordAt, wordsOf } from "./lists";
import type { Row } from "./pure";

const RLO = String.fromCodePoint(0x202e);

describe("commands", () => {
  const all = commandsOf([
    { name: "compact", description: "Make  room", source: "builtin" },
    { name: "model", description: "Pick", source: "builtin" },
    { name: "resume", description: "Go on", source: "builtin" },
    { name: "secret-thing", description: "Not for people", source: "builtin" },
    { name: "team:review", description: "Look at it", source: "plugin" },
    { name: "two words", source: "user" }, { name: "line\nmore", source: "user" }, { name: "hid" + RLO + "den", source: "user" }, { name: 3 }, null,
  ]);
  it("shows what the person can use, and what a press does", () => {
    expect(all.map((c) => [c.name, c.way, c.own])).toEqual([["/compact", "runs", true], ["/model", "here", true], ["/resume", "terminal", true], ["/team:review", "runs", false]]);
    expect(all[0].about).toBe("Make room");
  });
  it("knows its own list without one from Claude", () => {
    const own = commandsOf(null);
    expect(own.length).toBeGreaterThan(50);
    expect(own.every((c) => c.own && c.name.startsWith("/"))).toBe(true);
  });
  it("finds the closest first, and in the middle of a text only what is for Claude", () => {
    expect(pick(all, "", true)).toHaveLength(4);
    expect(pick(all, "rev", true)[0].name).toBe("/team:review");
    expect(pick(all, "", false).map((c) => c.name)).toEqual(["/team:review"]);
    expect(pick(all, "zzz", true)).toEqual([]);
  });
  it("opens here what stands alone, and gives the rest to Claude", () => {
    expect(ownWay("/model")).toBe("model");
    expect(ownWay(" /context ")).toBe("usage");
    expect(ownWay("/model opus")).toBeNull();
    expect(ownWay("/compact")).toBeNull();
    expect(ownWay("Hello")).toBeNull();
    // Its question goes along to the page's own sheet.
    expect([ownWay("/btw"), ownWay("/btw what was it?\nAnd why?")]).toEqual(["beside", "beside"]);
    expect([wordsOf("/btw  what was it?\nAnd why? "), wordsOf("/btw"), wordsOf("no command")]).toEqual(["what was it?\nAnd why?", "", ""]);
    expect(ownWay("/team:review")).toBeNull();
  });
  it("says which one is none of Claude's own, and which runs while it works", () => {
    expect([isForeign("/team:review 3", all), isForeign("/compact", all), isForeign("/nobody", all), isForeign("Hi", all)]).toEqual([true, false, false, false]);
    expect([atOnce("/model opus"), atOnce("/model"), atOnce("/compact"), atOnce("Hi")]).toEqual([true, false, false, false]);
  });
});

describe("the word at the mark", () => {
  it("calls for a menu only where a name can stand", () => {
    expect(wordAt("/mo", 3)).toEqual({ sign: "/", from: 0, to: 3, word: "mo", first: true });
    expect(wordAt("use /re now", 7)).toEqual({ sign: "/", from: 4, to: 7, word: "re", first: false });
    expect(wordAt("see @src/ta", 11)).toEqual({ sign: "@", from: 4, to: 11, word: "src/ta", first: false });
    expect(wordAt('see @"my fo', 11)).toMatchObject({ sign: "@", word: "my fo" });
    for (const [t, at] of [["a/b", 3], ["me@home", 7], ["/usr/bin", 8], ["/model opus", 11], ["", 0]] as const) expect(wordAt(t, at), t).toBeNull();
  });
  it("offers what lies in the folder", () => {
    const there = [{ name: "notes.md", isDir: false }, { name: "nested", isDir: true }, { name: ".git", isDir: true }, { name: "my notes", isDir: false }, { name: "a" + RLO, isDir: false }, { name: "n\nnow", isDir: false }, { name: 'n" and', isDir: true }];
    expect(files(there, "d" + RLO + "/n")).toEqual([]);
    expect(files(there, "docs/n").map((f) => f.path)).toEqual(["docs/nested/", "docs/notes.md", "docs/my notes"]);
    expect(files(there, "").map((f) => f.name)).toEqual(["nested", "my notes", "notes.md"]);
    expect(files(there, ".g").map((f) => f.name)).toEqual([".git"]);
    expect(files(there, "n").map(mention)).toEqual(["@nested/", "@notes.md ", '@"my notes" ']);
  });
});

describe("settings", () => {
  const [verbose, theme, mode, note, locked, list] = settingsOf([
    { key: "verbose", label: "Verbose", kind: "boolean", value: false },
    { key: "theme", label: "Theme", kind: "choice", value: "dark", options: ["dark", "light mode", "light"] },
    { key: "permissionMode", label: "Default mode", kind: "choice", value: "default", options: ["default", "bypassPermissions"] },
    { key: "language", label: "Language", kind: "text", value: "" },
    { key: "editor", label: "Editor", kind: "boolean", value: true, locked: true },
    { key: "tips", label: "Many", kind: "choice", value: ["a", "b"], options: ["a"] },
  ]);
  it("writes a change as one line, or not at all", () => {
    expect(changes(verbose, true)).toBe("/config verbose=true");
    expect(changes(theme, "light")).toBe("/config theme=light");
    for (const bad of ["light mode", "blue", ""]) expect(changes(theme, bad), bad).toBeNull();
    expect(changes(note, "me")).toBe("/config language=me");
    for (const bad of ["a b", "a\n/exit", "a=b", "\u001b[A", "", "'x'"]) expect(changes(note, bad), bad).toBeNull();
  });
  it("leaves what decides about rights to the terminal", () => {
    expect([mode.fixed, list.fixed]).toEqual(["Change it in the terminal", "Change it in the terminal"]);
    expect(locked.fixed).toMatch(/^Set by/);
    for (const key of ["apiKey", "dialogExpiry", "askUserQuestionTimeout", "autoContinueAtUsageLimit", "useAutoModeDuringPlan", "chrome", "autoConnectIde", "workflows", "of-tomorrow", "x=y"])
      expect(settingsOf([{ key, label: "A setting", kind: "boolean", value: true }])[0].fixed, key).toBe("Change it in the terminal");
    expect([changes(mode, "bypassPermissions"), changes(locked, false)]).toEqual([null, null]);
  });
});

describe("what Claude says of itself", () => {
  it("is taken as it is, and nothing broken with it", () => {
    const n = nowOf({ mode: "plan", effort: "high", context: { tokens: 5000, window: 200000, percent: 2.5 }, limits: [{ kind: "five_hour", percent: 12, resets: "2030-01-01T00:00:00Z" }, { kind: "seven_day", percent: 40 }, { kind: "x" }] });
    expect([n.mode, n.effort, n.tokens, nearest(n.limits)?.name]).toEqual(["plan", "high", 5000, "7 days"]);
    for (const bad of [null, 3, "x", { context: 3, limits: {} }, []]) expect(nowOf(bad)).toMatchObject({ mode: null, tokens: null, limits: [] });
    expect(nowOf({ mode: "manual" }).mode).toBe("default");
    expect([modeName("bypassPermissions"), modeName("new" + RLO)]).toEqual(["Asks nothing", "new<U+202E>"]);
    expect([tokens(900), tokens(48213), tokens(1e6), tokens(1.25e6)]).toEqual(["900", "48k", "1M", "1.3M"]);
  });
  it("has the parts of its memory", () => {
    const u = useOf({ parts: [{ name: "Messages", tokens: 4 }, { name: "" }], files: [{ path: "/w/CLAUDE.md", type: "Project", tokens: 1 }, {}], cost: { usd: 1.5, unknown: true } });
    expect([u.parts.length, u.files.length, u.usd, u.unknown]).toEqual([1, 1, 1.5, true]);
  });
  it("offers for a server only what can be typed for it", () => {
    const all = serversOf([{ name: "maps", scope: "user", state: "connected" }, { name: "off", state: "disabled" }, { name: "two words", state: "failed" }, { name: "door", state: "needs-auth" }, { state: "failed" }]);
    expect(all.map((s) => [s.name, s.says, s.acts.map(([a]) => a), s.signIn])).toEqual([["maps", "Connected", ["reconnect", "disable"], false], ["off", "Off", ["enable"], false], ["two words", "Failed", [], false], ["door", "Needs a sign-in", ["reconnect", "disable"], true]]);
  });
  it("groups the rules, the strict ones first", () => {
    const r = rulesOf({ rules: [{ behavior: "allow", rule: "Bash(ls)", source: "userSettings" }, { behavior: "deny", rule: "Read(.env)", source: "x" }, { behavior: "allow" }], folders: [{ path: "/w" }], more: true });
    expect(r.groups.map((g) => [g.says, g.rules.length])).toEqual([["Never", 1], ["Without a question", 1]]);
    expect([r.groups[1].rules[0].source, r.folders.length, r.more]).toEqual(["your settings", 1, true]);
  });
  it("finds what was said before by all of the words", () => {
    const all = saidOf([{ text: "Oil the gate", at: 5, folder: "/w" }, { text: "Paint the gate" }, { text: " " }, { at: 3 }]);
    expect(all).toHaveLength(2);
    expect(findSaid(all, "gate oil").map((s) => s.text)).toEqual(["Oil the gate"]);
  });
});

it("writes the conversation as text", () => {
  const rows = [{ kind: "person", text: "Hi" }, { kind: "thinking", text: "hm" }, { kind: "claude", text: "Hello" }, { kind: "tool", name: "Bash", text: "ls\nmore" }, { kind: "result", text: "a" }, { kind: "claude", text: "Done" }, { kind: "command", text: "/compact" }, { kind: "person", pictures: 1 }];
  expect(asText(rows)).toBe("## You\n\nHi\n\n## Claude\n\nHello\n\n- Bash: ls\n\nDone\n\n```\n/compact\n```\n\n## You\n\n(a picture)\n");
});

it("folds only a long paste", () => {
  expect([isLong("a\n".repeat(30)), isLong("a".repeat(2001)), isLong("a\nb")]).toEqual([true, true, false]);
});

describe("plugins", () => {
  const { installed, offered } = pluginsOf({
    installed: [
      { id: "zebra@shop", version: "1.0.0", scope: "user", on: true, errors: [], notes: [] },
      { id: "heron" + RLO + "@shop", version: "2", scope: "project", on: false, errors: ["Is\nbroken", 4] },
      { id: "own@skills-dir", scope: "user", on: true }, { id: "sent@synced", scope: "synced", on: true, required: true },
      { id: "here@inline", scope: "session", on: true }, { id: "all@firm", scope: "managed", on: true }, { id: 4 }, null,
    ],
    offered: [{ id: "a@shop", about: "Counts herons", count: 3 }, { id: "b@shop", about: "Waters", count: 90 }, {}],
  });
  it("shows those with a fault first, and changes only what can be changed from here", () => {
    expect(installed.map((p) => [p.name, p.from, p.on, p.can, p.updates])).toEqual([
      ["heron<U+202E>", "shop", false, true, true], ["all", "firm", true, false, true], ["here", "inline", true, false, false],
      ["own", "skills-dir", true, true, false], ["sent", "synced", true, false, false], ["zebra", "shop", true, true, true],
    ]);
    expect(installed[0].errors).toEqual(["Is broken"]);
    expect(pluginsOf("odd")).toEqual({ installed: [], offered: [] });
  });
  it("offers the ones that most people have first, and finds them by a word", () => {
    expect(offered.map((o) => o.name)).toEqual(["b", "a"]);
    expect(findOffers(offered, "SHOP heron").map((o) => o.id)).toEqual(["a@shop"]);
    const [all] = pluginsOf({ offered: [{ id: "c@shop", source: "./c" }], markets: { shop: "github x/shop" } }).offered;
    expect([all.source, all.market, offered[0].source, offered[0].market]).toEqual(["./c", "github x/shop", "", ""]);
    expect(pluginsOf({ offered: [{ id: "c@shop", source: "./c\u{E0100}" }] }).offered[0].source).toBe("");
    expect([ownWay("/plugin"), ownWay("/plugin list")]).toEqual(["plugins", null]);
  });
});

describe("what the person ran in the terminal", () => {
  it("is the name of a command of Claude Code, and nothing else", () => {
    const rows = [{ kind: "command", name: "/model", at: 5 }, { kind: "person", text: "/resume", at: 20 }, { kind: "command", name: "/resume", text: "a word", at: 30 }] as Row[];
    expect([ranThere(rows, 10), ranThere(rows, 0), ranThere(rows, 40)]).toEqual(["/resume", "/model", null]);
    expect(ranThere([{ kind: "command", name: "/secret-plan", at: 5 }] as Row[], 0)).toBe("another command");
  });
});

describe("what stays in the terminal", () => {
  it("says why, an alias as the one it stands for", () => {
    expect([ownWay("/login"), ownWay("/login now"), ownWay("/undo"), ownWay("/rewind"), ownWay("/diff")]).toEqual(["stay", null, "back", "back", "stay"]);
    expect(staysFor("/login")).toMatch(/account/);
    expect(staysFor("/tags")).toMatch(/only in its terminal/);
  });
  it("lists what was added", () => {
    expect(skillsOf([{ name: "b", source: "user", description: "Two\nlines" }, { name: "a", source: "plugin" }, { name: "help", source: "builtin" }, { name: "x" + RLO, source: "user" }, {}])).toEqual([
      { name: "/a", about: "", from: "a plugin" }, { name: "/b", about: "Two lines", from: "yours or the project's" },
    ]);
  });
});

describe("a command that a plugin wants to run", () => {
  const all = { command: "make it\n\tnow", more: [["plugin", "a@b"]], mark: "ab" };
  it("is read as it is", () => {
    expect(asksOf(all)).toEqual(all);
    expect(asksOf({ ...all, command: "x".repeat(4000) })?.command).toHaveLength(4000);
    expect(signs(all.command)).toBe("make it\u23CE\n\u21E5\tnow");
  });
  it("gets no yes when a part of it is missing or hidden", () => {
    for (const command of [undefined, null, 4, "", " ", "a" + RLO, "a\u{E0100}b", "a\rb"]) expect(asksOf({ ...all, command })).toBeNull();
    for (const bad of [{ mark: "" }, { mark: 1 }, { more: undefined }, { more: [["url", "a\u200Bb"]] }, { more: [["url"]] }]) expect(asksOf({ ...all, ...bad })).toBeNull();
    expect(asksOf(null)).toBeNull();
  });
});

describe("what runs beside a session", () => {
  it("names each, and says how it stands", () => {
    const { tasks, can } = tasksOf({ can: true, items: [
      { id: "b1", what: "command", name: "", command: "npm run dev", at: 0, runs: true, how: "", inside: false, reads: true },
      { id: "a1", what: "agent", name: "Looks", at: 1000, runs: true, how: "", inside: true, reads: true, model: "haiku", tokens: 12400, does: "Counts\nherons" },
      { id: "w1", what: "workflow", name: "Two", at: 1000, runs: true, how: "", waits: true, done: [1, 3] },
      { id: "m1", what: "watcher", name: "Watches", at: 1000, runs: false, how: "killed" },
      { id: "x1", what: "toString", name: "", runs: false, how: "" },
      { name: "without an id" }, 4,
    ] });
    expect(can).toBe(true);
    expect(tasks.map((t) => t.name)).toEqual(["npm run dev", "Looks", "Two", "Watches", "Work"]);
    expect([tasks[1].does, tasks[2].done, tasks[1].done]).toEqual(["Counts herons", [1, 3], null]);
    expect(tasks.map((t) => saysOf(t, 1000 + 65 * 60000))).toEqual(["Command · runs", "Agent · runs for 1 h 5 min · a part of this answer · haiku · 12k tokens", "Workflow · waits for 1 h 5 min · 1 of 3 agents done", "Watcher · stopped", "Work · ended"]);
    expect(tasksOf(null)).toEqual({ tasks: [], can: false });
  });

  it("takes what one has given only as text, rows or agents", () => {
    expect(gaveOf({ text: "a\n", cut: true })).toEqual({ text: "a", rows: null, agents: null, cut: true });
    expect(gaveOf({ rows: [{ id: "1", kind: "claude", text: "Hi" }, { id: "2", kind: "claude", text: 5 }, { kind: "claude" }] }).rows).toHaveLength(1);
    expect(gaveOf({ agents: [{ id: "a", name: "" }, { name: "b" }] }).agents).toEqual([{ id: "a", name: "Agent" }]);
    expect(gaveOf("odd")).toEqual({ text: "", rows: null, agents: null, cut: false });
  });

  it("has a panel for /tasks and /bashes", () => {
    expect([ownWay("/tasks"), ownWay("/bashes")]).toEqual(["work", "work"]);
  });
});

it("going through what was said before never takes the place of what was written", () => {
  const past = [{ text: "newest", at: 2, folder: "/w" }, { text: "hid\u202Eden", at: 1, folder: "/w" }];
  expect([mayWalk("", past, -1), mayWalk("newest", past, 0), mayWalk("hid<U+202E>den", past, 1)]).toEqual([true, true, true]);
  // Written while the list was fetched, and added to one that was shown.
  expect([mayWalk("ne", past, -1), mayWalk("newest and more", past, 0), mayWalk("newest", past, 1)]).toEqual([false, false, false]);
  expect(readFileSync("src/talk/box.ts", "utf8")).toMatch(/await this\.hands\.history\(\)[^\n]*\n[^\n]*\n\s*if \(!this\.el\.isConnected \|\| !mayWalk\(/);
});
