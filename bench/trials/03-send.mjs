// Trial 3: do filling the box and Ctrl+X Enter arrive as the person's own words?
import fs from "node:fs";
import path from "node:path";
import { KEYS, pasted, pause } from "../claude.mjs";
import { heard } from "../tools.mjs";

export const title = "filling the box and Ctrl+X Enter, against pasting and Enter";
export const minutes = 12;

// One red dot.
const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAoAAAAKCAYAAACNMs+9AAAAFUlEQVR42mP8z8BQz0AEYBxVSF+FABJADveWkH6oAAAAAElFTkSuQmCC";

export async function run(t) {
  const plays = {};
  for (const n of ["line", "lines", "long", "file", "picture", "working", "after"]) plays[n] = [{ text: "Read." }];
  plays.slow = [{ text: "Working.", tools: [{ name: "Bash", input: { command: "sleep 4", description: "Waits" } }] }, { text: "Slow is over." }];
  const model = await t.model(plays);
  const s = await t.session(model, { args: ["--permission-mode", "default", "--allowed-tools", "Bash(sleep:*)"] });
  fs.writeFileSync(path.join(s.cwd, "notes.md"), "# Notes\nThe word is heron.\n");
  const picture = path.join(s.cwd, "dot.png");
  fs.writeFileSync(picture, Buffer.from(PNG, "base64"));
  await s.ready();

  const texts = {
    line: "play:line one line, with ünïcode and a \"quote\"",
    lines: `play:lines\n${Array.from({ length: 39 }, (_, i) => `line ${i + 2} of forty`).join("\n")}`,
    long: `play:long ${"a long sentence without any end ".repeat(60)}`,
    file: "play:file what is the word in @notes.md",
    picture: `play:picture what is on ${picture} here`,
  };
  const shape = (content) => (typeof content === "string" ? [content] : content.map((b) => (b.type === "text" ? b.text : `[${b.type}]`))).filter((x) => !x.startsWith("<system-reminder>\nAs you"));

  const send = async (how, name, text) => {
    const from = s.note("sent");
    let fill = null;
    let box = null;
    if (how === "fill") {
      fill = await s.door.order("fill", { text });
      box = await s.door.order("read");
    } else if (how === "paste") {
      s.press(pasted(text));
      await pause(400);
      box = await s.door.order("read");
    } else if (how === "paste the path, fill the rest") {
      s.press(pasted(picture));
      await pause(1200);
      fill = await s.door.order("fill", { text: ` play:${name} what is on it`, mode: "append" });
      box = await s.door.order("read");
    }
    const shown = await s.still(200, 1500);
    const key = s.press(how === "paste" ? KEYS.enter : KEYS.send);
    const proof = await s.after(key, (e) => e.what === "mod.prompt.submit", 6000, "prompt.submit").catch(() => null);
    const out = { filled: fill?.isFilled, "box read back is the text": box?.text === text };
    if (!out["box read back is the text"]) out.box = box?.text?.slice(0, 160);
    if (!proof) {
      t.save(`${how}-${name}-unsent.txt`, shown);
      await s.door.order("fill", { text: "" });
      return { ...out, sent: false };
    }
    await s.after(key, (e) => e.what === "mod.turn.complete", 20000, "the end of the turn");
    await s.idle(key).catch(() => {});
    Object.assign(out, { sent: true, origin: proof.origin?.kind, wait: proof.wait, "text unchanged": proof.text === text, attachments: proof.attachments, "ms from key to proof": proof.made - key.at });
    if (proof.text !== text) out.submitted = proof.text.slice(0, 200);
    out["the model read"] = shape(heard(model, name)).map((x) => (x.length > 330 ? `${x.slice(0, 200)} … ${x.slice(-120)}` : x));
    const row = s.events.find((e) => e.at >= from.at && e.what === "row" && e.type === "user" && JSON.stringify(e.row.message).includes(`play:${name}`));
    out["in the transcript"] = row && Object.fromEntries(Object.entries(row.row).filter(([k]) => !["message", "uuid", "parentUuid", "cwd", "sessionId", "timestamp", "gitBranch", "version", "slug"].includes(k)));
    return out;
  };
  for (const [name, text] of Object.entries(texts)) {
    for (const how of ["fill", "paste"]) t.found[`${name}, ${how}`] = await send(how, name, text).catch((e) => ({ fault: String(e).slice(0, 600) }));
  }
  t.found["picture, paste the path, fill the rest"] = await send("paste the path, fill the rest", "picture", "").catch((e) => ({ fault: String(e).slice(0, 600) }));

  // While a suggestion is open after @, plain Enter does not send.
  for (const [name, key] of [["Enter", KEYS.enter], ["Ctrl+X Enter", KEYS.send]]) {
    await s.door.order("fill", { text: "" });
    const from = s.note("typed");
    s.press("play:file look at @no");
    await pause(900);
    const open = s.screen();
    t.save(`suggestion-${name}.txt`, open);
    s.press(key);
    const proof = await s.after(from, (e) => e.what === "mod.prompt.submit", 2000).catch(() => null);
    t.found[`a suggestion is open, ${name}`] = { "suggestion on the screen": /notes\.md/.test(open), sent: !!proof, text: proof?.text, box: (await s.door.order("read")).text };
    if (proof) await s.after(from, (e) => e.what === "mod.turn.complete", 20000).catch(() => {});
    await pause(500);
  }
  await s.door.order("fill", { text: "" });

  // While Claude works.
  {
    const from = s.note("sent");
    await s.type("play:slow");
    await s.after(from, (e) => e.what === "model.said" && e.play === "slow", 10000);
    await pause(1200);
    const fill = await s.door.order("fill", { text: "please also look at the heron" });
    const key = s.press(KEYS.send);
    const proof = await s.after(key, (e) => e.what === "mod.prompt.submit", 6000).catch(() => null);
    await s.after(from, (e) => e.what === "mod.turn.complete", 20000);
    await pause(1500);
    const inTurn = model.requests.filter((r) => r.main && JSON.stringify(r.body.messages.at(-1)).includes("the heron"));
    t.found["while Claude works"] = {
      filled: fill.isFilled, sent: !!proof, "ms from key to proof": proof && proof.made - key.at, origin: proof?.origin?.kind, wait: proof?.wait, "in a running turn": !!proof?.turnId,
      "the model read it": inTurn.length ? { play: inTurn[0].name, step: inTurn[0].step, as: shape(inTurn[0].body.messages.at(-1).content).map((x) => x.slice(0, 500)) } : "never",
      rows: s.events.filter((e) => e.at >= from.at && e.what === "row").map((e) => `${e.type}${e.subtype ? `/${e.subtype}` : ""}${e.row.attachment ? `/${e.row.attachment.type}` : ""}${e.row.operation ? `/${e.row.operation}` : ""}`),
    };
  }

  // Commands: a built-in one that prints, one with a value, and a skill.
  for (const text of ["/context", "/effort high", "/simplify play:line"]) {
    const from = s.note("sent");
    await s.door.order("fill", { text });
    await pause(300);
    const key = s.press(KEYS.send);
    const ran = await s.after(key, (e) => e.what === "mod.command.run", 5000).catch(() => null);
    const done = ran && await s.after(ran, (e) => e.what === "mod.command.done", 8000).catch(() => null);
    await pause(2500);
    const submit = s.events.find((e) => e.at >= key.at && e.what === "mod.prompt.submit");
    t.save(`command${text.replace(/\W+/g, "-")}.txt`, s.screen());
    t.found[text] = {
      "command.run": ran && { command: ran.command, args: ran.args, origin: ran.origin?.kind, "ms from key": ran.made - key.at }, "what it printed": done?.text?.slice(0, 300),
      "prompt.submit": submit && { origin: submit.origin?.kind, command: submit.command },
      rows: s.events.filter((e) => e.at >= from.at && e.what === "row").map((e) => `${e.type}${e.subtype ? `/${e.subtype}` : ""}: ${String(e.row.content ?? e.row.message?.content?.[0]?.text ?? e.row.message?.content ?? "").slice(0, 120)}`),
    };
    s.press(KEYS.esc);
    await pause(600);
  }
}
