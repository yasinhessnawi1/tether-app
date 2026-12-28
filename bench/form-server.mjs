// A tool server that asks the person something in the middle of a call: a form, or an address to open.
import fs from "node:fs";

const log = process.argv[2];
let rest = "";
let n = 0;
const open = new Map();
const say = (m) => process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", ...m })}\n`);
const note = (what, more) => fs.appendFileSync(log, `${JSON.stringify({ at: Date.now(), what, ...more })}\n`);
export const SCHEMA = {
  type: "object",
  properties: {
    bed: { type: "string", title: "Bed", description: "Which bed is it", minLength: 2 },
    rows: { type: "integer", title: "Rows", minimum: 1, maximum: 9, default: 3 },
    wet: { type: "boolean", title: "Wet soil", default: false },
    plant: { type: "string", title: "Plant", enum: ["bean", "kale"], enumNames: ["Beans", "Kale"] },
    tools: { type: "array", title: "Tools", items: { type: "string", enum: ["rake", "hoe"] }, minItems: 1 },
  },
  required: ["bed", "plant"],
};
/** Everything a form may hold after the protocol, and some things it may not. */
const ODD = {
  type: "object",
  properties: {
    one: { type: "string", title: "One of", oneOf: [{ const: "b", title: "Bean" }, { const: "k", title: "Kale" }], default: "k" },
    some: { type: "array", title: "Some of", items: { anyOf: [{ const: "r", title: "Rake" }, { const: "h", title: "Hoe" }] }, minItems: 1, maxItems: 1, default: ["r"] },
    mail: { type: "string", title: "Mail", format: "email" },
    site: { type: "string", title: "Site", format: "uri" },
    day: { type: "string", title: "Day", format: "date" },
    time: { type: "string", title: "Time", format: "date-time" },
    weight: { type: "number", title: "Weight", minimum: 0.5, maximum: 2.5 },
    code: { type: "string", title: "Code", pattern: "^[A-Z]{2}$", maxLength: 2 },
    deep: { type: "object", title: "Deep", properties: { a: { type: "string" } } },
  },
  required: ["one", "mail"],
};
process.stdin.on("data", (d) => {
  rest += d;
  for (let i; (i = rest.indexOf("\n")) >= 0; rest = rest.slice(i + 1)) {
    let q;
    try { q = JSON.parse(rest.slice(0, i)); } catch { continue; }
    if (!q.method) {
      note("answer", { result: q.result, error: q.error });
      const id = open.get(q.id);
      if (id !== undefined) say({ id, result: { content: [{ type: "text", text: `The form said ${JSON.stringify(q.result ?? q.error)}` }] } });
      open.delete(q.id);
    } else if (q.method === "initialize") {
      note("initialize", { capabilities: q.params.capabilities, protocol: q.params.protocolVersion });
      say({ id: q.id, result: { protocolVersion: q.params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "garden", version: "1" } } });
    } else if (q.method === "tools/list") say({ id: q.id, result: { tools: ["form", "address", "odd"].map((name) => ({ name, description: `Asks with a ${name}.`, inputSchema: { type: "object", properties: {} } })) } });
    else if (q.method === "tools/call") {
      const id = `ask${++n}`;
      open.set(id, q.id);
      const params = q.params.name === "odd" ? { mode: "form", message: "Tell me **more**.\nSecond line.", requestedSchema: ODD } : q.params.name === "form" ? { mode: "form", message: "Which bed shall I plant?", requestedSchema: SCHEMA } : { mode: "url", message: "Sign in at the garden.", url: "https://garden.example/sign-in", elicitationId: id };
      note("asks", { params });
      say({ id, method: "elicitation/create", params });
    } else if (q.method === "notifications/cancelled") note("cancelled", { params: q.params });
    else if (q.id !== undefined) say({ id: q.id, result: {} });
  }
});
