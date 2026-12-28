// Trial 31: how the mod names what was said, beside the names in the transcript: two prompts with the same words, a
// picture, a command, and a tool.
import fs from "node:fs";
import { bash } from "../tools.mjs";
import { KEYS, pause } from "../claude.mjs";

export const title = "the names of what was said";
export const minutes = 4;

export async function run(t) {
  const model = await t.model({ one: [{ text: "First answer." }], two: [{ tools: [bash("echo hi")] }, { text: "Second answer." }] });
  const s = await t.session(model, { args: ["--allowed-tools", "Bash"] });
  await s.ready();
  for (const [p, last] of [["one", 0], ["two", 1], ["one", 0]]) {
    const from = s.note("sent");
    await s.type(`play:${p}`);
    await s.after(from, (e) => e.what === "model.said" && e.play === p && e.step === last, 20000, p);
    await s.idle(from);
    await pause(400);
  }
  await s.door.order("fill", { text: "/context" });
  s.press(KEYS.send);
  await pause(2500);
  t.found["the mod"] = await s.door.order("rows", { session: s.file.sessionId });
  t.found["the mod, without a name"] = JSON.stringify(await s.door.order("rows", {})).length;
  t.found["the transcript"] = fs.readFileSync(s.transcript(), "utf8").trim().split("\n").map((l) => JSON.parse(l)).filter((r) => r.type === "user" || r.type === "assistant").map((r) => ({ type: r.type, uuid: r.uuid, parent: r.parentUuid, prompt: r.promptId, id: r.message?.id, meta: r.isMeta, content: JSON.stringify(r.message?.content).slice(0, 120) }));
  await s.end();
}
