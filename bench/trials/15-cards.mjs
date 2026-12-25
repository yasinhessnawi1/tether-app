// Trial 15: every button on a card of Tether, with exactly what Tether prints for it. The words stand in
// bench/cards.json; a test of ask.rs holds Tether to that file.
import fs from "node:fs";
import path from "node:path";
import { HERE, pause } from "../claude.mjs";
import { bash, results, witnesses } from "../tools.mjs";

export const title = "every button on a card";
export const minutes = 20;

const CARDS = JSON.parse(fs.readFileSync(path.join(HERE, "cards.json"), "utf8"));
const WORDS = "Count the storks first";

/** What `tether --ask` prints when this button was pressed on the card of this question. */
function said(button, ask) {
  const offers = ask.permission_suggestions ?? [];
  const decision = structuredClone(CARDS[button]);
  if (decision.updatedInput) decision.updatedInput = ask.tool_input;
  if (decision.message === "WORDS") decision.message = WORDS;
  decision.updatedPermissions = decision.updatedPermissions?.map((p) => {
    if (typeof p !== "string") return p;
    const offer = offers.find((o) => o.type === { RULE: "addRules", FOLDER: "addDirectories" }[p]);
    if (!offer) throw new Error(`Claude Code made no offer for ${button}: ${JSON.stringify(offers)}`);
    return offer;
  });
  return { hookSpecificOutput: { hookEventName: "PermissionRequest", decision } };
}

export async function run(t) {
  const at = {};
  const file = (name) => () => ({ tools: [{ name: "Write", input: { file_path: path.join(at.cwd, name), content: "x\n" } }] });
  const model = await t.model({
    run: [{ tools: [bash("touch one")] }, { tools: [bash("touch one")] }, { text: "Ran." }],
    rule: [{ tools: [bash("npm run heron")] }, { tools: [bash("npm run heron")] }, { text: "Twice." }],
    folder: [() => ({ tools: [bash(`touch ${at.beside}/one`)] }), () => ({ tools: [bash(`touch ${at.beside}/two`)] }), { text: "Beside." }],
    edit: [file("one"), file("two"), { text: "Written." }],
    plan: [
      (r) => {
        // Plan mode names the file for the plan in its instructions, and asks for a plan only when that is there.
        const all = JSON.stringify(r.body.messages) + JSON.stringify(r.body.system ?? "");
        const to = all.match(/[^\s"'`\\]*(?:\\\\[^\s"'`\\]+)*[/\\]+plans[/\\]+[\w-]+\.md/)?.[0]?.replace(/\\\\/g, "\\");
        return { tools: [{ name: "Write", input: { file_path: to ?? "/nowhere/plan.md", content: "1. Count the herons\n" } }] };
      },
      { tools: [{ name: "ExitPlanMode", input: {} }] },
      file("one"),
      { text: "Plan done." },
    ],
    question: [{ tools: [{ name: "AskUserQuestion", input: { questions: [{ question: "Which bird?", header: "Bird", multiSelect: false, options: [{ label: "Heron", description: "grey" }, { label: "Stork", description: "white" }] }] } }] }, { text: "Thank you." }],
    gone: [() => ({ tools: [bash(`rm -rf ${at.cwd.replaceAll("\\", "/")}/../work/`)] }), { text: "So be it." }],
  });
  model.side = () => "<block>no</block>";

  const go = async (name, { play, mode = "default", tool = null, step = 1, first, then = "yes", think = 700, back = null }) => {
    const since = model.requests.length;
    const s = await t.session(model, {
      args: ["--permission-mode", mode],
      decide: async (ask) => {
        const mine = s.events.filter((e) => e.what === "hook" && (!tool || e.ask.tool_name === tool));
        await pause(think);
        if (mine.length !== 1 || (tool && ask.tool_name !== tool)) return said(then, ask);
        return back !== null ? back : said(first, ask);
      },
    });
    at.cwd = s.cwd;
    at.beside = path.join(s.root, "beside").replaceAll("\\", "/");
    fs.mkdirSync(at.beside, { recursive: true });
    fs.writeFileSync(path.join(s.cwd, "precious"), "x");
    await s.ready();
    const before = await s.door.order("mode").catch(String);
    const from = s.note("sent");
    await s.type(`play:${play}`);
    const answered = await s.after(from, (e) => e.what === "hook.answered" && (!tool || e.tool === tool), 25000, "the answer of the hook");
    const row = {};
    if (back !== null) {
      await pause(1500);
      const screen = await s.still();
      t.save(`${name.replace(/\W+/g, "-")}-dialog.txt`, screen);
      row["the terminal asks after the hook let go"] = /Do you want to proceed|Which bird|Would you like to proceed/.test(screen);
      s.press("1");
    }
    const end = await s.after(from, (e) => e.what === "mod.turn.complete", 12000).catch(() => null);
    await pause(700);
    t.save(`${name.replace(/\W+/g, "-")}.txt`, s.screen());
    const local = path.join(s.cwd, ".claude", "settings.local.json");
    const waiting = (e) => (e.what === "osc" && e.state === "blocked") || (e.what === "file" && e.status === "waiting");
    t.found[name] = {
      ...row, "mode before": before, "mode after": await s.door.order("mode").catch(String),
      "questions of the hook": s.events.filter((e) => e.what === "hook").map((e) => ({ tool: e.ask.tool_name, mode: e.ask.permission_mode, offers: e.ask.permission_suggestions })),
      "turn ended": end ? (end.reason ?? "yes") : "no", files: fs.readdirSync(s.cwd), beside: fs.readdirSync(at.beside),
      "kept in the project": fs.existsSync(local) ? JSON.parse(fs.readFileSync(local, "utf8")) : null,
      "the model then read": results({ requests: model.requests.slice(since) }, play, step).map((r) => String(r).slice(0, 300)),
      "still asks, ms after the answer": s.events.filter((e) => waiting(e) && e.at >= answered.at).map((e) => `${e.what} ${e.at - answered.at}`),
      says: witnesses(s, from),
    };
    if (!end) (s.press("\x1b"), await pause(300));
    await s.end();
  };
  const tried = async (name, o) => {
    // One that cannot be played must not hide the others.
    await go(name, o).catch((e) => (t.found[name] = { fault: String(e?.stack ?? e).slice(0, 900) }));
  };

  await tried("Allow once", { play: "run", first: "yes" });
  await tried("Always, a rule", { play: "rule", first: "always, a rule" });
  await tried("Always, a folder beside", { play: "folder", first: "always, a folder" });
  await tried("Yes, and accept edits", { play: "edit", first: "edits" });
  await tried("Yes, and auto mode", { play: "run", first: "auto" });
  await tried("No", { play: "run", first: "no" });
  await tried("No, with a reason", { play: "run", first: "no, because" });
  await tried("No, and stop", { play: "run", first: "stop" });
  for (const b of ["plan-auto", "plan-edits", "plan-ask", "keep", "keep, because"]) await tried(`A plan: ${b}`, { play: "plan", mode: "plan", tool: "ExitPlanMode", step: 2, first: b });
  // "Answer in the terminal": the helper prints nothing; an older one prints an empty line.
  await tried("In the terminal, a command", { play: "run", back: "" });
  await tried("In the terminal, a command, an empty line", { play: "run", back: "\n" });
  await tried("In the terminal, a question", { play: "question", back: "" });
  await tried("In the terminal, a plan", { play: "plan", mode: "plan", tool: "ExitPlanMode", step: 2, back: "" });
  await tried("A yes that auto mode ignores", { play: "gone", mode: "auto", first: "yes", think: 3000 });
}
