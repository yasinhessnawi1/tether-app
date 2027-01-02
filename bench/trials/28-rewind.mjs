// Trial 28: going back to an earlier prompt. What /rewind shows and does, and whether the two ways beside the screen
// do the same: files by a second, silent Claude Code (with a look that changes nothing), the talk by the mod.
import fs from "node:fs";
import path from "node:path";
import { createHash } from "node:crypto";
import { spawn } from "node:child_process";
import { BIN, KEYS, pause } from "../claude.mjs";
import { heard, witnesses } from "../tools.mjs";

export const title = "back to an earlier prompt: the files, the talk, both";
export const minutes = 16;

const sum = (f) => createHash("sha1").update(fs.readFileSync(f)).digest("hex").slice(0, 10);

/** Every file below a folder, with what it holds in short. */
function all(dir, out = {}, at = "") {
  for (const e of fs.existsSync(dir) ? fs.readdirSync(dir, { withFileTypes: true }) : []) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) all(p, out, `${at}${e.name}/`);
    else if (e.isFile()) try { out[at + e.name] = sum(p); } catch { /* gone */ }
  }
  return out;
}
const differs = (a, b) => [...new Set([...Object.keys(a), ...Object.keys(b)])].filter((k) => a[k] !== b[k]).map((k) => `${!(k in a) ? "new" : !(k in b) ? "gone" : "changed"} ${k}`);

async function talk(t) {
  let s = null;
  const at = (f) => path.join(s.cwd, f);
  const model = await t.model({
    one: [{ text: "First answer." }],
    two: [() => ({ tools: [{ name: "Read", input: { file_path: at("bed.txt") } }] }), () => ({ tools: [{ name: "Edit", input: { file_path: at("bed.txt"), old_string: "bean", new_string: "kale" } }, { name: "Write", input: { file_path: at("new.txt"), content: "made\nby Claude\n" } }] }), { text: "Second answer." }],
    three: [{ tools: [{ name: "Bash", input: { command: "echo more >> bed.txt; echo shell > shell.txt", description: "Adds" } }] }, { text: "Third answer." }],
    four: [{ text: "Fourth answer." }],
    five: [() => ({ tools: [{ name: "Edit", input: { file_path: at("bed.txt"), old_string: "bean", new_string: "leek" } }] }), { text: "Fifth answer." }],
  });
  s = await t.session(model, {
    args: ["--permission-mode", "acceptEdits", "--allowed-tools", "Bash,Read,Edit,Write"],
    before: (x) => {
      fs.writeFileSync(path.join(x.cwd, "bed.txt"), "bean\nrow\n");
      // The person's own hooks: does a second Claude Code run them?
      fs.mkdirSync(path.join(x.home, ".claude"), { recursive: true });
      const mark = (e) => [{ hooks: [{ type: "command", command: `echo ${e} >> own-hooks.log` }] }];
      fs.writeFileSync(path.join(x.home, ".claude", "settings.json"), JSON.stringify({ hooks: { SessionStart: mark("start"), SessionEnd: mark("end") } }));
    },
  });
  await s.ready();
  for (const p of ["one", "two", "three"]) {
    const from = s.note("sent");
    await s.type(`play:${p}`);
    await s.after(from, (e) => e.what === "model.said" && e.play === p && e.step === { one: 0, two: 2, three: 1 }[p], 20000, `the answer to ${p}`);
    await s.idle(from);
    await pause(500);
  }
  const rows = fs.readFileSync(s.transcript(), "utf8").trim().split("\n").map((l) => JSON.parse(l));
  const uuid = (p) => rows.find((r) => r.type === "user" && JSON.stringify(r.message?.content ?? "").includes(`play:${p}`))?.uuid;
  const files = () => Object.fromEntries(["bed.txt", "new.txt", "shell.txt", "own-hooks.log"].map((f) => [f, fs.existsSync(at(f)) ? fs.readFileSync(at(f), "utf8") : null]));
  const lines = (n = 32) => s.screen().split("\n").filter((l) => l.trim()).slice(-n);
  const box = () => s.door.order("read", {}).then((r) => r, String);
  return { s, model, rows, uuid, files, lines, box, at };
}

