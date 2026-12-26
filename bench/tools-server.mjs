// The tools of `tether --room` on the bench, for a hook that calls one of them (`mcp_tool`) and starts no
// program. What the hook gives is written down line by line; what stands in the file `say` for this event,
// or for `any`, is said once.
import fs from "node:fs";
import path from "node:path";

const [dir, how] = process.argv.slice(2);
if (how === "gone") process.exit(1);
let rest = "";
const out = (id, result) => process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", id, result })}\n`);
const take = (event) => {
  for (const f of [`say-${event}`, "say-any"]) {
    try {
      const text = fs.readFileSync(path.join(dir, f), "utf8");
      fs.rmSync(path.join(dir, f));
      return text;
    } catch { /* nothing to say */ }
  }
  return null;
};
process.stdin.on("data", (d) => {
  rest += d;
  for (let n; (n = rest.indexOf("\n")) >= 0; rest = rest.slice(n + 1)) {
    let q;
    try { q = JSON.parse(rest.slice(0, n)); } catch { continue; }
    if (q.id === undefined) continue;
    if (q.method === "initialize") out(q.id, { protocolVersion: q.params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "tether", version: "1" }, instructions: "Messages come here." });
    else if (q.method === "tools/list") out(q.id, { tools: [{ name: "room_read", description: "Reads the messages that have come.", inputSchema: { type: "object", properties: {} } }] });
    else if (q.method === "tools/call") {
      const a = q.params.arguments ?? {};
      fs.appendFileSync(path.join(dir, "heard.jsonl"), `${JSON.stringify({ at: Date.now(), name: q.params.name, ...a })}\n`);
      if (how === "error") { out(q.id, { content: [{ type: "text", text: "no" }], isError: true }); continue; }
      const text = q.params.name === "hook" && !a.agent ? take(a.event) : null;
      const said = text ? { hookSpecificOutput: { hookEventName: a.event, additionalContext: text } } : {};
      out(q.id, { content: [{ type: "text", text: q.params.name === "hook" ? JSON.stringify(said) : "A heron." }] });
    } else out(q.id, {});
  }
});
