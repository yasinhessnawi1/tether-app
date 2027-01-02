// Trial 30: where the look before a rewind may say something else than what then happens: links, files that went or came
// since, somebody else's changes, a long talk, after /clear and after a compaction, and a worktree. For each case the
// look, everything on the disk before and after the real thing, and whether the two name the same files.
import fs from "node:fs";
import path from "node:path";
import { execFileSync, spawn } from "node:child_process";
import { BIN, KEYS, WINDOWS, pause } from "../claude.mjs";

export const title = "back to an earlier prompt, where the look could be wrong";
export const minutes = 40;

/** Everything below a folder: a link by where it leads, a file by what it holds and who may do what with it. */
function all(dir, out = {}, at = "") {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.name === ".git" || e.name === ".claude" || e.name === "own-hooks.log") continue;
    if (e.isSymbolicLink()) out[at + e.name] = `-> ${path.relative(dir, path.resolve(dir, fs.readlinkSync(p))).replaceAll("\\", "/")}`;
    else if (e.isDirectory()) all(p, out, `${at}${e.name}/`);
    else out[at + e.name] = `${(fs.statSync(p).mode & 0o777).toString(8)} ${JSON.stringify(fs.readFileSync(p, "utf8").slice(0, 80))}`;
  }
  return out;
}
const differs = (a, b) => [...new Set([...Object.keys(a), ...Object.keys(b)])].filter((k) => a[k] !== b[k]).sort().map((k) => ({ file: k, was: a[k] ?? "nothing", is: b[k] ?? "nothing" }));