/** What a second Claude Code beside the open one says and leaves behind. */
async function second(x, args, { input, quiet = false, env = {} } = {}) {
  const { s, model } = x;
  const config = path.join(s.home, ".claude");
  const [before, work, asked, rows] = [all(config), x.files(), model.requests.length, s.events.length];
  const from = Date.now();
  const child = spawn(BIN, ["-p", "--resume", s.file.sessionId, ...(quiet ? ["--settings", '{"disableAllHooks":true}'] : []), ...args], { cwd: s.cwd, env: { ...s.env, CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING: "true", ...env }, windowsHide: true });
  let [said, wrong] = ["", ""];
  child.stdout.on("data", (d) => (said += d));
  child.stderr.on("data", (d) => (wrong += d));
  const over = new Promise((r) => child.on("close", (code) => r(code)));
  let first = null;
  if (input) {
    child.stdin.write(`${JSON.stringify(input)}\n`);
    for (const end = Date.now() + 25000; !said.includes('"control_response"') && Date.now() < end; ) await pause(20);
    first = Date.now() - from;
  }
  child.stdin.end();
  const code = await Promise.race([over, pause(25000).then(() => "it did not end")]);
  if (code === "it did not end") child.kill();
  await pause(300);
  return {
    code, "ms to its answer": first, "ms in all": Date.now() - from - 300, said: said.slice(0, 1800), wrong: wrong.slice(0, 600),
    "files of the project": differs(work, x.files()), "files of Claude": differs(before, all(config)), "requests to the model": model.requests.length - asked,
    "the open session noticed": s.events.slice(rows).filter((e) => !/^mod\.answer$/.test(e.what)).map((e) => e.what),
  };
}
const look = (id, dry = true) => ({ type: "control_request", request_id: "look1", request: { subtype: "rewind_files", user_message_id: id, dry_run: dry } });
const STREAM = ["--input-format", "stream-json", "--output-format", "stream-json", "--verbose"];

const LEAN = ["--no-session-persistence"];

/** Goes to a line of the menu, which stands below the talk: the last mark on the screen is its own. */
async function take(s, what) {
  for (let i = 0; i < 12; i++) {
    const rows = s.screen().split("\n").map((l) => l.trim());
    const top = rows.findLastIndex((l) => /^▔+$/.test(l));
    const mark = rows.findLastIndex((l) => l.startsWith("❯"));
    const want = rows.findIndex((l, n) => n > top && what.test(l));
    if (top < 0 || mark < top || want < 0) throw new Error(`no line like ${what} in the menu\n${s.screen()}`);
    if (want === mark) return s.press(KEYS.enter);
    s.press(want > mark ? KEYS.down : KEYS.up);
    await pause(150);
  }
  throw new Error(`could not reach ${what}\n${s.screen()}`);
}

/** Opens /rewind and takes the prompt and the line that are wanted, with a picture of each step. */
async function menu(x, out, prompt, choice) {
  const { s, lines } = x;
  await s.door.order("fill", { text: "/rewind" });
  const key = s.press(KEYS.send);
  await s.after(key, (e) => e.what === "file" && e.status === "waiting", 8000, "the menu");
  await s.still(400, 2000);
  out["the list"] = lines();
  await take(s, new RegExp(prompt));
  await s.still(500, 3000);
  out["the choices"] = lines();
  if (!choice) return void (s.press(KEYS.esc), await pause(600), s.press(KEYS.esc), await pause(600));
  await take(s, choice);
  await pause(2500);
  out["the screen after it"] = lines();
  out["the box"] = await x.box();
  out.witnesses = witnesses(s, key);
  out["the mod heard"] = s.events.filter((e) => e.at >= key.at && e.what.startsWith("mod.session.") && e.what !== "mod.session.state").map((e) => ({ what: e.what, e: JSON.stringify(e.e ?? "").slice(0, 700) }));
}

/** The next prompt after going back: what the model is told, and what the transcript holds then. */
async function next(x, out) {
  const { s, model } = x;
  await s.door.order("fill", { text: "play:five" });
  const from = s.press(KEYS.send);
  await s.after(from, (e) => e.what === "model.said" && e.play === "five" && e.step === 1, 15000, "the next answer").catch((e) => (out["the next answer"] = String(e).slice(0, 1200)));
  await pause(1000);
  out["the model hears"] = model.requests.filter((r) => r.main && r.name === "five").at(0)?.body.messages.map((m) => `${m.role}: ${JSON.stringify(m.content).slice(0, 160)}`);
  out["the edit after it"] = JSON.stringify(heard(model, "five")).slice(0, 500);
  out["files after the next prompt"] = x.files();
  out["its permission mode"] = await s.door.order("mode");
}

