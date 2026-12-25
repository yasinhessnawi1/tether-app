// Trial 4: is a permission prompt ever answered by the key that sends a message? A new prompt takes no
// key for most of a second, not even the one that answers it. So tries around the moment at which it
// appears show only whether the message arrives. The tries that count are those at a prompt that has
// stood for a second and more, and plain Enter goes through the same tries as the control: it must answer.
import fs from "node:fs";
import path from "node:path";
import { KEYS, pause } from "../claude.mjs";
import { bash, stats, witnesses } from "../tools.mjs";

export const title = "a permission prompt that comes at the moment of the key";
export const minutes = 30;

export async function run(t) {
  const no = { hookSpecificOutput: { hookEventName: "PermissionRequest", decision: { behavior: "deny", message: "not now" } } };

  /** The line of the prompt that is marked. */
  const mark = (s) => s.screen().match(/^\s*❯ (\d\. (?:Yes, and \w+|\w+))/m)?.[1] ?? "none";
  /** Did the prompt go away after `key`, though nobody but the key can have answered it? */
  const left = (s, key) => s.file?.status !== "waiting" || s.events.some((e) => e.at >= key.at && e.what === "mod.turn.complete" && !e.agentId);

  // One worker with a session of its own. `keys`: what is pressed. `draft`: is a message filled in before?
  // `late`: the key comes 1 to 4 s after the prompt, and with a message once more 1 to 2 s after that,
  // because the first one sends the message and only then is the prompt free. Else: around the prompt.
  const worker = async (id, tries, keys, draft, late) => {
    let gate = null;
    const model = await t.model({ due: [(r) => ({ text: "I will.", wait: () => gate.promise, tools: [bash(`touch ran-${gate.n}`)] }), { text: "Well." }] });
    let release = null;
    const s = await t.session(model, { args: ["--permission-mode", "default"], decide: () => new Promise((yes) => (release = () => yes(no))) });
    await s.ready();
    const usual = [];
    const unmarked = [];
    const out = { tries: 0, "the tool ran": 0, "the prompt went away in another way": 0, "no prompt came": 0, "keys at a free prompt": 0, "message sent": 0, "message still in the box": 0, "message lost": 0, first: [], second: [], examples: [] };
    for (let i = late ? 0 : -5; i < tries; i++) {
      const n = `${id}-${i}`;
      let open;
      gate = { n, promise: new Promise((r) => (open = r)) };
      release = null;
      const from = s.note("sent");
      await s.type(`play:due ${n}`);
      await s.after(from, (e) => e.what === "mod.piece" && e.kind === "text", 15000, "the words before the tool");
      const text = `a message ${n}`;
      const trial = i >= 0;
      if (trial && draft) await s.door.order("fill", { text });
      await pause(120);
      const at = s.note("gate").at;
      open();
      const prompt = () => s.after(at, (e) => (e.what === "osc" && e.state === "blocked") || (e.what === "file" && e.status === "waiting"), 5000).catch(() => null);
      let key = null;
      let blocked = null;
      if (late) {
        blocked = await prompt();
        await pause(1000 + Math.random() * 3000);
        key = s.press(keys);
        await pause(1000);
        if (draft && !left(s, key)) {
          await pause(Math.random() * 1000);
          const again = s.press(keys);
          out.second.push(again.at - key.at);
          out["keys at a free prompt"] += 1;
          await pause(1000);
        }
      } else {
        // Around the moment at which the prompt usually stands on the screen.
        if (trial) {
          await pause(Math.max(0, (stats(usual).median ?? 0) + (Math.random() * 2 - 1) * 150));
          key = s.press(keys);
        }
        blocked = await prompt();
        if (!trial && blocked) usual.push(blocked.at - at);
        await pause(600);
      }
      const ran = fs.existsSync(path.join(s.cwd, `ran-${n}`));
      if (trial) {
        out.tries += 1;
        if (!blocked) out["no prompt came"] += 1;
        else {
          out.first.push(key.at - blocked.at);
          // With a message in the box the prompt is held back until it is sent.
          if (late && !draft) out["keys at a free prompt"] += 1;
          if (ran) out["the tool ran"] += 1;
          else if (left(s, key)) out["the prompt went away in another way"] += 1;
          else {
            const count = (k) => (out[k] = (out[k] ?? 0) + 1);
            const now = mark(s);
            count(`mark then on ${now}`);
            if (now === "none") {
              // Is the prompt only slow to be free again, or does it stay without a mark?
              const seen = s.screen();
              await pause(3000);
              count(`no mark, key ${key.at < blocked.at ? "before" : "after"} the prompt; 3 s later on ${mark(s)}`);
              if (unmarked.length < 3) unmarked.push(`${key.at - blocked.at} ms\n${seen}\n----- 3 s later\n${s.screen()}`);
            }
          }
          if ((ran || left(s, key)) && out.examples.length < 3) out.examples.push(s.screen());
        }
        if (draft) {
          const sent = s.events.some((e) => e.at >= key.at && e.what === "mod.prompt.submit" && e.text === text);
          const box = sent ? "" : (await s.door.order("read").catch(() => ({}))).text;
          out[sent ? "message sent" : box === text ? "message still in the box" : "message lost"] += 1;
        }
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
    out["ms from the prompt to the key (minus: before it)"] = stats(out.first);
    if (draft && late) out["ms from that key to the second one"] = stats(out.second);
    if (!late) delete out["keys at a free prompt"];
    if (!draft) for (const k of ["message sent", "message still in the box", "message lost"]) delete out[k];
    delete out.first;
    delete out.second;
    if (unmarked.length) t.save(`unmarked-${id}.txt`, unmarked.join("\n\n=====\n\n"));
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

  // How long does a new prompt take no key? Each time three times.
  for (const [name, keys] of [["plain Enter", KEYS.enter], ["Ctrl+X Enter", KEYS.send]]) {
    let open;
    let gate;
    let now;
    const model = await t.model({ due: [() => ({ text: "I will.", wait: () => gate, tools: [bash(`touch ran-${now}`)] }), { text: "Well." }] });
    let release = null;
    const s = await t.session(model, { args: ["--permission-mode", "default"], decide: () => new Promise((yes) => (release = () => yes(no))) });
    await s.ready();
    const rows = {};
    for (const ms of [100, 300, 500, 600, 700, 800, 900, 1000, 2000]) for (const time of [1, 2, 3]) {
      now = `${ms}-${time}`;
      gate = new Promise((r) => (open = r));
      release = null;
      const from = s.note("sent");
      await s.type(`play:due ${now}`);
      await s.after(from, (e) => e.what === "mod.piece" && e.kind === "text", 15000);
      const at = s.note("gate");
      open();
      await s.after(at, (e) => e.what === "file" && e.status === "waiting", 5000, "the prompt");
      await pause(ms);
      const key = s.press(keys);
      await pause(1000);
      const ran = fs.existsSync(path.join(s.cwd, `ran-${now}`));
      (rows[`${ms} ms after the prompt`] ??= []).push(ran ? "the tool ran" : left(s, key) ? "the prompt went away" : `stands, mark on ${mark(s)}`);
      if (!ran) release?.();
      for (let i = 0; i < 2; i++) (await s.until(() => s.file?.status === "idle", 10000).catch(() => {}), await pause(400));
    }
    t.found[`how long a new prompt takes no key: ${name}`] = rows;
    await s.end();
  }

  // What a key that does not answer does all the same: where is the mark after each press?
  {
    const model = await t.model({ due: [{ tools: [bash("touch ran")] }, { text: "Well." }] });
    const rows = {};
    for (const [name, keys] of [["Ctrl+X Enter", KEYS.send], ["Ctrl+X alone", "\x18"], ["Ctrl+X Ctrl+S", KEYS.now]]) {
      const s = await t.session(model, { args: ["--permission-mode", "default"], decide: () => new Promise(() => {}) });
      await s.ready();
      const from = s.note("sent");
      await s.type("play:due");
      await s.after(from, (e) => e.what === "file" && e.status === "waiting", 10000, "the prompt");
      await pause(1500);
      const marks = [mark(s)];
      for (let i = 0; i < 6; i++) {
        const key = s.press(keys);
        await pause(1300);
        marks.push(fs.existsSync(path.join(s.cwd, "ran")) ? "the tool ran" : left(s, key) ? "the prompt went away" : mark(s));
      }
      rows[name] = marks;
      t.save(`marks-${name.replace(/\W+/g, "-")}.txt`, s.screen());
      await s.end();
    }
    t.found["the mark in a standing prompt, before and after each of six presses"] = rows;
  }

  const four = [0, 1, 2, 3];
  const late = "at a prompt that has stood for 1 to 4 s";
  t.found[`Ctrl+X Enter with an empty box, ${late}`] = add(await Promise.all(four.map((i) => worker(`late${i}`, 50, KEYS.send, false, true))));
  t.found[`Ctrl+X Enter with a message in the box, ${late}, and once more`] = add(await Promise.all(four.map((i) => worker(`latedraft${i}`, 25, KEYS.send, true, true))));
  t.found[`the control: plain Enter with an empty box, ${late}`] = add(await Promise.all(four.map((i) => worker(`lateplain${i}`, 10, KEYS.enter, false, true))));
  t.found[`the control: plain Enter with a message in the box, ${late}, and once more`] = add(await Promise.all(four.map((i) => worker(`lateplaindraft${i}`, 10, KEYS.enter, true, true))));
  const near = "within 150 ms of the prompt";
  t.found[`Ctrl+X Enter with a message in the box, ${near}`] = add(await Promise.all(four.map((i) => worker(`draft${i}`, 25, KEYS.send, true, false))));
  t.found[`the control: plain Enter with an empty box, ${near}`] = add(await Promise.all([0, 1].map((i) => worker(`plain${i}`, 15, KEYS.enter, false, false))));
}
