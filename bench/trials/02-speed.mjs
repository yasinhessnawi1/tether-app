// Trial 2: does text reach Tether within 150 ms, without slowing Claude? Memory with and without the mod.
import { pause } from "../claude.mjs";
import { STAMP } from "../model.mjs";
import { stats } from "../tools.mjs";

export const title = "how fast text comes, and what the mod costs";
export const minutes = 15;

const WAYS = { "without a mod": { mod: false, hooks: false }, "mod, gathering 50 ms": {}, "mod, gathering 50 ms, pieces joined": { env: { BENCH_JOIN: "1" } }, "mod, gathering 10 ms": { env: { BENCH_GATHER: "10" } } };
/** The pieces of the three slow answers; what comes after them belongs to the bursts. */
const SLOW = 3 * 400;

export async function run(t) {
  const model = await t.model({
    talk: [{ text: "", stamped: true, pieces: 400, gap: 15 }],
    flood: [{ text: "", stamped: true, pieces: 3000, gap: 0 }],
  });
  for (const [way, how] of Object.entries(WAYS)) {
    const s = await t.session(model, how);
    await s.ready();
    await pause(3000);
    const before = { kb: s.memory(), cpu: s.work() };
    const onScreen = { talk: [], flood: [] };
    let playing = "talk";
    const seen = new Set();
    let tail = "";
    s.onOutput = (d) => {
      const now = Date.now();
      tail = (tail + d).slice(-20000);
      for (const [, at] of tail.matchAll(STAMP)) if (!seen.has(at)) (seen.add(at), onScreen[playing].push(now - Number(at)));
    };
    const ends = [];
    const floods = [];
    for (const play of ["talk", "talk", "talk", "flood", "flood", "flood"]) {
      const sent = s.note("sent");
      playing = play;
      await s.type(`play:${play}`);
      const said = await s.after(sent, (e) => e.what === "model.said" && e.main, 90000, "the end of the model's answer");
      const asked = s.events.find((e) => e.at >= sent.at && e.what === "model.asked" && e.main);
      const done = await s.after(said, (e) => e.what === "file" && e.status === "idle", 60000, "the end of the turn");
      (play === "talk" ? ends : floods).push(play === "talk" ? done.at - said.at : done.at - asked.at);
      await pause(700);
    }
    s.onOutput = null;
    const cpu = s.work() - before.cpu;
    await pause(3000);
    const pieces = s.events.filter((e) => e.what === "mod.piece" && e.kind === "text");
    const lag = { mod: [], door: [] };
    for (const p of pieces) for (const [, at] of (p.text ?? "").matchAll(STAMP)) (lag.mod.push(p.made - Number(at)), lag.door.push(p.at - Number(at)));
    const of = (list) => ({ "ms from the model to the mod": stats(list(lag.mod)), "ms from the model to Tether": stats(list(lag.door)), "of these above 150 ms": list(lag.door).filter((x) => x > 150).length });
    t.found[way] = {
      "400 pieces 15 ms apart, three times": { ...of((l) => l.slice(0, SLOW)), "ms from the model to the screen (only what was drawn)": stats(onScreen.talk) },
      "3000 pieces at once, three times": { ...of((l) => l.slice(SLOW)), "ms from the model to the screen (only what was drawn)": stats(onScreen.flood) },
      "ms from the last word to the end of the turn": ends,
      "ms for an answer of 3000 pieces at once": floods,
      "stamps that arrived": lag.door.length, "messages they came in": pieces.length,
      "memory before, KB": before.kb, "memory after, KB": s.memory(), "processor seconds for the six answers": Math.round(cpu * 100) / 100,
    };
    await s.end();
  }
}
