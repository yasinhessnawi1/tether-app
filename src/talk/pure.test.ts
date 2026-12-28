import { describe, expect, it } from "vitest";
import { above, blocks, changed, emptyText, found, fromTether, isAtEnd, givenTo, isAway, lasted, newKinds, pageNot, patchOf, since, stamp, stateWord, stepLine, summary, turnLine, unknowns, unsure, went, type Block, type Facts, type Row } from "./pure";
import { maker, wordsOf } from "./text";

const row = (id: string, kind: Row["kind"], more: Partial<Row> = {}): Row => ({ id, at: 0, kind, ...more });
const tool = (id: string, name: string, shape: string, input: Record<string, unknown> = {}): Row => row(id, "tool", { name, shape, call: "c" + id, more: input });
const result = (id: string, of: string, more: Partial<Row> = {}): Row => row(id, "result", { call: "c" + of, ...more });
const work = (b: Block) => b as Extract<Block, { kind: "work" }>;

it("knows the words that Tether put there by their beginning", () => {
  expect(["[From Tether, not typed by the person] Go on.", "[From Tether] The person said this.", "Go on.", "I read [From Tether] there."].map(fromTether)).toEqual(["Go on.", "The person said this.", null, null]);
});

describe("which tabs have a page", () => {
  it("every session, and the others say why not", () => {
    expect(pageNot({ machine: "local", args: ["--resume", "x"] })).toBeNull();
    expect(pageNot({ machine: "peer:ab" })).toBeNull();
    expect(pageNot({ machine: "box" })).toBe("not over ssh");
    expect(pageNot({ machine: "local", args: ["auth", "login"] })).toBe("");
    expect(pageNot(undefined)).toBe("");
  });

  it("is never blank without a word", () => {
    const f = (more: Partial<Facts>) => ({ state: "prompt", missing: null, ...more }) as Facts;
    expect(emptyText(f({ state: "answers", missing: "Its file is not there." }))).toEqual({ text: "Tether cannot find this conversation. Its file is not there.", terminal: true });
    expect(emptyText(f({}))?.text).toContain("Nothing was said");
    expect(emptyText(f({ state: "ended" }))?.terminal).toBe(true);
    // the first words are on their way
    expect(emptyText(f({ state: "answers" }))).toBeNull();
  });
});

describe("a line to a paired computer that broke", () => {
  const ids = (l: Row[]) => l.map((r) => r.id);
  const had = ["a", "b", "c"].map((id) => row(id, "person"));

  it("costs no row that was read before", () => {
    expect(ids(above(had, [row("b", "person"), row("d", "claude")]))).toEqual(["a"]);
    // so much was said meanwhile that something between them is missing
    expect(above(had, [row("x", "person")])).toEqual([]);
    expect(above([], had)).toEqual([]);
  });

  it("is told apart from what a machine says, and named", () => {
    expect(isAway({ away: "lost" })).toBe(true);
    expect(isAway({ rows: [] } as never)).toBe(false);
    expect(stateWord({ state: "answers", away: true } as Facts, 0).text).toBe("No line");
  });
});

