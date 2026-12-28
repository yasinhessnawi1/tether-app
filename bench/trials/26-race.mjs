// Trial 26: how fast does a dialog take a digit? One that comes just before or just after a permission or a question: does
// it answer? Does Tether's hook speak before the dialog is drawn? No rule of Tether rests on this; it only measures.
// Found with 2.1.358: an agent's dialog takes none in its first 100 ms, and always one after 250. The session's own takes it
// at once. A digit from before an agent's dialog stands in the box, and a digit in the first half second after the box was
// emptied goes there too.
import path from "node:path";
import { HERE, pause } from "../claude.mjs";
import { bash, stats } from "../tools.mjs";

export const title = "a digit just before and just after a dialog";
export const minutes = 28;
export const onlyNamed = true;

const question = (name) => ({ question: `Which ${name}?`, header: name, multiSelect: false, options: ["Heron", "Stork", "Crane"].map((label) => ({ label, description: `A ${label}` })) });

const SEEN = [0, 30, 100, 250, 500, 900, 1500].map((ms) => ["seen", ms]);
/** Before the dialog: from the moment the hook lets go (an agent), or from the model's last word (the session itself). */
const BEFORE = { hook: [-350, -250, -50, -5, 0, 15].map((ms) => ["let go", ms]), said: [0, 40, 80, 120, 160, 220].map((ms) => ["said", ms]) };
const RACES = {
  "an agent's command": { agent: true, does: (i) => bash(`touch made-${i}-`), is: (i) => new RegExp(`touch made-${i}-[\\s\\S]*proceed`) },
  "an agent's command, under a note": { agent: true, note: true, does: (i) => bash(`touch made-${i}-`), is: (i) => new RegExp(`touch made-${i}-[\\s\\S]*proceed`) },
  "the session's own command": { does: (i) => bash(`touch made-${i}-`), is: (i) => new RegExp(`touch made-${i}-[\\s\\S]*proceed`) },
  "the session's own question": { does: (i) => ({ name: "AskUserQuestion", input: { questions: [question(`bird ${i}-`)] } }), is: (i) => new RegExp(`Which bird ${i}-`) },
};

/** Many dialogs, one after the other, and a digit at another moment of each. */
async function race(t, name, out) {
  const k = RACES[name];
  const when = [...BEFORE[k.agent ? "hook" : "said"], ...SEEN];
  const N = when.length * 8;
  const steps = Array.from({ length: N }, (_, i) => ({ tools: [k.does(i)] }));
  const model = await t.model(k.agent ? { ask: [{ tools: [{ name: "Agent", input: { description: "Asks", prompt: "play:child", subagent_type: "general-purpose", run_in_background: true } }] }, { text: "It works." }], child: steps } : { ask: steps });
  const play = k.agent ? "child" : "ask";
  let n = -1;
  let pressed = 0;
  let early = 0;
  const press = () => (s.press("1"), (pressed = Date.now()));
  const s = await t.session(model, {
    plugins: k.note ? [path.join(HERE, "around")] : [], env: { BENCH_NOTE: "1" },
    args: ["--permission-mode", "default", "--allowed-tools", "Agent"],
    decide: async () => {
      const i = ++n;
      if (!k.agent) return null;
      // The screen is looked at all the while the hook thinks.
      const end = Date.now() + 1200 + (i % 3) * 300;
      while (Date.now() < end) (k.is(i).test(s.screen()) && early++), await pause(5);
      const [from, ms] = when[i % when.length];
      if (from === "let go" && ms < 0) (press(), await pause(-ms));
      return null;
    },
  });
  const rows = [];
  const drawn = [];
  const event = (what, i) => s.until(() => s.events.filter((e) => e.what === what && (what !== "model.said" || e.play === play))[i], 20000, `${what} ${i}`);
  const went = (i) => s.events.some((e) => e.what === "model.asked" && e.play === play && e.step === i + 1);
  try {
    await s.ready();
    await s.type("play:ask");
    for (let i = 0; i < N; i++) {
      const [from, ms] = when[i % when.length];
      const free = await event(k.agent ? "hook.answered" : "model.said", i);
      if (from === "said" || (from === "let go" && ms >= 0)) (await pause(free.at + ms - Date.now()), press());
      // One that was answered as soon as it came may never be seen here.
      const came = (await s.until(() => (k.is(i).test(s.screen()) ? "seen" : went(i) && "went"), 15000, `the dialog ${i}`)) === "seen" ? Date.now() : null;
      if (came) drawn.push(came - free.at);
      if (from === "seen" && came) (await pause(ms), press());
      await pause(Math.max(0, pressed + 1300 - Date.now()));
      const stands = () => k.is(i).test(s.screen());
      // Gone, and nobody says yet that it was answered: the answer is on its way. If it never comes, that is unknown.
      if (!went(i) && !stands()) await s.until(() => went(i) || stands(), 10000, "the answer").catch(() => {});
      const answered = went(i) ? true : stands() ? false : null;
      const at = answered === true && s.events.find((e) => e.what === "model.asked" && e.play === play && e.step === i + 1).at - pressed;
      rows.push({ when: `${from} ${ms}`, answered, at, "dialog after the key": came && came - pressed, note: s.events.filter((e) => e.what === "mod.pressed-note" && e.made >= pressed - 5).length });
      // A digit that came too early stands in the box, and with words there a dialog takes none. Emptied by a key, it takes
      // them again after more than half a second and less than one; the mod may not empty the box under a dialog.
      for (let j = 0; j < 5 && !went(i); j++) {
        await pause(1500);
        if (/Send or clear your message/.test(s.screen())) (s.press("\x15"), await pause(2000));
        // Only this one: the answer may be on its way, and the digit would then answer the next.
        if (!went(i) && stands()) s.press("1");
        await s.until(() => went(i), 4000, "the answer").catch(() => {});
      }
      if (!went(i)) throw new Error(`the dialog ${i} takes no digit any more\n${s.screen()}`);
      await s.door.order("fill", { text: "" }).catch(String);
    }
  } catch (e) {
    out.fault = String(e).slice(0, 2500);
  }
  out["looks that saw a dialog before the hook had let go"] = early;
  out["ms to the dialog"] = stats(drawn);
  out.keys = Object.fromEntries(when.map(([f, ms]) => {
    const r = rows.filter((x) => x.when === `${f} ${ms}`);
    return [`${f} ${ms}`, { tries: r.length, "came before the dialog": r.filter((x) => x["dialog after the key"] > 0).length, answered: r.filter((x) => x.answered).length, unknown: r.filter((x) => x.answered === null).length, "ms to the answer": stats(r.filter((x) => x.answered).map((x) => x.at)), "went to the note": r.filter((x) => x.note).length, "dialog after the key": stats(r.map((x) => x["dialog after the key"]).filter((x) => x !== null)) }];
  }));
  await s.end();
}

export async function run(t) {
  await Promise.all(Object.keys(RACES).map((name) => race(t, name, (t.found[name] = {}))));
}