const CASES = {
  "the rows it keeps": async (x) => ({
    snapshots: x.rows.filter((r) => r.type === "file-history-snapshot").map((r) => JSON.stringify(r).slice(0, 900)),
    prompts: Object.fromEntries(["one", "two", "three"].map((p) => [p, x.uuid(p)])),
    kept: Object.keys(all(path.join(x.s.home, ".claude"))).filter((f) => f.startsWith("file-history")),
  }),
  "the look": async (x) => {
    const out = {};
    const id = x.uuid("two");
    out.two = await second(x, [...STREAM, ...LEAN], { input: look(id) });
    out["with nothing of the person's"] = await second(x, [...STREAM, ...LEAN, "--bare"], { input: look(id) });
    out["and without a key"] = await second(x, [...STREAM, ...LEAN, "--bare"], { input: look(id), env: { ANTHROPIC_API_KEY: "" } });
    fs.appendFileSync(x.at("bed.txt"), "the person's own line\n");
    out["after an own line"] = await second(x, [...STREAM, ...LEAN, "--bare"], { input: look(id) });
    fs.rmSync(x.at("new.txt"));
    out["after a file is gone"] = await second(x, [...STREAM, ...LEAN, "--bare"], { input: look(id) });
    out["and then in earnest"] = await second(x, [...STREAM, ...LEAN, "--bare"], { input: look(id, false) });
    out["the project then"] = x.files();
    out["the look again"] = await second(x, [...STREAM, ...LEAN, "--bare"], { input: look(id) });
    return out;
  },
  "the menu, both": async (x) => { const out = {}; await menu(x, out, "play:two", /Restore code and conversation/); out.files = x.files(); await next(x, out); return out; },
  "the menu, the talk": async (x) => { const out = {}; await menu(x, out, "play:two", /Restore conversation/); out.files = x.files(); await next(x, out); return out; },
  "the menu, the files": async (x) => { const out = {}; await menu(x, out, "play:two", /Restore code$/); out.files = x.files(); return out; },
  "the menu, the talk from the first": async (x) => { const out = {}; await menu(x, out, "play:one", /Restore conversation/); return out; },
  "the menu, nothing": async (x) => { const out = {}; await menu(x, out, "play:three", null); out.files = x.files(); out.after = x.lines(12); return out; },
  "beside the screen, files then talk": async (x) => {
    const out = {};
    out.files = await second(x, ["--rewind-files", x.uuid("two"), ...LEAN, "--bare"]);
    out["the project now"] = x.files();
    const from = x.s.note("load");
    out.load = await x.s.door.order("load", { session: x.s.file.sessionId, before: "play:two" });
    await pause(1500);
    out.screen = x.lines();
    out.box = await x.box();
    out.witnesses = witnesses(x.s, from);
    out["the same session"] = x.s.events.filter((e) => e.at >= from.at && e.what === "file").map((e) => e.session);
    await next(x, out);
    return out;
  },
  "the talk before the first prompt": async (x) => {
    const out = { load: await x.s.door.order("load", { session: x.s.file.sessionId, before: "play:one" }) };
    await pause(1000);
    out.screen = x.lines(14);
    return out;
  },
  "a draft in the box, and a dialog": async (x) => {
    const out = {};
    await x.s.door.order("fill", { text: "my own draft" });
    out.load = await x.s.door.order("load", { session: x.s.file.sessionId, before: "play:three" });
    await pause(1000);
    out["the box"] = await x.box();
    await x.s.door.order("fill", { text: "/model" });
    x.s.press(KEYS.send);
    await pause(1500);
    out["under a dialog"] = await x.s.door.order("load", { session: x.s.file.sessionId, before: "play:two" });
    return out;
  },
};

export async function run(t) {
  for (const [name, f] of Object.entries(CASES)) {
    let x = null;
    try {
      x = await talk(t);
      t.found[name] = await f(x);
    } catch (e) {
      t.found[name] = { fault: String(e?.stack ?? e).slice(0, 3000) };
    }
    if (x) { x.s.press(KEYS.esc); await pause(200); await x.s.end(); }
  }
}