describe("blocks", () => {
  const talk = [
    row("p", "person", { text: "Go" }),
    row("t", "thinking", { text: "Hm" }),
    tool("1", "Read", "file", { file_path: "/a" }),
    tool("2", "Read", "file", { file_path: "/b" }),
    result("r2", "2"),
    result("r1", "1"),
    row("c", "claude", { text: "I change it" }),
    tool("3", "Edit", "change", { file_path: "/a" }),
    result("r3", "3", { more: { structuredPatch: [{ newStart: 4, lines: [" x", "-a", "+b", "+c"] }] } }),
    tool("4", "Bash", "command", { command: "make" }),
    row("e", "turn", { more: { ms: 125_000 } }),
  ];

  it("fold the work between two texts, and join results to their tools", () => {
    const all = blocks(talk);
    expect(all.map((b) => [b.kind, b.id])).toEqual([["said", "p"], ["work", "t"], ["text", "c"], ["work", "3"], ["turn", "e"]]);
    expect(work(all[1]).steps.map((s) => s.result?.id)).toEqual([undefined, "r1", "r2"]);
    expect(summary(work(all[1]))).toBe("Read 2 files");
    expect(summary(work(all[3]))).toBe("Ran 1 command, changed 1 file · +2 −1");
    expect(turnLine({ id: "e", at: 0, kind: "turn", more: { ms: 125_000, agents: 2 } }, "16:20")).toBe("Worked for 2 min · done 16:20 · 2 agents still at work then");
    expect(blocks([row("e", "turn", { more: { ms: null } })])).toEqual([]);
  });

  it("are drawn anew only when something has come to them", () => {
    const before = blocks(talk.slice(0, 5)).map(stamp);
    const after = blocks(talk).map(stamp);
    expect([after[0] === before[0], after[1] === before[1]]).toEqual([true, false]);
    expect(blocks([...talk, row("p2", "person")]).map(stamp).slice(0, 5)).toEqual(after);
  });

  it("put what a command printed under it", () => {
    const all = blocks([row("a", "command", { name: "/effort", text: "high" }), row("b", "output", { text: "Set" }), row("c", "shell", { text: "ls" }), row("d", "output", { text: "x" }), row("e", "output", { text: "y" })]);
    expect(all.map((b) => [b.kind, b.kind === "work" ? 0 : b.out?.length])).toEqual([["ran", 1], ["ran", 2]]);
  });

  it("keep what stands alone", () => {
    expect(blocks([result("r", "gone"), row("o", "output"), row("u", "unknown", { name: "x" })]).map((b) => b.kind)).toEqual(["work", "note", "unknown"]);
    const compact = blocks([row("a", "compact", { name: "boundary" }), row("b", "compact", { name: "summary", text: "all" })]);
    expect([compact.length, compact[0].kind === "compact" && compact[0].out?.length]).toEqual([1, 1]);
  });

  it("have a drawing for every kind", () => {
    const kinds: Row["kind"][] = ["person", "claude", "thinking", "tool", "result", "shell", "command", "output", "notice", "compact", "unknown"];
    for (const k of kinds) expect(blocks([row("x", k)]).map((b) => !!b.kind)).toEqual([true]);
    expect(blocks([row("x", "turn")])).toEqual([]);
  });
});

describe("work in one line", () => {
  const of = (...steps: Row[]) => summary(work(blocks(steps)[0]));
  it("says what was done", () => {
    expect(of(row("t", "thinking"))).toBe("Thought");
    expect(of(tool("1", "TodoWrite", "list"))).toBe("1 step");
    expect(of(tool("1", "Bash", "command"), tool("2", "mcp__a__b", "general"), tool("3", "WebFetch", "web"), tool("4", "Agent", "agent"))).toBe("Ran 1 command, looked once on the web, gave work to 1 agent, 1 other step");
    expect(of(tool("1", "Bash", "command"), result("r", "1", { failed: true }))).toBe("Ran 1 command · 1 failed");
  });
  it("counts a new file whole, and a refused change not at all", () => {
    const write = tool("1", "Write", "change", { file_path: "/n", content: "a\nb\n" });
    expect(changed({ row: write, result: result("r", "1", { more: { structuredPatch: [] } }) })).toEqual({ file: "/n", plus: 2, minus: 0 });
    expect(changed({ row: write, result: result("r", "1", { failed: true }) })).toBeNull();
    expect(changed({ row: write, result: null })).toBeNull();
  });
  it("takes odd shapes", () => {
    expect(patchOf(result("r", "1", { more: { structuredPatch: [null, { lines: "x" }, { lines: ["+a", 3] }] } })).map((p) => p.lines)).toEqual([[], [], ["+a"]]);
    expect(stepLine(row("t", "tool", { name: "Read", more: null }))).toEqual({ what: "Read", with: "" });
    expect(stepLine(tool("1", "constructor", "general", { a: "b" }))).toEqual({ what: "constructor", with: "b" });
    expect(stepLine(tool("1", "mcp__my_files__read_one", "general", { path: "x\ny" }))).toEqual({ what: "my files", with: "read one x y" });
    expect(stepLine(tool("1", "PowerShell", "command", { command: "dir" }))).toEqual({ what: "Ran", with: "dir" });
  });
  it("tells time in words", () => {
    expect([400, 59_000, 61_000, 3_600_000, 5_400_000].map(lasted)).toEqual(["0 s", "59 s", "1 min", "1 h", "1 h 30 min"]);
  });
});

