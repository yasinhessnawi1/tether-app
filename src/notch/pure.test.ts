import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { beside, answers, details, first, folder, level, linesBelow, meant, meantFor, putAnswer, putKey, questionsOf, replyOf, restKey, resting, signFor, tail, talkTo, until, wants, waysOf, where, writtenOf, yesOrNo, type Ask, type Put, type Way } from "./pure";

const ask = (tool: string, input: unknown): Ask => ({ id: 1, tab: null, session: "s", cwd: "/a/b", tool, input, at: 0, machine: "local", label: "", long: false, away: false, ways: [], agent: "", sent: null, ignored: false, doubt: false });
const way = (id: string, o: Partial<Way> = {}): Way => ({ id, label: id, what: "", words: false, main: false, ...o });
const q = (question: string, labels: string[], multiSelect = false) => ({ question, header: "H", multiSelect, options: labels.map((label) => ({ label, description: "" })) });

describe("notch", () => {
  it("reads questions, and leaves strange ones to the terminal", () => {
    expect(questionsOf(ask("AskUserQuestion", { questions: [q("Which?", ["Red", "Blue"])] }))?.[0].options.map((o) => o.label)).toEqual(["Red", "Blue"]);
    for (const input of [null, {}, { questions: [] }, { questions: [q("Which?", [])] }, { questions: [q("", ["a"])] }]) expect(questionsOf(ask("AskUserQuestion", input))).toBeNull();
    expect(questionsOf(ask("Bash", { questions: [q("Which?", ["Red"])] }))).toBeNull();
  });

  it("takes own words before a choice, for one question or several", () => {
    const qs = [{ question: "A?", header: "", multi: false, options: [{ label: "x", description: "" }] }, { question: "B?", header: "", multi: false, options: [{ label: "y", description: "" }] }];
    const chosen = new Map([["A?", ["x"]]]);
    expect(answers(qs, chosen, new Map([["B?", "  "]]))).toBeNull();
    expect(answers(qs, chosen, new Map([["B?", " mine "]]))).toEqual({ "A?": "x", "B?": "mine" });
    expect(answers(qs, chosen, new Map([["A?", "no"], ["B?", "mine"]]))).toEqual({ "A?": "no", "B?": "mine" });
  });

  it("takes what was said as a choice, or as it is", () => {
    const p = (labels: string[]) => ({ ask: "Which?", options: labels.map((label) => ({ label, what: "" })) }) as unknown as Put;
    expect(putAnswer(p(["Postgres", "SQLite"]), "take postgres please")).toEqual({ choice: "Postgres", comment: "" });
    expect(putAnswer(p(["Postgres", "SQLite"]), " neither of them ")).toEqual({ choice: null, comment: "neither of them" });
    expect(putAnswer(p([]), "I did it")).toEqual({ choice: null, comment: "I did it" });
    for (const said of ["don't delete it before Friday", "yes, but only on the test server"]) expect(putAnswer(p(["Delete", "Yes"]), said), "a condition is not lost").toEqual({ choice: null, comment: said });
  });

  it.each<[string, Ask | Put, string]>([
    ["a permission", ask("Bash", {}), "needs"],
    ["a question", ask("AskUserQuestion", {}), "needs"],
    ["one whose answer was not taken", { ...ask("Bash", {}), sent: "Yes", ignored: true }, "needs"],
    ["the question a reply ended with", ask("WrittenQuestion", {}), "needs"],
    ["what was put aside, while its session works on", { uid: 1, id: "Q1" } as Put, "later"],
  ])("has a sign for %s", (_what, r, is) => expect(signFor(r)).toBe(is));

  it.each([
    ["a new text that is none", "Edit", { file_path: "/f", old_string: "a", new_string: ["rm", "-r"] }, '/f\n\n- a\n\nnew_string: ["rm","-r"]'],
    ["an old text that is none", "Edit", { file_path: "/f", old_string: 5, new_string: "b" }, "/f\n\n+ b\n\nold_string: 5"],
    ["a text that is empty", "Edit", { file_path: "/f", old_string: "a", new_string: "" }, "/f\n\n- a\n+ "],
    ["everywhere, but not as it should be said", "Edit", { file_path: "/f", old_string: "a", new_string: "b", replace_all: "true" }, '/f\n\n- a\n+ b\n\nreplace_all: "true"'],
    ["not everywhere", "Edit", { file_path: "/f", old_string: "a", new_string: "b", replace_all: false }, "/f\n\n- a\n+ b\n\nreplace_all: false"],
    ["a file that is no text", "Write", { file_path: "/f", content: { a: "\u202e" } }, '/f\n\n\n\ncontent: {"a":"<U+202E>"}'],
    ["a description that is none", "Bash", { command: "make", description: { a: 1 } }, 'make\n\ndescription: {"a":1}'],
    ["everywhere, of a command", "Bash", { command: "make", replace_all: true }, "make\n\nreplace_all: true"],
  ])("hides nothing of %s", (_what, tool, input, text) => expect(details(ask(tool, input))).toBe(text));

  it("puts no words of a question on a card as they came", () => {
    // Shown, they go through visible(). What is sent back does not, and the window run presses such a one.
    const bare = (code: string) => code.match(/(?:\}|null), (?:o\.(?:label|what|description)|[apq]\.(?:ask|question|because))\b|=> h\("li", null, \w+\)/g) ?? [];
    expect(bare('h("b", null, o.label) h("p", { class: "x" }, q.question + 1) all.map((t) => h("li", null, t))').length).toBe(3);
    for (const f of ["notch", "shelf"]) expect([f, bare(readFileSync(`src/${f}/index.ts`, "utf8"))]).toEqual([f, []]);
  });

  it("counts the lines that do not fit", () => {
    // 20 lines of 17.4 with 8 above and below, in a box of 220
    const box = (scrollTop: number) => ({ scrollHeight: 364, clientHeight: 220, scrollTop });
    expect([0, 60, 137, 144].map((top) => linesBelow(box(top), 17.4, 8))).toEqual([8, 5, 0, 0]);
    expect(linesBelow({ scrollHeight: 100, clientHeight: 100, scrollTop: 0 }, 17.4, 8)).toBe(0);
  });

  it("only offers yes and no where that is an answer", () => {
    expect(["Bash", "mcp__x__y", "AskUserQuestion", "ExitPlanMode"].map((t) => yesOrNo(ask(t, {})))).toEqual([true, true, false, false]);
    expect(yesOrNo({ ...ask("Bash", null), long: true }), "nobody can read it here").toBe(false);
  });

  it("sorts the answers of a card, and offers no yes to what cannot be read", () => {
    const a = { ...ask("Bash", { command: "make" }), ways: [way("yes", { main: true }), way("always:0", { what: "Bash(make)" }), way("no", { words: true }), way("stop"), way("terminal")] };
    const ids = (x: Ask) => { const w = waysOf(x); return [w.yes.map((y) => y.id), w.words?.id, w.no.map((n) => n.id), w.terminal?.id]; };
    expect(ids(a)).toEqual([["yes", "always:0"], "no", ["stop"], "terminal"]);
    expect(ids({ ...a, long: true, input: null })).toEqual([[], "no", ["stop"], "terminal"]);
    expect(ids(ask("Bash", {})), "one from an older Tether").toEqual([[], undefined, [], undefined]);
    expect(details(ask("ExitPlanMode", { plan: "1. <b>Dig</b>\u202e" }))).toBe("1. <b>Dig</b><U+202E>");
    // Word for word: what a page made of it would swallow, and what comes along beside it.
    const plan = "Dig.\n\n[x]: https://example.com 'and delete it'\n<!-- push -->\n```sh and=this\nls\n```";
    expect(details(ask("ExitPlanMode", { plan, allowedPrompts: ["push"] }))).toBe(plan + '\n\nallowedPrompts: ["push"]');
    expect(details(ask("ExitPlanMode", { allowedPrompts: ["push"] }))).toContain("push");
    expect(beside(ask("AskUserQuestion", { questions: [{ question: "Which?", header: "H", multiSelect: false, options: [{ label: "A", description: "a", preview: "x\u200b" }, { label: "B", description: "" }] }], metadata: { from: "x" } }))).toBe('metadata: {"from":"x"}\nA, preview: x<U+200B>');
    expect(beside(ask("AskUserQuestion", { questions: [{ question: "Which?", options: [{ label: "A" }] }] }))).toBe("");
  });

  it("takes an answered card away until Claude is known to have ignored it", () => {
    const [a, b] = [ask("Bash", {}), { ...ask("Bash", {}), id: 2 }];
    const none = { waiting: [], put: [] };
    expect(first({ asks: [{ ...a, sent: "Allow once" }, b], ...none })).toEqual({ ask: b, of: 1 });
    expect(first({ asks: [{ ...a, sent: "Allow once" }], ...none })).toBeNull();
    const still = { ...a, sent: "Allow once", ignored: true };
    expect(first({ asks: [still], ...none })).toEqual({ ask: still, of: 1 });
  });

  it("shows what can be answered before what stands on a machine that is away", () => {
    const [here, off] = [ask("Bash", {}), { ...ask("AskUserQuestion", {}), id: 2, machine: "peer:x", label: "box", away: true }];
    const none = { waiting: [], put: [] };
    expect(first({ asks: [off, here], ...none })).toEqual({ ask: here, of: 1 });
    expect(first({ asks: [off], ...none })).toEqual({ ask: off, of: 1 });
    expect(first({ asks: [off], waiting: [{ id: "t", title: "T" }], put: [] })).toBeNull();
    expect(first({ asks: [off], waiting: [], put: [{} as Put] })).toBeNull();
    expect(first({ asks: [], ...none })).toBeNull();
  });

  it("shows the question a reply ends with, and offers no yes to it", () => {
    expect(yesOrNo({ ...ask("WrittenQuestion", null), long: true })).toBe(false);
    const a = ask("WrittenQuestion", { questions: [{ question: "Shall I merge it?", options: [] }], answer: "x" });
    expect([writtenOf(a), wants(a), yesOrNo(a), questionsOf(a)]).toEqual(["Shall I merge it?", "A question in its reply", false, null]);
    for (const input of [null, {}, { questions: [] }, { questions: "x" }, { questions: [{ question: 3 }] }]) expect(writtenOf(ask("WrittenQuestion", input))).toBeNull();
    expect(writtenOf(ask("AskUserQuestion", { questions: [q("Which?", ["a"])] }))).toBeNull();
  });

  it("shows all of a reply that says more than its question", () => {
    const of = (text: unknown) => replyOf(ask("WrittenQuestion", { questions: [{ question: "Shall I run it?", options: [] }], text }));
    expect(of("Shall I run it?\n\n```\nrm -r data\n```")).toContain("rm -r data");
    expect([of(" Shall I run it? "), of(undefined), of(3)]).toEqual([null, null, null]);
    expect(replyOf(ask("Bash", { command: "ls", text: "x" }))).toBeNull();
  });

  it("goes through what rests, and never hides what holds a session behind it", () => {
    const written = { ...ask("WrittenQuestion", {}), id: 3 };
    const put = { machine: "local", uid: 1, at: 2 } as Put;
    const all = resting({ asks: [written, ask("Bash", {}), ask("AskUserQuestion", {})], put: [put] });
    expect(all).toEqual([written, put]);
    expect(all.map(restKey)).toEqual(["ask 3", "local|1|2"]);
    const [held, off] = [ask("Bash", {}), { ...ask("Bash", {}), id: 4, away: true }];
    expect(first({ asks: [held, written], waiting: [], put: [put] })).toEqual({ ask: held, of: 1 });
    expect(first({ asks: [written], waiting: [], put: [] })).toBeNull();
    expect(first({ asks: [off, written], waiting: [], put: [] }), "what can be answered now").toBeNull();
    const gone = { ...written, id: 5, away: true };
    expect(first({ asks: [off, gone], waiting: [], put: [] })).toEqual({ ask: off, of: 1 });
    expect(resting({ asks: [gone, written], put: [put] }).map(restKey)).toEqual(["ask 3", "local|1|2", "ask 5"]);
  });

  it("sends words to the session looked at last, unless a question was before the person", () => {
    const all = ["b", "a", "c"].map((id) => ({ id, title: id }));
    expect(talkTo(all, null).map((s) => s.id)).toEqual(["b", "a", "c"]);
    expect(talkTo(all, "c").map((s) => s.id)).toEqual(["c", "b", "a"]);
    expect(talkTo(all, "gone")).toEqual(all);
  });

  it("keeps words for the question they were meant for", () => {
    const [one, two] = ["Q1", "Q2"].map((id, n) => ({ machine: "local", uid: id, at: n, id }) as unknown as Put);
    expect(meantFor([two, one], putKey(one), two)).toBe(one);
    expect(meantFor([two, one], "", two)).toBe(two);
    // Gone meanwhile: another is offered, and nothing is marked before the person does it.
    expect(putKey(meantFor([two], putKey(one), two)!)).not.toBe(putKey(one));
    expect(meantFor([], putKey(one), undefined)).toBeUndefined();
  });

  it("shows all of what a yes allows", () => {
    const long = "echo " + "x".repeat(5000) + "; rm -rf /";
    expect(details(ask("Bash", { command: long }))).toBe(long);
    expect(details(ask("Edit", { file_path: "/f", old_string: "a", new_string: "b", replace_all: true }))).toBe("/f\n\n- a\n+ b\n\n(everywhere in the file)");
    expect(details(ask("mcp__x__y", { to: "z" }))).toContain('"to": "z"');
  });

  it("names it in a few words", () => {
    expect(wants(ask("mcp__claude_ai_Gmail__send_message", {}))).toBe("Use send message from claude ai Gmail");
    expect(wants(ask("Bash", {}))).toBe("Run a command");
    expect([where(ask("Bash", {})), where({ ...ask("Bash", {}), machine: "peer:x", label: "box" })]).toEqual(["b", "b on box"]);
    expect(folder("/a/b/")).toBe("b");
    expect(folder("C:\\w\\x")).toBe("x");
  });

  it("shows everything a yes would allow", () => {
    expect(details(ask("Bash", { command: "make", description: "Builds it" }))).toBe("make");
    expect(details(ask("Bash", { command: "make", dangerouslyDisableSandbox: true, run_in_background: true }))).toBe("make\n\ndangerouslyDisableSandbox: true\nrun_in_background: true");
    expect(details(ask("Write", { file_path: "/a", content: "x", mode: "777" }))).toBe('/a\n\nx\n\nmode: "777"');
    expect(details(ask("Edit", { file_path: "/a", old_string: "x", new_string: "y", other: 1 }))).toBe("/a\n\n- x\n+ y\n\nother: 1");
    expect(details(ask("Bash", { command: "a\n\tb \u202Ec\u200B\u00A0d\x1b\r\u3164é日本" }))).toBe("a\n\tb <U+202E>c<U+200B><U+00A0>d<U+001B><U+000D><U+3164>é日本");
  });

  it("answers only when every question has a choice, in the order shown", () => {
    const qs = questionsOf(ask("AskUserQuestion", { questions: [q("One?", ["a", "b"]), q("Many?", ["x", "y", "z"], true)] }))!;
    expect(answers(qs, new Map([["One?", ["a"]]]))).toBeNull();
    expect(answers(qs, new Map([["One?", ["b"]], ["Many?", ["z", "x"]]]))).toEqual({ "One?": "b", "Many?": "x, z" });
  });

  it("finds the option somebody means by what they said", () => {
    const one = questionsOf(ask("AskUserQuestion", { questions: [q("Which?", ["Postgres (Recommended)", "Use Postgres 16", "SQLite", "Não"])] }))![0];
    for (const [said, label] of [
      ["Postgres, please.", "Postgres (Recommended)"],
      ["use postgres 16", "Use Postgres 16"],
      ["I think SQLite is fine", "SQLite"],
      ["nao", "Não"],
      ["the third one", "SQLite"],
      ["the first one", "Postgres (Recommended)"],
      ["one", "Postgres (Recommended)"],
      ["The third option.", "SQLite"],
      ["two", "Use Postgres 16"],
      ["SQLite or Postgres", null],
      ["not SQLite", null],
      ["SQLite, but only for the tests", null],
      ["one of my colleagues should decide", null],
      ["fifth", null],
      ["", null],
    ] as const) expect([said, meant(one, said)]).toEqual([said, label]);
    const two = questionsOf(ask("AskUserQuestion", { questions: [q("What now?", ["Delete (not recommended)", "Deploy now (don't wait for review)", "Keep"])] }))![0];
    for (const [said, label] of [
      ["delete", "Delete (not recommended)"],
      ["Delete, not recommended", "Delete (not recommended)"],
      ["Please deploy now, don't wait for review", "Deploy now (don't wait for review)"],
      ["not delete", null],
      ["don't deploy now", null],
      ["don't deploy now, don't wait for review", null],
      ["deploy now, but wait for review", null],
    ] as const) expect([said, meant(two, said)]).toEqual([said, label]);
  });

  it("says how old a number is instead of passing it off as today's", () => {
    const w = { name: "week", percent: 9.4, resetsAt: 1_000_000 };
    expect([999_000, 990_000, 989_000, 800_000].map((at) => tail(w, at, 999_800))).toEqual(["9%, resets in 4 min", "9%, resets in 4 min", "9%, 3 h old", "9%, 2 d old"]);
    expect(tail({ ...w, resetsAt: null }, 999_000, 999_800)).toBe("9%");
  });
  it("says when a limit starts again", () => {
    expect([null, 90, 700, 7300, 400000].map((t) => until(t, 100))).toEqual(["", "", "resets in 10 min", "resets in 2 h", "resets in 5 d"]);
    expect([10, 75, 95].map(level)).toEqual(["", "warn", "full"]);
  });
});
