import { describe, expect, it } from "vitest";
import { answers, details, folder, level, questionsOf, until, wants, yesOrNo, type Ask } from "./pure";

const ask = (tool: string, input: unknown): Ask => ({ id: 1, tab: null, session: "s", cwd: "/a/b", tool, input });
const q = (question: string, labels: string[], multiSelect = false) => ({ question, header: "H", multiSelect, options: labels.map((label) => ({ label, description: "" })) });

describe("notch", () => {
  it("reads questions, and leaves strange ones to the terminal", () => {
    expect(questionsOf(ask("AskUserQuestion", { questions: [q("Which?", ["Red", "Blue"])] }))?.[0].options.map((o) => o.label)).toEqual(["Red", "Blue"]);
    for (const input of [null, {}, { questions: [] }, { questions: [q("Which?", [])] }, { questions: [q("", ["a"])] }]) expect(questionsOf(ask("AskUserQuestion", input))).toBeNull();
    expect(questionsOf(ask("Bash", { questions: [q("Which?", ["Red"])] }))).toBeNull();
  });

  it("only offers yes and no where that is an answer", () => {
    expect(["Bash", "mcp__x__y", "AskUserQuestion", "ExitPlanMode"].map((t) => yesOrNo(ask(t, {})))).toEqual([true, true, false, false]);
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
    expect(folder("/a/b/")).toBe("b");
    expect(folder("C:\\w\\x")).toBe("x");
  });

  it("answers only when every question has a choice, in the order shown", () => {
    const qs = questionsOf(ask("AskUserQuestion", { questions: [q("One?", ["a", "b"]), q("Many?", ["x", "y", "z"], true)] }))!;
    expect(answers(qs, new Map([["One?", ["a"]]]))).toBeNull();
    expect(answers(qs, new Map([["One?", ["b"]], ["Many?", ["z", "x"]]]))).toEqual({ "One?": "b", "Many?": "x, z" });
  });

  it("says when a limit starts again", () => {
    expect([null, 90, 700, 7300, 400000].map((t) => until(t, 100))).toEqual(["", "", "resets in 10 min", "resets in 2 h", "resets in 5 d"]);
    expect([10, 75, 95].map(level)).toEqual(["", "warn", "full"]);
  });
});
