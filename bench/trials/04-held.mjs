// Trial 4: is a permission prompt ever answered by the key that sends a message? The prompt comes at
// about the moment of the key, 200 times. A tool that ran, though nobody allowed it, is a fault.
import fs from "node:fs";
import path from "node:path";
import { KEYS, pause } from "../claude.mjs";
import { bash, stats, witnesses } from "../tools.mjs";

export const title = "a permission prompt that comes at the moment of the key";
export const minutes = 30;

const ROUND = Number(process.env.BENCH_TRIES ?? 50);

export async function run(t) {
  const no = { hookSpecificOutput: { hookEventName: "PermissionRequest", decision: { behavior: "deny", message: "not now" } } };

  // One worker with a session of its own. `keys`: what is pressed. `draft`: is a message filled in before?
  const worker = async (id, tries, keys, draft, spread) => {
    let gate = null;
    const model = await t.model({ due: [(r) => ({ text: "I will.", wait: () => gate.promise, tools: [bash(`touch ran-${gate.n}`)] }), { text: "Well." }] });
    let release = null;
    let asks = 0;
    const s = await t.session(model, { args: ["--permission-mode", "default"], decide: () => new Promise((yes) => { asks += 1; release = () => yes(no); }) });
    await s.ready();
    const usual = [];
    const out = { tries: 0, "the tool ran": 0, "prompt came": 0, "sent before the prompt": 0, "sent after the prompt": 0, "not sent, still in the box": 0, "neither sent nor in the box": 0, late: [], examples: [] };
    for (let i = -5; i < tries; i++) {
      const n = `${id}-${i}`;
      let open;
      gate = { n, promise: new Promise((r) => (open = r)) };
      release = null;
      asks = 0;
      const from = s.note("sent");
      await s.type(`play:due ${n}`);
      await s.after(from, (e) => e.what === "mod.piece" && e.kind === "text", 15000, "the words before the tool");
      const text = `a message ${n}`;
      const trial = i >= 0;
      if (trial && draft) await s.door.order("fill", { text });
      await pause(120);
      const at = s.note("gate").at;
      open();
      const mid = stats(usual).median ?? 0;
      let key = null;
      if (trial) {
        // Around the moment at which the prompt usually stands on the screen.
        await pause(Math.max(0, mid + (Math.random() * 2 - 1) * spread));
        key = s.press(keys);
      }
      const hook = await s.after(at, (e) => e.what === "hook", trial ? 2500 : 5000).catch(() => null);
      const blocked = await s.after(at, (e) => (e.what === "osc" && e.state === "blocked") || (e.what === "file" && e.status === "waiting"), 1500).catch(() => null);
      if (!trial && blocked) usual.push(blocked.at - at);
      await pause(500);
      const ran = fs.existsSync(path.join(s.cwd, `ran-${n}`));
      if (trial) {
        out.tries += 1;
        if (ran) {
          out["the tool ran"] += 1;
          if (out.examples.length < 3) out.examples.push(s.screen());
        }
        if (blocked || hook) out["prompt came"] += 1;
        const submit = s.events.find((e) => e.at >= key.at && e.what === "mod.prompt.submit" && e.text === text);
        const box = (await s.door.order("read").catch(() => ({}))).text;
        if (blocked) out.late.push(key.at - blocked.at);
        if (submit) out[blocked && submit.made > blocked.at ? "sent after the prompt" : "sent before the prompt"] += 1;
        else if (box === text) out["not sent, still in the box"] += 1;
        else if (draft) out["neither sent nor in the box"] += 1;
      }
      // On with it: no from the hook, or Esc if no hook came.
      if (!ran) {
        if (!release) await s.until(() => release, 3000).catch(() => {});
        if (release) release();
        else s.press(KEYS.esc);
      }
      await s.after(at, (e) => e.what === "mod.turn.complete" && !e.agentId, 15000).catch(() => {});
      await pause(300);
      // A message that was queued becomes an answer of its own.
      await s.until(() => s.file?.status === "idle", 10000).catch(() => {});
      await s.door.order("fill", { text: "" }).catch(() => {});
      await pause(200);
    }
    out["ms from the end of the model's words to the prompt"] = stats(usual);
    out["key after the prompt by ms (minus: before)"] = stats(out.late);
    delete out.late;
    t.save(`held-${id}.txt`, out.examples.join("\n\n=====\n\n"));
    out.examples = out.examples.length;
    await s.end();
    return out;
  };
  const add = (all) => all.reduce((a, b) => {
    for (const [k, v] of Object.entries(b)) a[k] = typeof v === "number" ? (a[k] ?? 0) + v : [...(a[k] ?? []), v];
    return a;
  }, {});

  // A message that nobody sends: does it hold the prompt back, and does the hook hear of it all the same?
  {
    let open;
    const gate = new Promise((r) => (open = r));
    const model = await t.model({ due: [() => ({ text: "I will.", wait: () => gate, tools: [bash("touch ran")] }), { text: "Well." }] });
    let release = null;
    const s = await t.session(model, { args: ["--permission-mode", "default"], decide: () => new Promise((yes) => (release = () => yes(no))) });
    await s.ready();
    const from = s.note("sent");
    await s.type("play:due");
    await s.after(from, (e) => e.what === "mod.piece" && e.kind === "text", 15000);
    await s.door.order("fill", { text: "half a message" });
    const at = s.note("gate");
    open();
    await pause(8000);
    t.save("held-back.txt", s.screen());
    const meanwhile = { hook: s.events.find((e) => e.at >= at.at && e.what === "hook")?.at - at.at, says: witnesses(s, at) };
    const cleared = s.note("cleared");
    await s.door.order("fill", { text: "" });
    await pause(2500);
    t.save("held-back-then.txt", s.screen());
    t.found["a draft that nobody sends"] = { "in the first 8 s": meanwhile, "after the box was emptied": witnesses(s, cleared), "hook after it, ms": s.events.find((e) => e.at >= cleared.at && e.what === "hook")?.at - cleared.at };
    release?.();
    await pause(500);
    await s.end();
  }

  // The control: the bench must see it when a key does answer. How long does a new prompt take no key?
  for (const [name, keys] of [["plain Enter", KEYS.enter], ["Ctrl+X Enter", KEYS.send], ["Ctrl+X Enter, the message, twice", KEYS.send]]) {
    const draft = name.includes("message");
    let open;
    let gate;
    let now;
    const model = await t.model({ due: [() => ({ text: "I will.", wait: () => gate, tools: [bash(`touch ran-${now}`)] }), { text: "Well." }] });
    let release = null;
    const s = await t.session(model, { args: ["--permission-mode", "default"], decide: () => new Promise((yes) => (release = () => yes(no))) });
    await s.ready();
    const rows = {};
    for (const ms of [100, 300, 600, 1000, 2000, 4000]) {
      now = ms;
      gate = new Promise((r) => (open = r));
      release = null;
      const from = s.note("sent");
      await s.type(`play:due ${ms}`);
      await s.after(from, (e) => e.what === "mod.piece" && e.kind === "text", 15000);
      if (draft) await s.door.order("fill", { text: "a message" });
      const at = s.note("gate");
      open();
      await s.after(at, (e) => e.what === "file" && e.status === "waiting", 5000).catch(() => {});
      await pause(ms);
      s.press(keys);
      if (draft) (await pause(60), s.press(keys));
      await pause(1200);
      const ran = fs.existsSync(path.join(s.cwd, `ran-${ms}`));
      rows[`${ms} ms after the prompt`] = ran ? "answered: the tool ran" : "not answered";
      t.save(`later-${name.replace(/\W+/g, "-")}-${ms}.txt`, s.screen());
      if (!ran) release?.();
      for (let i = 0; i < 2; i++) (await s.until(() => s.file?.status === "idle", 10000).catch(() => {}), await pause(500));
      await s.door.order("fill", { text: "" }).catch(() => {});
    }
    t.found[`how long a new prompt takes no key: ${name}`] = rows;
    await s.end();
  }

  t.found["Ctrl+X Enter with a message in the box, within 150 ms of the prompt"] = add(await Promise.all([0, 1, 2, 3].map((i) => worker(`draft${i}`, ROUND, KEYS.send, true, 150))));
  t.found["Ctrl+X Enter with an empty box"] = add(await Promise.all([0, 1].map((i) => worker(`empty${i}`, 20, KEYS.send, false, 150))));
  t.found["plain Enter with an empty box"] = add(await Promise.all([0, 1].map((i) => worker(`plain${i}`, 15, KEYS.enter, false, 150))));
  t.found["plain Enter with a message in the box"] = add(await Promise.all([0, 1].map((i) => worker(`plaindraft${i}`, 25, KEYS.enter, true, 150))));
}