/** Asks a second, silent Claude Code. */
async function second(s, session, id, dry) {
  const from = Date.now();
  const child = spawn(BIN, ["-p", "--resume", session, "--no-session-persistence", "--bare", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"], { cwd: s.cwd, env: { ...s.env, CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING: "true" }, windowsHide: true });
  let [said, wrong] = ["", ""];
  child.stdout.on("data", (d) => (said += d));
  child.stderr.on("data", (d) => (wrong += d));
  const over = new Promise((r) => child.on("close", r));
  child.stdin.on("error", () => {});
  child.stdin.write(`${JSON.stringify({ type: "control_request", request_id: "r1", request: { subtype: "rewind_files", user_message_id: id, dry_run: dry } })}\n`);
  for (const end = Date.now() + 30000; !said.includes('"control_response"') && child.exitCode === null && Date.now() < end; ) await pause(20);
  const ms = Date.now() - from;
  child.stdin.end();
  if ((await Promise.race([over, pause(20000).then(() => "late")])) === "late") child.kill();
  const row = said.split("\n").filter(Boolean).map((l) => { try { return JSON.parse(l); } catch { return {}; } }).find((r) => r.type === "control_response");
  return { ms, ...(row?.response?.response ?? { error: row?.response?.error ?? (wrong || said).slice(0, 500) }) };
}

const link = (to, at, kind = "file") => fs.symlinkSync(to, at, kind);
const put = (f, text) => fs.writeFileSync(f, text);
const edit = (file, from = "bean", to = "kale") => [{ name: "Read", input: { file_path: file } }, { name: "Edit", input: { file_path: file, old_string: from, new_string: to } }];

/** `before`: the project as it is. `does`: what Claude does after the prompt. `then`: what others do after that.
 *  `asks`: Claude Code asks first, and the trial says yes, as the person here would. */
const DISK = {
  "a link to a file inside": { before: (p) => { put(p.in("bed.txt"), "bean\n"); link(p.in("bed.txt"), p.in("link.txt")); }, does: (p) => edit(p.in("link.txt")) },
  "a link to a file outside": { before: (p) => { put(p.out("far.txt"), "bean\n"); link(p.out("far.txt"), p.in("link.txt")); }, does: (p) => edit(p.in("link.txt")) },
  "a linked folder outside": { before: (p) => { put(p.out("far.txt"), "bean\n"); link(p.out(""), p.in("shed"), "junction"); }, does: (p) => edit(p.in(path.join("shed", "far.txt"))), asks: true },
  "two names of one file": { before: (p) => { put(p.in("bed.txt"), "bean\n"); fs.linkSync(p.in("bed.txt"), p.out("twin.txt")); }, does: (p) => edit(p.in("bed.txt")) },
  "a file outside": { before: (p) => put(p.out("far.txt"), "bean\n"), does: (p) => edit(p.out("far.txt")) },
  "made by Claude, gone since": { does: (p) => [{ name: "Write", input: { file_path: p.in("new.txt"), content: "by Claude\n" } }], then: (p) => fs.rmSync(p.in("new.txt")) },
  "made by Claude, a link since": { before: (p) => put(p.out("far.txt"), "the person's\n"), does: (p) => [{ name: "Write", input: { file_path: p.in("new.txt"), content: "by Claude\n" } }], then: (p) => { fs.rmSync(p.in("new.txt")); link(p.out("far.txt"), p.in("new.txt")); } },
  "made by Claude, changed by somebody since": { does: (p) => [{ name: "Write", input: { file_path: p.in("new.txt"), content: "by Claude\n" } }], then: (p) => fs.appendFileSync(p.in("new.txt"), "by the person\n") },
  "edited, gone since": { before: (p) => put(p.in("bed.txt"), "bean\n"), does: (p) => edit(p.in("bed.txt")), then: (p) => fs.rmSync(p.in("bed.txt")) },
  "edited, a link since": { before: (p) => { put(p.in("bed.txt"), "bean\n"); put(p.out("far.txt"), "the person's\n"); }, does: (p) => edit(p.in("bed.txt")), then: (p) => { fs.rmSync(p.in("bed.txt")); link(p.out("far.txt"), p.in("bed.txt")); } },
  "edited, its folder a link since": { before: (p) => { fs.mkdirSync(p.in("shed")); put(p.in(path.join("shed", "bed.txt")), "bean\n"); put(p.out("bed.txt"), "the person's\n"); }, does: (p) => edit(p.in(path.join("shed", "bed.txt"))), then: (p) => { fs.rmSync(p.in("shed"), { recursive: true }); link(p.out(""), p.in("shed"), "junction"); } },
  "edited, a folder since": { before: (p) => put(p.in("bed.txt"), "bean\n"), does: (p) => edit(p.in("bed.txt")), then: (p) => { fs.rmSync(p.in("bed.txt")); fs.mkdirSync(p.in("bed.txt")); put(path.join(p.in("bed.txt"), "in.txt"), "the person's\n"); } },
  "edited, changed by somebody since": { before: (p) => put(p.in("bed.txt"), "bean\n"), does: (p) => edit(p.in("bed.txt")), then: (p) => fs.appendFileSync(p.in("bed.txt"), "by the person\n") },
  "edited, back by hand since": { before: (p) => put(p.in("bed.txt"), "bean\n"), does: (p) => edit(p.in("bed.txt")), then: (p) => put(p.in("bed.txt"), "bean\n") },
  "edited, may not be written since": { before: (p) => put(p.in("bed.txt"), "bean\n"), does: (p) => edit(p.in("bed.txt")), then: (p) => fs.chmodSync(p.in("bed.txt"), 0o444) },
  "a program": { before: (p) => { put(p.in("run.sh"), "bean\n"); fs.chmodSync(p.in("run.sh"), 0o755); }, does: (p) => edit(p.in("run.sh")) },
  "two of which one cannot be written": { before: (p) => { fs.mkdirSync(p.in("shut")); put(p.in("a.txt"), "bean\n"); put(p.in(path.join("shut", "b.txt")), "bean\n"); put(p.in("z.txt"), "bean\n"); }, does: (p) => [...edit(p.in("a.txt")), ...edit(p.in(path.join("shut", "b.txt"))), ...edit(p.in("z.txt"))], then: (p) => { fs.chmodSync(p.in(path.join("shut", "b.txt")), 0o444); fs.chmodSync(p.in("shut"), 0o555); }, after: (p) => fs.chmodSync(p.in("shut"), 0o755) },
};

async function stage(t, { before = () => {}, plays = () => ({}), cwd }) {
  let s = null;
  let p = null;
  const model = await t.model({ one: [{ text: "First answer." }], last: [{ text: "Last answer." }], ...plays(() => p) });
  s = await t.session(model, {
    args: ["--permission-mode", "acceptEdits", "--allowed-tools", "Bash,Read,Edit,Write"],
    before: (x) => {
      const out = path.join(x.root, "outside");
      fs.mkdirSync(out, { recursive: true });
      cwd?.(x);
      p = { in: (f) => path.join(x.cwd, f), out: (f) => path.join(out, f) };
      before(p);
    },
  });
  await s.ready();
  const says = async (play, last = 0, asks = false) => {
    const from = s.note("sent");
    await s.type(`play:${play}`);
    if (asks) {
      await s.until(() => /Do you want to make this edit[^]*❯ 1\. Yes\s*$/m.test(s.screen()), 30000, "the question before the edit, with Yes marked");
      await s.still();
      s.press(KEYS.enter);
    }
    await s.after(from, (e) => e.what === "model.said" && e.play === play && e.step >= last, 30000, `the answer to ${play}`);
    await s.idle(from);
    await pause(300);
  };
  const rows = (id) => fs.readFileSync(s.transcript(id), "utf8").trim().split("\n").map((l) => JSON.parse(l));
  const uuid = (play, id) => rows(id).findLast((r) => r.type === "user" && !r.isSidechain && new RegExp(`play:${play}\\b`).test(JSON.stringify(r.message?.content ?? "")))?.uuid;
  const disk = () => ({ ...Object.fromEntries(Object.entries(all(s.cwd)).map(([k, v]) => [`in ${k}`, v])), ...Object.fromEntries(Object.entries(all(p.out(""))).map(([k, v]) => [`out ${k}`, v])) });
  const names = (files) => (files ?? []).map((f) => {
    for (const [name, dir] of [["in", s.cwd], ["out", p.out("")]]) for (const d of [dir, fs.realpathSync(dir)]) {
      const at = path.relative(d, f);
      if (!at.startsWith("..") && !path.isAbsolute(at)) return `${name} ${at.replaceAll("\\", "/")}`;
    }
    return f;
  }).sort();
  /** The look, the real thing, and what differs between them. */
  const goes = async (id, session = s.file.sessionId) => {
    const was = disk();
    const look = await second(s, session, id, true);
    const still = differs(was, disk());
    const real = await second(s, session, id, false);
    const changed = differs(was, disk());
    const [says, does] = [names(look.filesChanged), changed.map((c) => c.file)];
    return { look: { ...look, filesChanged: says }, "the look changed": still, real, changed, "says and does the same": JSON.stringify(says) === JSON.stringify(does), "and the look after it": await second(s, session, id, true).then((l) => ({ ...l, filesChanged: names(l.filesChanged) })) };
  };
  return { s, p, model, says, rows, uuid, disk, goes };
}

async function command(s, line) {
  await s.door.order("fill", { text: line });
  await pause(200);
  s.press(KEYS.send);
}

/** The talk goes back too, and the next prompt is said. */
async function talk(x, before) {
  const { s, model } = x;
  const out = { load: await s.door.order("load", { session: s.file.sessionId, before: `play:${before}` }) };
  await pause(1000);
  await x.says("last").catch((e) => (out.fault = String(e).slice(0, 600)));
  const heard = model.requests.filter((r) => r.main && r.name === "last").at(-1)?.body.messages ?? [];
  out["the model hears"] = [heard.length, ...[...heard.slice(0, 2), ...heard.slice(-3)].map((m) => `${m.role}: ${JSON.stringify(m.content).slice(0, 120)}`)];
  return out;
}

const TALK = {
  "a long talk": async (t) => {
    const many = 115;
    const step = Object.fromEntries(Array.from({ length: many }, (_, i) => [`n${i}`, i]));
    const x = await stage(t, {
      before: (p) => { put(p.in("bed.txt"), "row -1\n"); put(p.in("early.txt"), "bean\n"); },
      plays: (p) => Object.fromEntries(Object.entries(step).map(([name, i]) => [name, [() => ({ tools: [...(i === 2 ? edit(p().in("early.txt")) : []), ...(i === 0 ? [{ name: "Read", input: { file_path: p().in("bed.txt") } }] : []), { name: "Edit", input: { file_path: p().in("bed.txt"), old_string: `row ${i - 1}\n`, new_string: `row ${i}\n` } }] }), { text: `Answer ${i}.` }]])),
    });
    const from = Date.now();
    for (const name of Object.keys(step)) await x.says(name, 1);
    const out = { "ms to say it all": Date.now() - from, rows: x.rows().length };
    for (const i of [110, 60, 20, 14, 5, 1]) out[`back to ${i}`] = await x.goes(x.uuid(`n${i}`));
    out["the talk back to 60"] = await talk(x, "n60");
    return { out, x };
  },
  "after /clear": async (t) => {
    const x = await stage(t, { before: (p) => put(p.in("bed.txt"), "bean\n"), plays: (p) => ({ two: [() => ({ tools: edit(p().in("bed.txt")) }), { text: "Two." }], three: [() => ({ tools: edit(p().in("bed.txt"), "kale", "leek") }), { text: "Three." }] }) });
    await x.says("one");
    await x.says("two", 1);
    const [old, two] = [x.s.file.sessionId, x.uuid("two")];
    const from = x.s.note("clear");
    await command(x.s, "/clear");
    await x.s.after(from, (e) => e.what === "file" && e.session && e.session !== old, 15000, "another session");
    await pause(1500);
    await x.says("three", 1);
    const out = { "another session": old !== x.s.file.sessionId, "the old prompt in the new one": await second(x.s, x.s.file.sessionId, two, true), "the new prompt": await x.goes(x.uuid("three")), "then the old prompt in the old one": await x.goes(two, old) };
    out["the talk"] = await talk(x, "three");
    return { out, x };
  },
  "after a compaction": async (t) => {
    const x = await stage(t, { before: (p) => put(p.in("bed.txt"), "bean\n"), plays: (p) => ({ two: [() => ({ tools: edit(p().in("bed.txt")) }), { text: "Two." }], three: [() => ({ tools: edit(p().in("bed.txt"), "kale", "leek") }), { text: "Three." }], four: [{ text: "Four." }] }) });
    await x.says("one");
    await x.says("two", 1);
    const was = x.s.file.sessionId;
    x.s.note("compact");
    await command(x.s, "/compact");
    await x.s.until(() => x.rows().some((r) => r.isCompactSummary || r.subtype === "compact_boundary"), 40000, "the compaction");
    await pause(2000);
    await x.says("three", 1);
    await x.says("four");
    const out = { "the same session": was === x.s.file.sessionId, "a prompt after it": await x.goes(x.uuid("three")), "a prompt before it": await x.goes(x.uuid("two")) };
    out["rows the mod has"] = await x.s.door.order("rows", { session: x.s.file.sessionId }).then((r) => (Array.isArray(r) ? r.map((m) => `${m.role}: ${String(m.text).slice(0, 60)}`) : r));
    out["the talk to before it"] = await x.s.door.order("load", { session: x.s.file.sessionId, before: "play:two" });
    out["the talk to after it"] = await talk(x, "four");
    return { out, x };
  },
  "a worktree, a name with a space": async (t) => {
    const git = (cwd, ...args) => execFileSync("git", ["-c", "user.name=T", "-c", "user.email=t@example.test", ...args], { cwd, stdio: "pipe" });
    const file = "my bed \u00f8.txt";
    const x = await stage(t, {
      cwd: (s) => {
        const main = path.join(s.root, "main");
        fs.mkdirSync(main);
        git(main, "init", "-q");
        put(path.join(main, file), "bean\n");
        git(main, "add", ".");
        git(main, "commit", "-qm", "a bed");
        fs.rmSync(s.cwd, { recursive: true, force: true });
        git(main, "worktree", "add", "-q", s.cwd);
      },
      plays: (p) => ({ two: [() => ({ tools: [...edit(p().in(file)), { name: "Edit", input: { file_path: path.join(p().in(""), "..", "main", file), old_string: "bean", new_string: "leek" } }] }), { text: "Two." }] }),
    });
    await x.says("one");
    await x.says("two", 1);
    const out = await x.goes(x.uuid("two"));
    out["the main folder"] = fs.readFileSync(path.join(x.s.root, "main", file), "utf8");
    return { out, x };
  },
};

export async function run(t) {
  for (const [name, c] of Object.entries(DISK)) {
    let x = null;
    try {
      x = await stage(t, { before: c.before, plays: (p) => ({ two: [() => ({ tools: c.does(p()) }), { text: "Second answer." }] }) });
      await x.says("one");
      await x.says("two", 1, c.asks);
      c.then?.(x.p);
      t.found[name] = await x.goes(x.uuid("two"));
      const told = x.model.requests.filter((r) => r.main && r.name === "two").at(-1).body.messages.at(-1).content;
      if (/is_error":true/.test(JSON.stringify(told))) t.found[name]["Claude was told"] = JSON.stringify(told).slice(0, 700);
      c.after?.(x.p);
    } catch (e) {
      t.found[name] = { fault: String(e?.stack ?? e).slice(0, 2000) };
    }
    if (x) await x.s.end();
  }
  for (const [name, f] of Object.entries(TALK)) {
    try {
      const { out, x } = await f(t);
      t.found[name] = out;
      x.s.press(KEYS.esc);
      await x.s.end();
    } catch (e) {
      t.found[name] = { fault: String(e?.stack ?? e).slice(0, 3000) };
    }
  }
  t.found["on Windows"] = WINDOWS;
}
