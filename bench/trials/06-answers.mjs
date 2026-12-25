// Trial 6: what the permission hook can answer: a plan with a mode, a Yes with a mode, always, a reason, a stop,
// a question, and nothing at all, after which the terminal's own dialog must still be there.
import fs from "node:fs";
import path from "node:path";
import { pause } from "../claude.mjs";
import { bash, heard, witnesses } from "../tools.mjs";

export const title = "answers through the permission hook";
export const minutes = 15;

const say = (decision) => ({ hookSpecificOutput: { hookEventName: "PermissionRequest", decision } });
const PLAN = "# The plan\n\n1. Look for herons\n2. Count them\n";

export async function run(t) {
  const model = await t.model({
    plan: [
      (r) => {
        // Plan mode names the file for the plan in its instructions.
        const all = JSON.stringify(r.body.messages) + JSON.stringify(r.body.system ?? "");
        const file = all.match(/[^\s"'`\\]*(?:\\\\[^\s"'`\\]+)*[/\\]+plans[/\\]+[\w-]+\.md/)?.[0]?.replace(/\\\\/g, "\\");
        plan.file = file;
        return { text: "I write the plan.", tools: [{ name: "Write", input: { file_path: file ?? "/nowhere/plan.md", content: PLAN } }] };
      },
      { tools: [{ name: "ExitPlanMode", input: {} }] },
      null, // set below
      { text: "Plan done." },
    ],
    edit: [(r) => ({ tools: [{ name: "Write", input: { file_path: path.join(at.cwd, `file-${r.step}-${Date.now()}.txt`), content: "x\n" } }] }), (r) => ({ tools: [{ name: "Write", input: { file_path: path.join(at.cwd, `file-${r.step}-${Date.now()}.txt`), content: "x\n" } }] }), { text: "Written." }],
    run: [() => ({ tools: [bash(`touch ran-${Date.now()}`)] }), { text: "Ran." }],
    same: [{ tools: [bash("touch same.txt")] }, { tools: [bash("touch same.txt")] }, { text: "Twice." }],
    rule: [{ tools: [bash("npm run heron")] }, { tools: [bash("npm run heron")] }, { text: "Twice." }],
    question: [{ tools: [{ name: "AskUserQuestion", input: { questions: [{ question: "Which bird?", header: "Bird", multiSelect: false, options: [{ label: "Heron", description: "grey" }, { label: "Stork", description: "white" }] }] } }] }, { text: "Thank you." }],
  });
  const plan = {};
  const at = {};
  // The file of the step after the plan is known only then.
  model.plays.plan[2] = () => ({ text: "Now I begin.", tools: [{ name: "Write", input: { file_path: path.join(at.cwd, `after-plan-${Date.now()}.txt`), content: "x\n" } }] });

  const go = async (name, { play, mode = "default", answers, wait = 1500, inTerminal }) => {
    const asked = [];
    const todo = [...answers];
    const s = await t.session(model, {
      args: ["--permission-mode", mode],
      decide: async (ask) => {
        const { session_id, transcript_path, ...rest } = ask;
        asked.push(rest);
        await pause(300);
        const a = todo.length > 1 ? todo.shift() : todo[0];
        return typeof a === "function" ? a(ask) : a;
      },
    });
    at.cwd = s.cwd;
    await s.ready();
    const from = s.note("sent");
    const before = await s.door.order("mode").catch(String);
    await s.type(`play:${play}`);
    if (inTerminal) {
      await s.after(from, (e) => e.what === "hook.answered" || e.what === "hook", 15000, "the question");
      await pause(2500);
      t.save(`${name.replace(/\W+/g, "-")}-dialog.txt`, s.screen());
      s.press(inTerminal);
    }
    await s.after(from, (e) => e.what === "mod.turn.complete", 25000, "the end of the turn").catch(() => {});
    await pause(wait);
    t.save(`${name.replace(/\W+/g, "-")}.txt`, s.screen());
    const end = s.events.find((e) => e.at >= from.at && e.what === "mod.turn.complete");
    const results = (heard(model, play) ?? []);
    t.found[name] = {
      "mode before": before, "mode after": await s.door.order("mode").catch(String), asked: asked.map((a) => ({ tool: a.tool_name, mode: a.permission_mode, input: Object.fromEntries(Object.entries(a.tool_input ?? {}).map(([k, v]) => [k, typeof v === "string" ? v.slice(0, 160) : v])), suggestions: a.permission_suggestions, "other fields": Object.keys(a).filter((k) => !["from", "at", "gone", "tool_name", "tool_input", "permission_mode", "permission_suggestions", "cwd", "hook_event_name"].includes(k)) })),
      ended: end ? end.reason : "no", "the model then read": (Array.isArray(results) ? results : []).filter((b) => b.type === "tool_result").map((b) => JSON.stringify(b.content).slice(0, 400)),
      files: fs.readdirSync(s.cwd), says: witnesses(s, from),
    };
    if (!end) s.press("\x1b");
    const settings = path.join(s.cwd, ".claude", "settings.local.json");
    if (fs.existsSync(settings)) t.found[name]["settings.local.json"] = JSON.parse(fs.readFileSync(settings, "utf8"));
    await s.end();
  };
  const mode = (m) => [{ type: "setMode", mode: m, destination: "session" }];
  const yes = say({ behavior: "allow" });

  for (const m of ["default", "acceptEdits", "auto"]) {
    await go(`a plan, approved with ${m}`, { play: "plan", mode: "plan", answers: [(a) => (a.tool_name === "ExitPlanMode" ? say({ behavior: "allow", updatedInput: a.tool_input, updatedPermissions: mode(m) }) : yes)] });
  }
  await go("a plan, approved without a mode", { play: "plan", mode: "plan", answers: [(a) => (a.tool_name === "ExitPlanMode" ? say({ behavior: "allow", updatedInput: a.tool_input }) : yes)] });
  await go("a plan, approved without updatedInput", { play: "plan", mode: "plan", answers: [(a) => (a.tool_name === "ExitPlanMode" ? yes : yes)] });
  await go("a plan, sent back with a remark", { play: "plan", mode: "plan", answers: [(a) => (a.tool_name === "ExitPlanMode" ? say({ behavior: "deny", message: "Count the storks too" }) : yes)] });
  await go("a Yes with setMode acceptEdits", { play: "edit", answers: [say({ behavior: "allow", updatedPermissions: mode("acceptEdits") }), yes] });
  await go("a Yes with setMode auto", { play: "run", answers: [say({ behavior: "allow", updatedPermissions: mode("auto") })] });
  await go("a Yes with setMode bypassPermissions", { play: "run", answers: [say({ behavior: "allow", updatedPermissions: mode("bypassPermissions") })] });
  await go("always: the first suggestion, unchanged", { play: "same", answers: [(a) => say({ behavior: "allow", updatedPermissions: a.permission_suggestions?.slice(0, 1) })] });
  await go("always: the suggested rule, unchanged", { play: "rule", answers: [(a) => say({ behavior: "allow", updatedPermissions: a.permission_suggestions?.filter((x) => x.type === "addRules") })] });
  await go("No, with a reason", { play: "run", answers: [say({ behavior: "deny", message: "Rather not, the heron sleeps" })] });
  await go("No, and stop", { play: "run", answers: [say({ behavior: "deny", interrupt: true })] });
  await go("an answered question", { play: "question", answers: [(a) => say({ behavior: "allow", updatedInput: { ...a.tool_input, answers: { "Which bird?": "Stork" } } })] });
  await go("a question answered with other words", { play: "question", answers: [(a) => say({ behavior: "allow", updatedInput: { ...a.tool_input, answers: { "Which bird?": "Neither, a crane" } } })] });
  await go("nothing from the hook, 1 in the terminal", { play: "run", answers: [null], inTerminal: "1" });
  await go("the hook still waits, 1 in the terminal", { play: "run", answers: [() => new Promise(() => {})], inTerminal: "1" });
}
