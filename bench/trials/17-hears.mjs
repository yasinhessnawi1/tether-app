// Trial 17: how does word reach a session that works, or stands at its prompt while something runs beside it?
// By keys at its prompt, and by a hook that calls a tool of a server it has already.
import fs from "node:fs";
import path from "node:path";
import { HERE, KEYS, pasted, pause } from "../claude.mjs";
import { bash, line, stats, witnesses } from "../tools.mjs";

export const title = "word for a session that works or has something running beside it";
export const minutes = 32;

const NEWS = "A message has come for you in the room. Read it with the room_read tool of tether.";
const manual = ["--permission-mode", "default", "--allowed-tools", "Bash,Agent,mcp__tether"];

/** The server and the hooks, as Tether would add them. */
export function word(root, how = "") {
  fs.mkdirSync(root, { recursive: true });
  const tool = (event) => [{ hooks: [{ type: "mcp_tool", server: "tether", tool: "hook", timeout: 5, input: { event, agent: "${agent_id}", active: "${stop_hook_active}", last: "${last_assistant_message}", session: "${session_id}", tasks: "${background_tasks}", crons: "${session_crons}" } }] }];
  return {
    args: [...manual, ...(how === "none" ? [] : ["--mcp-config", JSON.stringify({ mcpServers: { tether: { command: process.execPath, args: [path.join(HERE, "tools-server.mjs"), root, how] } } })])],
    hooks: (h) => ({ PermissionRequest: [{ hooks: [h] }], PostToolBatch: tool("PostToolBatch"), Stop: tool("Stop") }),
    say: (event, text) => fs.writeFileSync(path.join(root, `say-${event}`), text),
    heard: () => { try { return fs.readFileSync(path.join(root, "heard.jsonl"), "utf8").trim().split("\n").map((l) => JSON.parse(l)); } catch { return []; } },
  };
}

const kind = (e) => `${e.type}${e.subtype ? `/${e.subtype}` : ""}${e.row?.attachment ? `/${e.row.attachment.type}` : ""}`;
const rows = (s, from) => s.events.filter((e) => e.at >= from.at && e.what === "row").map((e) => `${e.at - from.at} ${kind(e)}`);
/** Where a text came to the model: in which request, and how. */
const reached = (model, text) => {
  const r = model.requests.find((r) => r.main && JSON.stringify(r.body.messages).includes(text));
  const m = r?.body.messages.findLast((m) => JSON.stringify(m).includes(text));
  return r ? { play: r.name, step: r.step, role: m.role, as: JSON.stringify(m.content).slice(-700) } : "never";
};
const over = (e) => e.what === "mod.turn.complete" && !e.agentId;

