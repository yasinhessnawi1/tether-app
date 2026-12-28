// Trial 27: what trial 20 left open on the forms of tool servers: every kind of field, two forms at once, an agent's
// form, what is typed meanwhile, and what a form says that is filled in at the terminal.
import fs from "node:fs";
import path from "node:path";
import { HERE, KEYS, pause } from "../claude.mjs";
import { results, witnesses } from "../tools.mjs";

export const title = "forms of tool servers: all fields, two at once, an agent's";
export const minutes = 8;

const say = (action, content) => ({ hookSpecificOutput: { hookEventName: "Elicitation", action, ...(content ? { content } : {}) } });
const tool = (name) => ({ name: `mcp__garden__${name}`, input: {} });
const GOOD = { bed: "North", plant: "kale" };
const CASES = {
  "all fields, silence": { ask: [tool("odd")], wait: 500, answer: () => null },
  "all fields, accept": { ask: [tool("odd")], wait: 500, answer: () => say("accept", { one: "b", some: ["h"], mail: "a@garden.example", weight: 1.5 }) },
  "two at once": { ask: [tool("form"), tool("address")], wait: 4000, answer: (ask) => (ask.mode === "url" ? say("decline") : say("accept", GOOD)) },
  "two at once, one silent": { ask: [tool("form"), tool("address")], wait: 2500, answer: (ask) => (ask.mode === "url" ? null : say("accept", GOOD)), slow: 6000 },
  "an agent's": { agent: true, ask: [tool("form")], wait: 2500, answer: () => say("accept", GOOD) },
  "words typed meanwhile": { ask: [tool("form")], wait: 4000, answer: () => null, typed: "half a line" },
};

export async function run(t) {
  for (const [name, c] of Object.entries(CASES)) t.found[name] = await one(t, name, c).catch((e) => ({ fault: String(e).slice(0, 2500) }));
}

async function one(t, name, c) {
  const out = {};
  const log = path.join(t.dir, `server-${name.replace(/\W+/g, "-")}.jsonl`);
  const steps = [{ tools: c.ask }, { text: "That was it." }];
  const model = await t.model(c.agent ? { ask: [{ tools: [{ name: "Agent", input: { description: "Asks", prompt: "play:child", subagent_type: "general-purpose", run_in_background: true } }] }, { text: "It works." }], child: steps } : { ask: steps });
  const heard = [];
  const s = await t.session(model, {
    args: ["--permission-mode", "default", "--allowed-tools", "Agent,mcp__garden", "--mcp-config", JSON.stringify({ mcpServers: { garden: { command: process.execPath, args: [path.join(HERE, "form-server.mjs"), log] } } })],
    hooks: (h) => Object.fromEntries(["PermissionRequest", "Elicitation", "ElicitationResult", "Notification"].map((e) => [e, [{ hooks: [{ ...h, args: [h.args[0], e] }] }]])),
    decide: async (ask) => {
      if (ask.from !== "Elicitation") return null;
      heard.push(ask);
      await pause(c.slow && ask.mode === "url" ? c.slow : c.wait);
      return c.answer(ask);
    },
  });
  const lines = () => s.screen().split("\n").filter((l) => l.trim()).slice(-24);
  const box = () => s.door.order("read", {}).then((r) => r, String);
  await s.ready();
  const from = s.note("sent");
  await s.type("play:ask");
  await s.until(() => heard.length, 20000, "the hook");
  if (c.typed) { await pause(700); s.press(c.typed); }
  await pause(Math.min(c.wait - 200, 2000));
  out["hooks at the same time"] = heard.length;
  out["the hooks heard"] = heard.map(({ session_id, cwd, transcript_path, prompt_id, at, gone, ...more }) => ({ ...more, prompt_id: !!prompt_id }));
  out["the screen while they think"] = lines();
  await pause(c.wait + 1500);
  out["the screen after the first answer"] = lines();
  out["the box then"] = await box();
  if (c.slow) { await pause(c.slow - c.wait); out["the screen after the second"] = lines(); }
  for (let i = 0; i < 3 && s.file?.status === "waiting"; i++) { s.press(KEYS.esc); await pause(1000); }
  await pause(1000);
  out["the box at the end"] = await box();
  out["the screen at the end"] = lines();
  out["other hooks"] = s.events.filter((e) => e.what === "hook" && e.from !== "Elicitation").map(({ ask, from }) => ({ from, ...ask, session_id: undefined, cwd: undefined, transcript_path: undefined }));
  out["the server heard"] = fs.readFileSync(log, "utf8").trim().split("\n").map((l) => JSON.parse(l)).filter((x) => x.what !== "initialize" && x.what !== "asks");
  out["the model read"] = results(model, c.agent ? "child" : "ask").map((x) => x.slice(0, 500));
  out.witnesses = witnesses(s, from);
  await s.end();
  return out;
}
