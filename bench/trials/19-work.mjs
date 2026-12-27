// Trial 19, for the panel of what runs beside a session: what Claude's own list at the end of a turn says, whether
// a watcher and a workflow stop as an agent does, and which files a workflow has while it runs.
import fs from "node:fs";
import path from "node:path";
import { KEYS, pause } from "../claude.mjs";
import { bash, line, results } from "../tools.mjs";

export const title = "watchers and workflows beside a session: listed, and stopped by their id";
export const minutes = 12;

const files = (dir) => (fs.existsSync(dir) ? fs.readdirSync(dir, { recursive: true }).map(String) : []);
const script = `export const meta = { name: 'two-looks', description: 'Looks twice', phases: [{ title: 'Look' }, { title: 'Tell' }] }
phase('Look')
const all = await parallel([() => agent('play:slow-one', { label: 'first look' }), () => agent('play:slow-two', { label: 'second look' }), () => agent('play:quick', { label: 'quick look' })])
phase('Tell')
return all
`;

export async function run(t) {
  const slow = Array.from({ length: 12 }, (_, i) => ({ text: `step ${i}`, tools: [bash(`sleep 2; echo step ${i}`)] }));
  const plays = {
    watcher: [{ tools: [{ name: "Monitor", input: { description: "Watches", command: "for i in $(seq 60); do echo tick $i; sleep 3; done", timeout_ms: 300000 } }] }, { text: "I watch." }],
    workflow: [{ tools: [{ name: "Workflow", input: { script } }] }, { text: "It runs." }],
    "slow-one": slow, "slow-two": slow, quick: [{ text: "Seen." }],
    again: [{ text: "Again." }],
  };
  const hooks = (h) => ({ PermissionRequest: [{ hooks: [h] }], Stop: [{ hooks: [{ ...h, args: [h.args[0], "Stop"], timeout: 10 }] }] });
  const yes = { hookSpecificOutput: { hookEventName: "PermissionRequest", decision: { behavior: "allow" } } };
  for (const play of ["watcher", "workflow"]) {
    const model = await t.model(plays);
    const asked = [];
    const s = await t.session(model, { args: ["--permission-mode", "default", "--allowed-tools", "Bash,Agent,Monitor,Workflow"], hooks, decide: async (ask) => (ask.from === "Stop" ? null : (asked.push({ tool: ask.tool_name, keys: Object.keys(ask.tool_input ?? {}) }), yes)) });
    await s.ready();
    const from = s.note("sent");
    await s.type(`play:${play}`);
    const over = (e) => e.what === "mod.turn.complete" && !e.agentId;
    const out = (t.found[play] = {});
    await s.after(from, over, 30000, "the end of the turn").catch((e) => (out.turn = String(e).slice(0, 1500)));
    await pause(4000);
    const row = s.events.find((e) => e.what === "row" && e.row.toolUseResult?.taskId)?.row.toolUseResult;
    const id = row?.taskId;
    out["asked for a permission"] = asked;
    out["the tool said"] = results(model, play).map((x) => x.slice(0, 700));
    out["its row"] = row;
    const list = () => s.events.filter((e) => e.what === "hook" && e.from === "Stop").map((e) => ({ at: e.at - from.at, tasks: e.ask.background_tasks, crons: e.ask.session_crons }));
    out["Claude's list at the end of the turn"] = list();
    out["the agents"] = await s.door.order("agents").catch(String);
    const project = path.dirname(s.transcript() ?? "");
    const beside = () => files(project).filter((f) => /workflows|subagents/.test(f));
    out["files while it runs"] = beside();
    const wf = files(project).find((f) => /workflows\/wf_[^/]*\.json$/.test(f.replaceAll("\\", "/")));
    out["the workflow's file while it runs"] = wf ? fs.readFileSync(path.join(project, wf), "utf8").slice(0, 2500) : null;
    const log = files(project).find((f) => f.endsWith("journal.jsonl"));
    out["the workflow's journal while it runs"] = log ? fs.readFileSync(path.join(project, log), "utf8").split("\n").slice(0, 12).map((l) => l.slice(0, 400)) : null;
    const tmp = s.events.map((e) => e.row && JSON.stringify(e.row).match(/"([^"]+\.output)"/)?.[1]).find(Boolean);
    out["an output file is named"] = tmp ?? null;
    out.file = s.file?.status;
    const at = s.note("stop");
    out["answer to TaskStop"] = id ? await s.door.order("stop", { task: id }).catch(String) : "no id";
    await pause(4000);
    out["what followed"] = line(s, at, ["mod.turn.start", "mod.turn.complete", "osc", "file", "hook"]).slice(0, 25);
    out["rows about it"] = s.events.filter((e) => e.at >= at.at && e.what === "row").map((e) => JSON.stringify(e.row).slice(0, 700)).slice(0, 8);
    out["files after the stop"] = beside();
    const wf2 = files(project).find((f) => /workflows\/wf_[^/]*\.json$/.test(f.replaceAll("\\", "/")));
    out["the workflow's file after it"] = wf2 ? fs.readFileSync(path.join(project, wf2), "utf8").slice(0, 3500) : null;
    await s.type("play:again");
    await pause(2500);
    out["Claude's list after one more turn"] = list().at(-1);
    out["file at the end"] = s.file?.status;
    t.save(`${play}.txt`, s.screen());
    s.press(KEYS.esc);
    await s.end();
  }
}