export async function run(t) {
  const part = async (name, f) => { t.found[name] = await f().catch((e) => ({ fault: String(e?.stack ?? e).slice(0, 1500) })); };
  const plays = {
    command: [{ tools: [bash("sleep 300", { run_in_background: true })] }, { text: "It runs." }],
    agent: [{ tools: [{ name: "Agent", input: { description: "Looks", prompt: "play:child", subagent_type: "general-purpose", run_in_background: true } }] }, { text: "It looks." }],
    child: Array.from({ length: 60 }, (_, i) => ({ text: `look ${i}`, tools: [bash(`sleep 3; echo step ${i}`)] })),
    asks: [{ tools: [{ name: "Agent", input: { description: "Asks", prompt: "play:asker", subagent_type: "general-purpose", run_in_background: true } }] }, { text: "It will ask." }],
    asker: [{ tools: [bash("sleep 6")] }, { tools: [{ name: "Write", input: { file_path: "made.txt", content: "x" } }] }, { text: "Made." }],
    plain: [{ text: "Plain." }],
  };

  // The turn is over, and something runs beside it. What says so, and do keys arrive?
  for (const [what, key] of [["command", "enter"], ["command", "send"], ["agent", "enter"], ["agent", "send"]]) {
    await part(`${what} beside the prompt, ${key === "enter" ? "Enter" : "Ctrl+X Enter"}`, async () => {
      const model = await t.model(plays);
      const s = await t.session(model, { args: manual });
      await s.ready();
      const from = s.note("sent");
      await s.type(`play:${what}`);
      const end = await s.after(from, over, 30000, "the end of the turn");
      await pause(3000);
      const first = { witnesses: witnesses(s, from), rows: rows(s, from), "end of the turn": end.at - from.at, file: s.file };
      t.save(`beside-${what}-${key}.txt`, s.screen());
      const again = s.note("second");
      await s.type("play:plain and on");
      await s.after(again, over, 30000, "the second turn");
      await pause(2500);
      const second = { witnesses: witnesses(s, again), rows: rows(s, again) };
      const at = s.note("told");
      s.press(pasted(NEWS));
      await pause(150);
      const pressed = s.press(KEYS[key]);
      const asked = await s.after(pressed, (e) => e.what === "model.asked" && e.main && e.play !== "child", 15000).catch(() => null);
      await pause(1500);
      const out = { first, second, told: { "ms from the key to the model": asked && asked.at - pressed.at, reached: reached(model, NEWS), rows: rows(s, at), box: await s.door.order("read").catch(String) } };
      await s.end();
      return out;
    });
  }

  // What the turn's end and the terminal's own reports say of what runs beside it, while a turn runs and after it.
  for (const what of ["command", "watcher", "agent"]) await part(`what lists a ${what} beside the prompt`, async () => {
    const w = word(path.join(t.dir, `word-lists-${what}`));
    const model = await t.model({
      ...plays,
      watcher: [{ tools: [{ name: "Monitor", input: { description: "Watches", command: "sleep 200; echo tick", timeout_ms: 300000 } }] }, { text: "I watch." }],
      slow: [{ tools: [bash("sleep 4")] }, { text: "Slow and over." }],
    });
    const s = await t.session(model, { args: [...w.args.slice(0, 3), "Bash,Agent,Monitor,mcp__tether", ...w.args.slice(4)], hooks: w.hooks });
    await s.ready();
    const from = s.note("sent");
    await s.type(`play:${what}`);
    await s.after(from, over, 30000, "the end of the turn");
    await pause(3000);
    const file = structuredClone(s.file);
    const again = s.note("second");
    await s.type("play:slow");
    await s.after(again, over, 30000, "the second turn");
    await pause(3000);
    const osc = s.events.filter((e) => e.at >= from.at && e.what === "osc").map(({ what: _, at, ...e }) => ({ at: at - from.at, ...e }));
    const out = { "the hook": w.heard().map((h) => ({ ...h, at: h.at - from.at })), osc, file, "after the second turn": s.file, "the second turn began": again.at - from.at };
    t.save(`lists-${what}.txt`, s.screen());
    await s.end();
    return out;
  });

  await part("an agent beside the prompt asks for permission", async () => {
    const model = await t.model(plays);
    const s = await t.session(model, { args: ["--permission-mode", "default", "--allowed-tools", "Bash(sleep:*),Agent"] });
    await s.ready();
    const from = s.note("sent");
    await s.type("play:asks");
    await s.after(from, over, 30000, "the end of the turn");
    await s.after(from, (e) => (e.what === "osc" && e.state === "blocked") || (e.what === "file" && e.status === "waiting"), 25000, "its question").catch(() => null);
    await pause(1500);
    t.save("agent-asks.txt", s.screen());
    const out = { witnesses: witnesses(s, from), rows: rows(s, from) };
    s.press(KEYS.esc);
    await s.end();
    return out;
  });

  await part("the hook in a long turn, and at its end", async () => {
    const root = path.join(t.dir, "word-long");
    const w = word(root);
    const model = await t.model({
      ...plays,
      long: [
        { tools: [bash("echo one"), bash("echo two")] }, { tools: [bash("sleep 2; echo three")] }, { text: "I go on.", tools: [bash("echo four")] },
        { tools: [{ name: "Agent", input: { description: "Small", prompt: "play:small", subagent_type: "general-purpose" } }] }, { tools: [bash("echo five")] }, { text: "All done, with a \"quote\",\na line and ${agent_id}. Shall I merge it?" },
      ],
      small: [{ tools: [bash("echo small one")] }, { tools: [bash("echo small two")] }, { text: "Small is done." }],
    });
    const s = await t.session(model, { args: w.args, hooks: w.hooks });
    await s.ready();
    const from = s.note("sent");
    await s.type("play:long");
    await s.after(from, (e) => e.what === "model.said" && e.play === "long" && e.step === 1, 20000, "the second step");
    w.say("PostToolBatch", `${NEWS} (in the middle)`);
    s.press("half a draft");
    await s.after(from, (e) => e.what === "model.said" && e.play === "long" && e.step === 3, 20000, "the agent");
    w.say("Stop", `${NEWS} (at the end)`);
    await s.after(from, over, 60000, "the end");
    await pause(2500);
    t.save("hook-long.txt", s.screen());
    const out = { "what the hook was given": w.heard(), middle: reached(model, "(in the middle)"), end: reached(model, "(at the end)"), "the draft": await s.door.order("read").catch(String), rows: rows(s, from), line: line(s, from, ["model.asked", "mod.turn.complete", "osc", "file"]).slice(0, 60), "attachments": s.events.filter((e) => e.what === "row" && e.row.type === "attachment" && /hook/.test(e.row.attachment?.type)).map((e) => JSON.stringify(e.row.attachment).slice(0, 400)) };
    // And with an agent beside it: a turn ends, the hook speaks, and its own word that it goes on by a hook.
    s.press("\x15");
    await pause(300);
    const two = s.note("sent");
    await s.type("play:agent");
    w.say("Stop", `${NEWS} (beside an agent)`);
    await s.after(two, over, 30000, "the end").catch(() => null);
    await pause(4000);
    out["beside an agent"] = { reached: reached(model, "(beside an agent)"), heard: w.heard().slice(out["what the hook was given"].length), witnesses: witnesses(s, two) };
    await s.end();
    return out;
  });

  await part("what a hook costs at each step, ms from the last word of the model to its next question", async () => {
    const steps = 40;
    const model = await t.model({ many: [...Array.from({ length: steps }, (_, i) => ({ tools: [bash(`echo ${i}`)] })), { text: "Over." }] });
    const out = {};
    for (const round of [1, 2]) for (const how of ["without", "with"]) {
      const root = path.join(t.dir, `word-cost-${how}-${round}`);
      const w = word(root);
      const s = await t.session(model, how === "with" ? { args: w.args, hooks: w.hooks } : { args: w.args });
      await s.ready();
      const from = s.note("sent");
      await s.type("play:many");
      await s.after(from, over, 120000, "the end");
      const said = s.events.filter((e) => e.at >= from.at && e.what === "model.said" && e.main);
      const next = said.slice(0, -1).map((e) => s.events.find((n) => n.what === "model.asked" && n.main && n.at >= e.at).at - e.at);
      out[`${how} ${round}`] = { ...stats(next), sum: next.reduce((a, b) => a + b, 0), "calls of the hook": w.heard().length, "transcript, bytes": fs.statSync(s.transcript()).size, kinds: [...new Set(rows(s, from).map((r) => r.replace(/^\d+ /, "")))] };
      await s.end();
    }
    return out;
  });

  for (const how of ["error", "gone", "none"]) await part(`the hook where its server ${{ error: "says that it is an error", gone: "ends at once", none: "is not there" }[how]}`, async () => {
    const model = await t.model({ two: [{ tools: [bash("echo one")] }, { tools: [bash("echo two")] }, { text: "Over it is." }] });
    const w = word(path.join(t.dir, `word-${how}`), how);
    const s = await t.session(model, { args: w.args, hooks: w.hooks });
    await s.ready();
    const from = s.note("sent");
    await s.type("play:two");
    await s.after(from, over, 60000, "the end");
    await pause(1500);
    t.save(`hook-${how}.txt`, s.screen());
    const out = { rows: rows(s, from), took: s.events.findLast(over).at - from.at, screen: s.screen().split("\n").filter((l) => /hook|error/i.test(l)), "the model read": JSON.stringify(model.requests.filter((r) => r.main).at(-1).body.messages).match(/[^"]{0,80}hook[^"]{0,120}/gi)?.slice(0, 4) };
    await s.end();
    return out;
  });

  // What tells that one conversation comes from another?
  await part("a branch and a copy", async () => {
    const model = await t.model({ ...plays, ask: [{ tools: [bash("echo Q3 is on the shelf")] }, { text: "Asked." }] });
    const s = await t.session(model, { args: manual });
    await s.ready();
    let from = s.note("sent");
    await s.type("play:ask");
    await s.after(from, over, 20000, "the end");
    await pause(800);
    const first = s.file.sessionId;
    const all = (id) => fs.readFileSync(s.transcript(id), "utf8").trim().split("\n").map((l) => JSON.parse(l));
    const short = (r) => ({ type: r.type, uuid: r.uuid?.slice(0, 8), session: r.sessionId?.slice(0, 8), forkedFrom: r.forkedFrom, ...(r.type === "user" || r.type === "assistant" ? { text: JSON.stringify(r.message.content).slice(0, 90) } : {}) });
    const before = all(first).map(short);
    s.press("/branch");
    await pause(500);
    s.press(KEYS.enter);
    await s.until(() => s.file.sessionId !== first, 15000, "another session");
    await pause(1500);
    from = s.note("sent");
    await s.type("play:plain after the branch");
    await s.after(from, over, 20000, "the end");
    await pause(800);
    const second = s.file.sessionId;
    const branch = { file: s.file, rows: all(second).map(short) };
    await s.end();
    const c = await t.session(model, { root: s.root, args: [...manual, "--resume", first, "--fork-session"] });
    await c.ready();
    from = c.note("sent");
    await c.type("play:plain in the copy");
    await c.after(from, over, 20000, "the end");
    await pause(800);
    const copy = { file: c.file, rows: all(c.file.sessionId).map(short) };
    await c.end();
    return { first, before, branch, copy };
  });
}
