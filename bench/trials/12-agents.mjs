// Trial 12: can the mod stop one agent and one command, and write to one? Where does the output lie?
import fs from "node:fs";
import path from "node:path";
import { KEYS, pause } from "../claude.mjs";
import { bash, line, results } from "../tools.mjs";

export const title = "stopping and writing to one agent or command";
export const minutes = 10;

const files = (dir) => fs.existsSync(dir) ? fs.readdirSync(dir, { recursive: true }).map(String) : [];

export async function run(t) {
  const model = await t.model({
    command: [{ tools: [bash("for i in $(seq 60); do echo tick $i; sleep 1; done", { run_in_background: true }), bash("sleep 61", { run_in_background: true })] }, { text: "Both run." }],
    agents: [{ tools: ["one", "two"].map((n) => ({ name: "Agent", input: { description: `Agent ${n}`, prompt: `play:child-${n}`, subagent_type: "general-purpose", run_in_background: true } })) }, { text: "Both look." }],
    "child-one": Array.from({ length: 12 }, (_, i) => ({ text: `one ${i}`, tools: [bash(`sleep 2; echo step ${i}`)] })),
    "child-two": Array.from({ length: 12 }, (_, i) => ({ text: `two ${i}`, tools: [bash(`sleep 2; echo step ${i}`)] })),
  });
  const manual = ["--permission-mode", "default", "--allowed-tools", "Bash,Agent"];

  // A command in the background.
  {
    const s = await t.session(model, { args: manual });
    await s.ready();
    const from = s.note("sent");
    await s.type("play:command");
    await s.after(from, (e) => e.what === "mod.turn.complete", 20000, "the end of the turn");
    await pause(2500);
    const told = results(model, "command");
    const id = told[0]?.match(/ID: ([\w-]+)/i)?.[1];
    const out = told[0]?.match(/(\S+\.output)/)?.[1];
    const info = await s.door.order("info").catch(String);
    const size = () => (out && fs.existsSync(out) ? fs.statSync(out).size : null);
    const before = size();
    await pause(2200);
    const grows = size();
    const at = s.note("stop");
    const answer = await s.door.order("stop", { task: id }).catch(String);
    await pause(2500);
    const after = size();
    await pause(2200);
    t.save("command-stopped.txt", s.screen());
    t.found["a command"] = { "what the tool said": told, id, "output file": out, info, "bytes in it": { before, "2 s later": grows, "after the stop": after, "2 s later again": size() }, "answer to TaskStop": answer, "what followed": line(s, at, ["mod.turn.start", "mod.session.append", "row", "model.asked", "osc", "file", "hook"]).slice(0, 25), "does the other still run": s.screen().split("\n").slice(-6) };
    const wrong = await s.door.order("stop", { task: "nobody" }).catch(String);
    t.found["a wrong id"] = wrong;
    await s.end();
  }

  // Two agents: write to one, stop it, the other goes on.
  {
    const s = await t.session(model, { args: manual });
    await s.ready();
    const from = s.note("sent");
    await s.type("play:agents");
    await s.after(from, (e) => e.what === "mod.turn.complete" && !e.agentId, 20000, "the end of the turn");
    await pause(2500);
    const list = await s.door.order("agents").catch(String);
    const one = Array.isArray(list) ? list.find((a) => a.description === "Agent one") : null;
    const at = s.note("tell");
    const told = one ? await s.door.order("tell", { to: one.id, text: "Look at the heron too" }).catch(String) : null;
    await pause(6000);
    const read = model.requests.filter((r) => r.name === "child-one" && JSON.stringify(r.body.messages).includes("heron too"));
    const how = read[0] && read[0].body.messages.filter((m) => JSON.stringify(m).includes("heron too")).map((m) => JSON.stringify(m.content).slice(0, 900));
    const stop = s.note("stop");
    const stopped = one ? await s.door.order("stop", { task: one.id }).catch(String) : null;
    await pause(3500);
    const count = (n) => model.requests.filter((r) => r.name === n).length;
    const c1 = [count("child-one"), count("child-two")];
    await pause(5000);
    const c2 = [count("child-one"), count("child-two")];
    t.save("agents-stopped.txt", s.screen());
    const project = path.dirname(s.transcript() ?? "");
    t.found["an agent"] = {
      list, "answer to the message": told, "the agent read it": how ?? "never", "ms until it read it": read[0] && s.events.find((e) => e.what === "model.asked" && e.at >= at.at && e.play === "child-one")?.at - at.at,
      "answer to TaskStop": stopped, "requests of one and two, 3.5 s after the stop": c1, "5 s later": c2, "list afterwards": await s.door.order("agents").catch(String),
      "files beside the transcript": files(project).slice(0, 30), "what followed the stop": line(s, stop, ["mod.turn.start", "mod.turn.complete", "model.asked", "osc", "file", "hook"]).slice(0, 20),
    };
    s.press(KEYS.esc);
    await s.end();
  }
}
