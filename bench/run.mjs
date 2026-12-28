// node bench/run.mjs [trial ...]   plays trials with the real Claude Code and writes what came of them to bench/out/
// BENCH_AS names the folder in there, when one trial is played twice.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { HERE, Session, version } from "./claude.mjs";
import { Model } from "./model.mjs";

const OUT = path.join(HERE, "out");
const all = fs.readdirSync(path.join(HERE, "trials")).filter((f) => f.endsWith(".mjs")).map((f) => f.slice(0, -4)).sort();
const onlyNamed = (name) => /^export const onlyNamed = true/m.test(fs.readFileSync(path.join(HERE, "trials", `${name}.mjs`), "utf8"));
const wanted = process.argv.slice(2).length ? process.argv.slice(2) : all.filter((name) => !onlyNamed(name));
fs.mkdirSync(OUT, { recursive: true });
const what = { version: version(), system: `${process.platform} ${os.release()} ${process.arch}`, cpus: os.cpus().length };
console.log(what);
// Short, because a socket's path may have about 100 letters.
const base = fs.realpathSync.native(fs.mkdtempSync(path.join(process.platform === "win32" ? os.tmpdir() : "/tmp", "b-")));
let failed = 0;

/** The cases that a trial could not play and went on without. An answer that is not the wished one is no fault. */
function faults(found, at = "") {
  if (!found || typeof found !== "object") return [];
  return Object.entries(found).flatMap(([k, v]) => (k === "fault" && v ? [`${at || "?"}: ${String(v).split("\n")[0]}`] : faults(v, at ? `${at} / ${k}` : k)));
}

for (const name of wanted) {
  const trial = await import(`./trials/${name}.mjs`);
  const sessions = [];
  const models = [];
  let n = 0;
  const dir = path.join(OUT, process.env.BENCH_AS ?? name);
  fs.mkdirSync(dir, { recursive: true });
  const t = {
    dir,
    /** What was found; the last word on a trial. */
    found: {},
    save: (file, text) => fs.writeFileSync(path.join(dir, file), typeof text === "string" ? text : JSON.stringify(text, null, 1)),
    async model(plays) {
      const m = new Model(plays, (what, more) => m.sessions.forEach((s) => s.note(what, more)));
      m.sessions = [];
      await m.open();
      models.push(m);
      return m;
    },
    /** A session of its own; `root` to go on in the home of another. */
    async session(model, o = {}) {
      const s = new Session({ root: o.root ?? path.join(base, `${name}${n++}`), model: model.url, ...o });
      sessions.push(s);
      model.sessions.push(s);
      return s.start();
    },
  };
  console.log(`\n--- ${name}: ${trial.title}`);
  const from = Date.now();
  let fault = null;
  const limit = setTimeout(() => {
    console.log("  this trial takes too long and is given up");
    finish("too long");
    process.exit(1);
  }, trial.minutes ? trial.minutes * 60000 : 300000);
  const finish = (fault) => {
    sessions.forEach((s, i) => {
      try {
        t.save(`events-${i}.jsonl`, s.events.map((e) => JSON.stringify(e.what === "row" ? { ...e, row: undefined } : e)).join("\n"));
        t.save(`screen-${i}.txt`, s.screen());
        const at = s.transcript();
        if (at) fs.copyFileSync(at, path.join(dir, `transcript-${i}.jsonl`));
      } catch (e) { console.log(`  not saved: ${e}`); }
    });
    t.save("found.json", { ...what, trial: name, title: trial.title, seconds: Math.round((Date.now() - from) / 1000), fault, found: t.found });
  };
  try {
    await trial.run(t);
  } catch (e) {
    fault = String(e?.stack ?? e);
    failed += 1;
    console.log(`  FAULT ${fault}`);
  }
  clearTimeout(limit);
  const cases = faults(t.found);
  if (cases.length) {
    if (!fault) failed += 1;
    fault = [fault, `${cases.length} cases could not be played:`, ...cases].filter(Boolean).join("\n");
    console.log(`  FAULT ${fault}`);
  }
  finish(fault);
  console.log(JSON.stringify(t.found, null, 1));
  for (const s of sessions) await s.end().catch(() => {});
  for (const m of models) m.close();
}
process.exit(failed ? 1 : 0);
