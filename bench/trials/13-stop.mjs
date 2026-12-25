// Trial 13: does the answer stop, once and without leaving Claude? With Esc, with another key for it,
// and with Ctrl+C under vim keys.
import fs from "node:fs";
import path from "node:path";
import { KEYS, pause } from "../claude.mjs";
import { bash, line, witnesses } from "../tools.mjs";

export const title = "stopping an answer";
export const minutes = 10;

const WAYS = {
  "Esc": { key: KEYS.esc },
  "Ctrl+G, bound to chat:cancel": { key: "\x07", keys: { bindings: [{ context: "Chat", bindings: { "ctrl+g": "chat:cancel", escape: null } }] } },
  "Esc when chat:cancel has another key": { key: KEYS.esc, keys: { bindings: [{ context: "Chat", bindings: { "ctrl+g": "chat:cancel", escape: null } }] } },
  "Ctrl+C under vim keys": { key: KEYS.ctrlC, settings: { editorMode: "vim" } },
  "Esc under vim keys": { key: KEYS.esc, settings: { editorMode: "vim" } },
};

export async function run(t) {
  const model = await t.model({
    talk: [{ text: "word ".repeat(400), pieces: 400, gap: 40 }],
    tool: [{ text: "It runs.", tools: [bash("sleep 20")] }, { text: "Slept." }],
    think: [{ before: 15000, text: "Late." }],
  });
  for (const [way, how] of Object.entries(WAYS)) {
    const found = (t.found[way] = {});
    for (const play of ["talk", "tool", "think"]) {
      const before = (s) => {
        fs.mkdirSync(path.join(s.home, ".claude"), { recursive: true });
        if (how.keys) fs.writeFileSync(path.join(s.home, ".claude", "keybindings.json"), JSON.stringify(how.keys));
      };
      const s = await t.session(model, { before, settings: how.settings, args: ["--permission-mode", "default", "--allowed-tools", "Bash(sleep:*)"] });
      await s.ready();
      const from = s.note("sent");
      await s.type(`play:${play}`);
      await s.after(from, (e) => e.what === "model.asked" && e.main, 10000, "the question to the model");
      await pause(2500);
      const key = s.press(how.key);
      const end = await s.after(key, (e) => e.what === "mod.turn.complete", 4000).catch(() => null);
      const file = await s.after(key, (e) => e.what === "file" && e.status === "idle", 4000).catch(() => null);
      await pause(1000);
      t.save(`${way.replace(/\W+/g, "-")}-${play}.txt`, s.screen());
      found[play] = {
        stopped: !!end, "ms to turn.complete": end && end.made - key.at, "ms to idle in the session file": file && file.at - key.at, reason: end?.reason, "session.stop": s.events.filter((e) => e.at >= key.at && e.what === "mod.session.stop").length,
        "Claude still runs": !s.over, box: s.over ? null : (await s.door.order("read").catch(() => ({}))).text,
        rows: s.events.filter((e) => e.at >= key.at && e.what === "row").map((e) => `${e.type}: ${JSON.stringify(e.row.message?.content ?? e.row.content ?? "").slice(0, 140)}`),
        says: witnesses(s, key), line: line(s, key, ["mod.turn.complete", "exit"]),
      };
      await s.end();
    }
  }
  // Pressed at the prompt, where nothing answers: what a late key does.
  const s = await t.session(model, {});
  await s.ready();
  for (const [name, keys] of [["one Esc at an empty prompt", [KEYS.esc]], ["two Esc at an empty prompt", [KEYS.esc, KEYS.esc]], ["one Ctrl+C at an empty prompt", [KEYS.ctrlC]]]) {
    const from = s.note("late");
    for (const k of keys) (s.press(k), await pause(120));
    await pause(900);
    t.save(`late-${name.replace(/\W+/g, "-")}.txt`, s.screen());
    t.found[name] = { says: witnesses(s, from), "Claude still runs": !s.over, "last lines": s.screen().split("\n").slice(-6) };
    if (keys.length > 1) (s.press(KEYS.esc), await pause(3000));
  }
}
