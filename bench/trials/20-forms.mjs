// Trial 20: the question of a tool server (elicitation) through a hook. Is it on the screen while the hook thinks,
// does silence of the hook bring up Claude's own form, and does the server get what the hook answers?
import fs from "node:fs";
import path from "node:path";
import { HERE, KEYS, pause } from "../claude.mjs";
import { line, results, witnesses } from "../tools.mjs";

export const title = "the form of a tool server, answered through a hook or in the terminal";
export const minutes = 14;

const say = (action, content) => ({ hookSpecificOutput: { hookEventName: "Elicitation", action, ...(content ? { content } : {}) } });
const CASES = {
  "accept after 3 s": { wait: 3000, answer: say("accept", { bed: "North", rows: 4, wet: true, plant: "kale", tools: ["hoe"] }) },
  "accept with a wrong value": { wait: 300, answer: say("accept", { bed: "N", rows: 40, plant: "oak" }) },
  "accept without what is required": { wait: 300, answer: say("accept", {}) },
  decline: { wait: 300, answer: say("decline") },
  cancel: { wait: 300, answer: say("cancel") },
  "silence after 3 s": { wait: 3000, answer: null },
  "silence after 70 s": { wait: 70000, answer: null },
  "Esc while the hook thinks": { wait: 20000, answer: say("accept", { bed: "North", plant: "kale" }), esc: 4000 },
  "an address, silence": { tool: "address", wait: 2000, answer: null },
  "an address, accept": { tool: "address", wait: 2000, answer: say("accept") },
};

export async function run(t) {
  for (const [name, c] of Object.entries(CASES)) {
    const out = (t.found[name] = {});
    const log = path.join(t.dir, `server-${name.replace(/\W+/g, "-")}.jsonl`);
    fs.rmSync(log, { force: true });
    const heard = () => (fs.existsSync(log) ? fs.readFileSync(log, "utf8").trim().split("\n").map((l) => JSON.parse(l)) : []);
    const model = await t.model({ ask: [{ tools: [{ name: `mcp__garden__${c.tool ?? "form"}`, input: {} }] }, { text: "That was the form." }] });
    let asked = null;
    const s = await t.session(model, {
      args: ["--permission-mode", "default", "--allowed-tools", "mcp__garden", "--mcp-config", JSON.stringify({ mcpServers: { garden: { command: process.execPath, args: [path.join(HERE, "form-server.mjs"), log] } } })],
      hooks: (h) => ({ PermissionRequest: [{ hooks: [h] }], Elicitation: [{ hooks: [{ ...h, args: [h.args[0], "Elicitation"] }] }] }),
      decide: async (ask) => {
        if (ask.from !== "Elicitation") return null;
        asked = ask;
        await pause(c.wait);
        return c.answer;
      },
    });
    await s.ready();
    const from = s.note("sent");
    await s.type("play:ask");
    await s.until(() => asked, 20000, "the hook").catch((e) => (out.fault = String(e).slice(0, 1200)));
    if (!asked) { await s.end(); continue; }
    out["the hook heard"] = { ...asked, at: undefined, gone: undefined, transcript_path: undefined };
    await pause(Math.min(1800, c.wait / 2));
    out["the screen while it thinks"] = s.screen().split("\n").filter((l) => l.trim()).slice(-14);
    out["the witnesses while it thinks"] = witnesses(s, from);
    if (c.esc) {
      await pause(c.esc - 1800);
      s.press(KEYS.esc);
      await pause(2500);
      out["the hook was let go"] = asked.gone;
      out["the screen after Esc"] = s.screen().split("\n").filter((l) => l.trim()).slice(-10);
    } else {
      await s.after(from, (e) => e.what === "hook.answered", c.wait + 5000, "its answer");
      await pause(2500);
      const now = s.screen();
      t.save(`${name.replace(/\W+/g, "-")}.txt`, now);
      out["the screen after it"] = now.split("\n").filter((l) => l.trim()).slice(-26);
      if (!c.answer) {
        // The person's own answer there.
        s.press(KEYS.esc);
        await pause(1500);
        out["after Esc in the form"] = s.screen().split("\n").filter((l) => l.trim()).slice(-10);
      }
    }
    await pause(800);
    out["the server heard"] = heard();
    out["the model read"] = results(model, "ask").map((x) => x.slice(0, 600));
    out["all witnesses"] = witnesses(s, from);
    out["rows about it"] = line(s, from, ["row"]).slice(0, 20);
    await s.end();
  }
}
