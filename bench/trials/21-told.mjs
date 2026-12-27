// Trial 21: when does an agent read what the mod has written to it, what of that stands in the agent's own file,
// and what becomes of a message that comes while it already speaks its last words?
import fs from "node:fs";
import path from "node:path";
import { KEYS, pause } from "../claude.mjs";
import { bash } from "../tools.mjs";

export const title = "a message to an agent, between two steps and in its last words";
export const minutes = 8;

const files = (dir) => (fs.existsSync(dir) ? fs.readdirSync(dir, { recursive: true }).map(String) : []);

export async function run(t) {
  for (const [name, steps] of Object.entries({
    "between two steps": [{ text: "one", tools: [bash("sleep 8; echo one")] }, { text: "two", tools: [bash("sleep 2; echo two")] }, { text: "The end." }],
    "in its last words": [{ text: "one", tools: [bash("echo one")] }, { before: 8000, text: "The end." }],
  })) {
    const model = await t.model({
      agent: [{ tools: [{ name: "Agent", input: { description: "Agent one", prompt: "play:child", subagent_type: "general-purpose", run_in_background: true } }] }, { text: "It looks." }],
      child: steps,
    });
    const s = await t.session(model, { args: ["--permission-mode", "default", "--allowed-tools", "Bash,Agent"] });
    await s.ready();
    const from = s.note("sent");
    await s.type("play:agent");
    await s.after(from, (e) => e.what === "mod.turn.complete" && !e.agentId, 20000, "the end of the turn");
    await pause(2500);
    const list = () => s.door.order("agents").then((all) => all.map((a) => [a.id, a.status, a.taskStatus]), String);
    const before = await list();
    const answer = await s.door.order("tell", { to: before[0]?.[0], text: "Look at the heron too" }).catch(String);
    await pause(15000);
    const project = path.dirname(s.transcript() ?? "");
    const rows = files(project).filter((f) => f.endsWith(".jsonl")).map((f) => [path.basename(f).startsWith("agent-") ? "the agent's file" : "the session's file", fs.readFileSync(path.join(project, f), "utf8").split("\n").filter(Boolean)]);
    t.found[name] = {
      before, answer, afterwards: await list(),
      "asked of the model with it": model.requests.filter((r) => JSON.stringify(r.body.messages).includes("heron too")).map((r) => r.name),
      "rows with it": rows.map(([f, all]) => [f, all.filter((l) => l.includes("heron too")).map((l) => l.slice(0, 1500))]),
      "all rows of the agent": rows.filter(([f]) => f.startsWith("the agent")).map(([, all]) => all.map((l) => { const v = JSON.parse(l); return [v.type, v.attachment?.type, v.origin?.kind].filter(Boolean).join(" "); })),
    };
    t.save(name.replaceAll(" ", "-") + ".txt", s.screen());
    s.press(KEYS.esc);
    await s.end();
  }
}
