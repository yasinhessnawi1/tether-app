// Trial 11: what do the three witnesses say while a command, a watcher or an agent runs in the background?
import { KEYS, pause } from "../claude.mjs";
import { bash, results, witnesses } from "../tools.mjs";

export const title = "a command, a watcher and an agent in the background";
export const minutes = 10;

const yes = { hookSpecificOutput: { hookEventName: "PermissionRequest", decision: { behavior: "allow" } } };

export async function run(t) {
  const plays = {
    command: [{ tools: [bash("sleep 9; echo over", { run_in_background: true })] }, { text: "It runs beside us." }],
    watcher: [{ tools: [{ name: "Monitor", input: { description: "Watches", command: "for i in 1 2; do sleep 4; echo tick; done", timeout_ms: 60000 } }] }, { text: "I watch." }],
    agent: [{ tools: [{ name: "Agent", input: { description: "Looks around", prompt: "play:child", subagent_type: "general-purpose", run_in_background: true } }] }, { text: "It looks around." }],
    child: [{ before: 8000, text: "I looked." }],
    front: [{ tools: [{ name: "Agent", input: { description: "Looks around", prompt: "play:child", subagent_type: "general-purpose", run_in_background: false } }] }, { text: "It looked." }],
    asks: [{ tools: [{ name: "Agent", input: { description: "Asks", prompt: "play:asking", subagent_type: "general-purpose", run_in_background: true } }] }, { text: "It works." }],
    asking: [{ before: 3000, tools: [bash("touch from-agent")] }, { text: "Asked." }],
  };
  const model = await t.model(plays);
  for (const play of ["command", "watcher", "agent", "front", "asks", "asks, the hook is silent"]) {
    const s = await t.session(model, { args: ["--permission-mode", "default", "--allowed-tools", "Bash(sleep:*),Bash(echo:*),Monitor,Agent"], decide: async () => (await pause(3000), play === "asks, the hook is silent" ? null : yes) });
    await s.ready();
    const from = s.note("sent");
    await s.type(`play:${play.split(",")[0]}`);
    await pause(5000);
    const agents = await s.door.order("agents").catch(String);
    const file = structuredClone(s.file);
    t.save(`${play.replace(/\W+/g, "-")}-during.txt`, s.screen());
    await pause(11000);
    t.save(`${play.replace(/\W+/g, "-")}-after.txt`, s.screen());
    t.found[play] = {
      says: witnesses(s, from),
      turns: s.events.filter((e) => e.at >= from.at && ["mod.turn.start", "mod.turn.complete"].includes(e.what)).map((e) => `${e.made - from.at} ms ${e.what.slice(4)}${e.agentId ? " (agent)" : ""}${e.text ? `: ${e.text.slice(0, 80)}` : ""}`),
      "$.agent.list()": agents, "the session file meanwhile": file,
      hooks: s.events.filter((e) => e.what === "hook").map((e) => ({ at: e.at - from.at, tool: e.tool, fields: Object.keys(e.ask), agent: e.ask.agent_id, type: e.ask.agent_type })),
      "the tool's answer": results(model, play.split(",")[0]).map((x) => x.slice(0, 900)),
      "rows about it": s.events.filter((e) => e.at >= from.at && e.what === "row" && /attachment|system|queue/.test(e.type)).map((e) => JSON.stringify({ type: e.type, sub: e.subtype ?? e.row.attachment?.type ?? e.row.operation, c: e.row.content ?? e.row.attachment }).slice(0, 400)),
    };
    s.press(KEYS.esc);
    await pause(300);
    await s.end();
  }
}
