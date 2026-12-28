// Trial 29: a question beside the talk. What /btw sends and leaves behind, and whether a fork by the mod is the same:
// while an answer is written, before the first prompt, under a dialog, two at once, a slow one, and one that fails.
import fs from "node:fs";
import { KEYS, pause } from "../claude.mjs";
import { bash, witnesses } from "../tools.mjs";

export const title = "a question beside the talk";
export const minutes = 10;

const LONG = Array.from({ length: 60 }, (_, i) => `Line ${i + 1} of the aside, with **bold** words.`).join("\n\n");

export async function run(t) {
  const model = await t.model({
    hello: [{ text: "Hello from the garden." }],
    slow: [{ text: "word ".repeat(200), pieces: 200, gap: 50 }],
    ask: [{ tools: [bash("touch made")] }, { text: "Made." }],
    aside: [{ text: LONG }],
    sheet: [{ text: LONG }],
    late: [{ before: 55000, text: "Late, but here." }],
    fails: [{ error: { status: 400, type: "invalid_request_error", message: "Not today." } }],
  });
  for (const p of ["aside", "sheet", "late", "fails"]) model.plays[p].side = true;
  const s = await t.session(model, { args: ["--permission-mode", "default"] });
  const out = t.found;
  const lines = (n = 26) => s.screen().split("\n").filter((l) => l.trim()).slice(-n);
  const size = () => (s.transcript() ? fs.readFileSync(s.transcript(), "utf8").trim().split("\n").length : 0);
  const forked = (name, ms = 70000) => s.after(0, (e) => e.what === "mod.fork" && e.name === name, ms, `the fork ${name}`).then((e) => ({ ms: e.ms, error: e.error, ...e.reply, text: e.reply?.text?.slice(0, 120), length: e.reply?.text?.length }));
  const fork = (name, prompt, more) => s.door.order("fork", { name, prompt, ...more });
  const asked = (play) => {
    const r = model.requests.filter((r) => r.name === play).at(-1);
    return r && { main: r.main, tools: r.tools.length, model: r.model, messages: r.body.messages.map((m) => `${m.role}: ${JSON.stringify(m.content).slice(0, 900)}`), choice: r.body.tool_choice, "same system words": JSON.stringify(r.body.system) === JSON.stringify(model.requests.find((q) => q.name === "hello" && q.main)?.body.system) };
  };
  await s.ready();
  await fork("before the first prompt", "play:aside What was it?");
  out["before the first prompt"] = await forked("before the first prompt");
  const first = s.note("sent");
  await s.type("play:hello");
  await s.idle(first);
  await pause(600);

  let [was, rows] = [s.screen(), size()];
  await s.door.order("fill", { text: "my draft" });
  const from = s.note("fork");
  await fork("at rest", "play:aside What did you say?");
  out["at rest"] = { ...(await forked("at rest")), sent: asked("aside"), witnesses: witnesses(s, from) };
  await pause(600);
  out["at rest"].traces = { "rows added": size() - rows, box: await s.door.order("read", {}), screen: lines(12), "same screen but for the draft": s.screen().replace("my draft", "").replace(/\s+/g, "") === was.replace(/\s+/g, "") };
  await s.door.order("fill", { text: "" });

  rows = size();
  await s.door.order("fill", { text: "/btw play:sheet What did you say?" });
  const key = s.press(KEYS.send);
  await s.until(() => s.screen().includes("of the aside"), 15000, "the sheet").catch((e) => (out.sheet = String(e).slice(0, 1500)));
  await pause(800);
  out["the sheet of /btw"] = { screen: lines(40), sent: asked("sheet"), witnesses: witnesses(s, key), "the box takes text": await s.door.order("fill", { text: "x" }).catch(String) };
  await fork("under the sheet", "play:aside Again?");
  out["the sheet of /btw"]["a fork under it"] = await forked("under the sheet");
  s.press(KEYS.esc);
  await pause(800);
  out["the sheet of /btw"].after = { "rows added": size() - rows, screen: lines(10) };
  await s.door.order("fill", { text: "" });

  const slow = s.note("sent");
  await s.type("play:slow");
  await s.after(slow, (e) => e.what === "mod.piece" && e.kind === "text", 10000, "the answer to begin");
  await pause(1000);
  await fork("while it writes", "play:aside What do you do?");
  out["while it writes"] = { ...(await forked("while it writes")), sent: asked("aside"), "it still writes": s.file.status };
  await s.idle(slow, 40000);
  out["while it writes"]["its own answer came whole"] = s.events.filter((e) => e.at >= slow.at && e.what === "mod.turn.complete").map((e) => ({ reason: e.reason, aborted: e.aborted }));

  const ask = s.note("sent");
  await s.type("play:ask");
  await s.after(ask, (e) => e.what === "file" && e.status === "waiting", 15000, "the question");
  await fork("under a question", "play:aside What do you want?");
  out["under a question"] = { ...(await forked("under a question")), "the question still stands": s.file.status, sent: asked("aside") };
  s.press(KEYS.esc);
  await pause(1500);

  await fork("a", "play:late One?");
  await fork("b", "play:aside Two?");
  await fork("c", "play:fails Three?");
  out["three at once"] = { b: await forked("b"), c: await forked("c"), a: await forked("a") };
  const cost = await s.door.order("usage").catch(String);
  out["the cost Claude shows"] = cost?.cost ?? cost;
  await s.type("play:hello");
  await pause(3000);
  out["the talk after it"] = model.requests.filter((r) => r.main && r.name === "hello").at(-1).body.messages.map((m) => `${m.role}: ${JSON.stringify(m.content).slice(0, 90)}`);
  await s.end();
}