describe("since you looked", () => {
  const all = blocks([row("p", "person"), row("a", "claude"), tool("1", "Edit", "change", { file_path: "/a" }), result("r", "1", { more: { structuredPatch: [{ lines: ["+x"] }] } }), row("b", "claude")]);
  it("counts what came", () => {
    expect(since(all, "a")).toEqual({ before: "1", text: "Since you looked: 1 message, 1 changed file" });
  });
  it("says nothing when nothing came, or when the place is gone", () => {
    expect([since(all, "b"), since(all, null), since(all, "gone")]).toEqual([null, null, null]);
  });
});

it("find looks into folded work too", () => {
  const all = blocks([row("p", "person", { text: "Look at ALPHA" }), tool("1", "Bash", "command", { command: "echo alpha" }), row("c", "claude", { text: "beta" })]);
  const find = (w: string) => found(all, w, (t) => t);
  expect([find(" alpha "), find("beta"), find(" "), find("x")]).toEqual([["p", "1"], ["c"], [], []]);
});

it("work is as good as its worst step", () => {
  const did = (failed?: boolean) => ({ row: tool("1", "Bash", "command"), result: failed === undefined ? null : result("r", "1", { failed }) });
  const thought = { row: row("t", "thinking"), result: null };
  expect([[did(false)], [did(false), did(true), did()], [did(false), did()], [did(false), thought], [thought]].map(went)).toEqual(["ok", "failed", "open", "ok", null]);
});

it("lines nobody knows stand together, and do not cut the work", () => {
  const u = (id: string, name: string) => row(id, "unknown", { name });
  const all = blocks([tool("1", "Bash", "command"), u("a", "x"), tool("2", "Bash", "command"), u("b", "x"), u("c", "y"), row("t", "claude", { text: "Done" }), u("d", "x")]);
  expect(all.map((b) => (b.kind === "work" ? b.steps.length : b.kind === "unknown" ? newKinds(b) : b.kind))).toEqual([2, ["x", "y"], "text", ["x"]]);
});

it("the state is a word", () => {
  const f = { state: "asks", background: false } as Facts;
  expect(stateWord(f, 1)).toEqual({ text: "Needs you", needs: true });
  expect(stateWord(f, 0).text).toBe("Needs you in the terminal");
  expect(stateWord({ ...f, state: "prompt", background: true }, 0).text).toBe("Ready, something runs beside it");
  expect(unsure({ ...f, guessed: true })).toContain("older conversation");
  // a paired computer whose Tether does not say it
  expect(unsure({ ...f, guessed: undefined } as unknown as Facts)).toBe("");
  expect(unsure({ ...f, guessed: false }) + unsure({ ...f, state: "starting", guessed: true })).toBe("");
});

it("names of what is not known, once each", () => {
  expect(unknowns([row("a", "unknown", { name: "x" }), row("b", "unknown", { name: "x" }), row("c", "claude")])).toEqual(["x"]);
});

describe("what the page does not show", () => {
  it("is not found", () => {
    const shows = (t: string) => wordsOf(maker().html(t));
    const all = blocks([
      row("c", "claude", { text: "Read [this](https://example.com/secret).\n\n[note]: https://example.com 'hidden words'" }),
      row("u", "unknown", { name: "thing", text: "hidden words" }),
      tool("1", "Edit", "change", { file_path: "/a" }),
      result("r", "1", { more: { structuredPatch: [{ lines: ["+new"] }], originalFile: "hidden words" } }),
    ]);
    expect([found(all, "hidden", shows), found(all, "secret", shows), found(all, "this", shows), found(all, "+new", shows)]).toEqual([[], [], ["c"], ["1"]]);
  });
  it("is nothing that a tool was given", () => {
    const said = givenTo(tool("1", "Bash", "command", { command: "ls", description: "Lists", dangerouslyDisableSandbox: true }));
    expect(said).toBe("ls\ndescription: Lists\ndangerouslyDisableSandbox: true");
  });
});

it("the line Working takes nobody away from the end", () => {
  // At the end, 22 left. The line comes with 20, then grows by a message that waits.
  expect([isAtEnd(22), isAtEnd(42), isAtEnd(42, 20), isAtEnd(110, 88)]).toEqual([true, false, true, true]);
  // Who reads further up stays there, with the line or without it, and also when it goes away.
  expect([isAtEnd(200), isAtEnd(220, 20), isAtEnd(50, 0), isAtEnd(50, -20)]).toEqual([false, false, false, false]);
});
