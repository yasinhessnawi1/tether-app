// One real Claude Code in a terminal, with a made-up home, and everything that can be heard of it
// on one line of time: its terminal, its session file, its transcript, the mod and the hook.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import pty from "node-pty";
import xterm from "@xterm/headless";
import { Door } from "./door.mjs";

export const HERE = path.dirname(fileURLToPath(import.meta.url));
export const WINDOWS = process.platform === "win32";
export const pause = (ms) => new Promise((r) => setTimeout(r, ms));
/** Made up. Nothing here ever reaches Anthropic: the bench's machine cannot even find its address. */
export const KEY = "sk-ant-api03-made-up-for-the-test-bench-0000000000000000000000000000";
export const BIN = process.env.BENCH_CLAUDE ?? path.join(os.homedir(), ".local", "bin", WINDOWS ? "claude.exe" : "claude");

export const KEYS = {
  enter: "\r", esc: "\x1b", up: "\x1b[A", down: "\x1b[B", ctrlC: "\x03", shiftTab: "\x1b[Z",
  /** `chat:queueSubmit`, Ctrl+X Enter */
  send: "\x18\r",
  /** `chat:sendNow`, Ctrl+X Ctrl+S */
  now: "\x18\x13",
};
export const pasted = (text) => `\x1b[200~${text}\x1b[201~`;

export function version() {
  return execFileSync(BIN, ["--version"], { encoding: "utf8" }).trim();
}

/** Runs `claude <args>` once without a terminal, in the home of a session. */
export function command(args, { env, cwd }) {
  return execFileSync(BIN, args, { encoding: "utf8", env, cwd, stdio: ["ignore", "pipe", "pipe"], timeout: 60000 });
}

/** The environment of a person's terminal: nothing that tells of GitHub, and a home of its own. */
function world(home, more) {
  const env = {};
  for (const [k, v] of Object.entries(process.env)) if (!/^(CI$|GITHUB_|RUNNER_|ACTIONS_|BENCH_|ANTHROPIC_|CLAUDE|npm_|NODE_|INVOCATION)/i.test(k)) env[k] = v;
  Object.assign(env, { HOME: home, TERM: "xterm-256color", COLORTERM: "truecolor", TERM_PROGRAM: "Tether", LANG: "en_US.UTF-8" });
  if (WINDOWS) {
    Object.assign(env, { USERPROFILE: home, APPDATA: path.join(home, "AppData", "Roaming"), LOCALAPPDATA: path.join(home, "AppData", "Local") });
    for (const d of [env.APPDATA, env.LOCALAPPDATA]) fs.mkdirSync(d, { recursive: true });
  } else env.SHELL = "/bin/bash";
  delete env.XDG_CONFIG_HOME;
  return { ...env, ...more };
}

/** What stands in front of the first prompt, and what the person who made this home would choose. */
export const DIALOGS = [
  { name: "theme", is: /Choose the text style|Dark mode[\s\S]*Light mode/, press: "\r" },
  { name: "key", is: /use this API key|custom API key/i, choose: /^Yes/ },
  { name: "security notes", is: /Security notes[\s\S]*Press Enter/i, press: "\r" },
  { name: "terminal setup", is: /terminal setup/i, choose: /No|later/ },
  { name: "trust", is: /trust this (folder|repository)/i, choose: /^Yes/ },
];

export class Session {
  /**
   * root      a folder for this session alone; its home and its project are made in it
   * model     address of the scripted model
   * mod       with the bench's ear in it (default yes)
   * hooks     with the permission hook (default yes); a function (hook) => settings.hooks for another form
   * before    (session) => {}, just before the program starts, to put files in its home or project
   * fresh     a home where Claude Code never ran
   * decide    async (ask) => what the hook prints: an object, a text as it is, null for nothing
   * terminal  more for node-pty
   */
  constructor({ root, model, mod = true, hooks = true, decide = async () => null, args = [], env = {}, settings = {}, cols = 120, rows = 40, plugins = [], before = null, fresh = false, terminal = {} }) {
    Object.assign(this, { root, mod, hooks, before, fresh, args, settings, plugins, cols, rows, terminal, extra: env });
    this.home = path.join(root, "home");
    this.cwd = path.join(root, "work");
    for (const d of [this.home, this.cwd]) fs.mkdirSync(d, { recursive: true });
    this.events = [];
    this.decide = decide;
    this.door = new Door({ dir: root, note: (what, more, at) => this.note(what, more, at), onAsk: (ask) => this.decide(ask) });
    this.env = world(this.home, {
      ANTHROPIC_BASE_URL: model, ANTHROPIC_API_KEY: KEY, CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1", DISABLE_AUTOUPDATER: "1", ...env,
    });
    for (const k of Object.keys(this.env)) if (this.env[k] === undefined) delete this.env[k];
  }

  note(what, more = {}, at = Date.now()) {
    const e = { at, what, ...more };
    this.events.push(e);
    return e;
  }

  /** The words Claude Code is started with. */
  argv() {
    const settings = structuredClone(this.settings);
    if (this.hooks) {
      const hook = { type: "command", command: process.execPath, args: [path.join(HERE, "hook.mjs"), "PermissionRequest"], timeout: 7 * 24 * 3600 };
      settings.hooks = { ...settings.hooks, ...(typeof this.hooks === "function" ? this.hooks(hook) : { PermissionRequest: [{ hooks: [hook] }] }) };
    }
    const out = [...this.args];
    if (this.mod) out.push("--plugin-dir", this.modDir());
    for (const p of this.plugins) out.push("--plugin-dir", p);
    if (Object.keys(settings).length) out.push("--settings", JSON.stringify(settings));
    return out;
  }

  /** A copy for this session: Claude Code writes its types beside a mod. */
  modDir() {
    const to = path.join(this.root, "mod");
    if (!fs.existsSync(to)) fs.cpSync(path.join(HERE, "mod"), to, { recursive: true });
    return to;
  }

  async start() {
    if (!this.door.server) await this.door.open();
    Object.assign(this.env, { BENCH_DOOR: this.door.where, BENCH_KEY: this.door.key });
    this.term = new xterm.Terminal({ cols: this.cols, rows: this.rows, scrollback: 5000, allowProposedApi: true });
    this.term.onData((d) => this.over || this.pty.write(d));
    this.term.parser.registerCsiHandler({ prefix: ">", final: "q" }, () => (this.pty.write("\x1bP>|xterm.js(6.0.0)\x1b\\"), true));
    this.term.parser.registerOscHandler(7501, (d) => {
      if (d.trim() === "?") {
        this.note("osc.question");
        this.pty.write("\x1b]7501;?\x1b\\");
      } else {
        const fields = Object.fromEntries(d.split(/[:;]/).map((f) => f.split(/=(.*)/s).slice(0, 2)));
        if (fields.msg) fields.msg = Buffer.from(fields.msg, "base64").toString("utf8");
        this.osc = fields.state;
        this.note("osc", fields);
      }
      return true;
    });
    // The very first setup asks for a way to Anthropic and ends without one, whatever server is set.
    // So this home is one where Claude Code was used before; the key and the folder are still asked about.
    const state = path.join(this.home, ".claude.json");
    if (!fs.existsSync(state) && !this.fresh) fs.writeFileSync(state, JSON.stringify({ hasCompletedOnboarding: true, theme: "dark" }));
    await this.before?.(this);
    this.over = false;
    this.osc = null;
    this.started = Date.now();
    this.pty = pty.spawn(BIN, this.argv(), { name: "xterm-256color", cols: this.cols, rows: this.rows, cwd: this.cwd, env: this.env, ...this.terminal });
    this.pty.onData((d) => {
      this.lastOutput = Date.now();
      this.onOutput?.(d);
      this.term.write(d);
    });
    this.pty.onExit(({ exitCode, signal }) => {
      this.over = true;
      this.note("exit", { exitCode, signal });
    });
    this.#watch();
    return this;
  }

  // --- the two files Tether can read by itself -------------------------------------------------

  #watch() {
    clearInterval(this.watch);
    const config = path.join(this.home, ".claude");
    let last = "";
    let read = new Map();
    const seen = new Set();
    this.watch = setInterval(() => {
      try {
        for (const f of fs.readdirSync(path.join(config, "sessions"))) {
          if (!f.endsWith(".json")) continue;
          let now;
          try { now = JSON.parse(fs.readFileSync(path.join(config, "sessions", f), "utf8")); } catch { continue; }
          if (now.pid && now.pid !== this.pty.pid && !WINDOWS && f !== `${this.pty.pid}.json`) continue;
          this.file = now;
          const word = `${now.sessionId} ${now.status} ${now.waitingFor ?? ""}`;
          if (word !== last) this.note("file", { status: now.status, waitingFor: now.waitingFor, session: now.sessionId, since: now.statusUpdatedAt });
          last = word;
        }
      } catch { /* not there yet */ }
      const id = this.file?.sessionId;
      if (!id) return;
      const at = this.transcript();
      if (!at) return;
      const from = read.get(at) ?? 0;
      let size;
      try { size = fs.statSync(at).size; } catch { return; }
      if (size <= from) return;
      const fd = fs.openSync(at, "r");
      const bytes = Buffer.alloc(size - from);
      fs.readSync(fd, bytes, 0, bytes.length, from);
      fs.closeSync(fd);
      const end = bytes.lastIndexOf(10);
      if (end < 0) return;
      read.set(at, from + end + 1);
      for (const line of bytes.subarray(0, end).toString("utf8").split("\n")) {
        if (!line) continue;
        let row;
        try { row = JSON.parse(line); } catch { this.note("row.broken", { line: line.slice(0, 200) }); continue; }
        if (row.uuid && seen.has(row.uuid)) continue;
        seen.add(row.uuid);
        this.note("row", { uuid: row.uuid, type: row.type, subtype: row.subtype, row });
      }
    }, 10);
  }

  transcript(id = this.file?.sessionId) {
    const all = path.join(this.home, ".claude", "projects");
    try {
      for (const p of fs.readdirSync(all)) {
        const f = path.join(all, p, `${id}.jsonl`);
        if (fs.existsSync(f)) return f;
      }
    } catch { /* none yet */ }
    return null;
  }

  // --- what a person sees and does -------------------------------------------------------------

  /** What stands on the terminal's screen. */
  screen() {
    const b = this.term.buffer.active;
    const out = [];
    for (let y = 0; y < this.rows; y++) out.push(b.getLine(b.viewportY + y)?.translateToString(true) ?? "");
    return out.join("\n").replace(/\n+$/, "");
  }

  press(keys) {
    const e = this.note("pressed", { keys });
    if (!this.over) this.pty.write(keys);
    return e;
  }

  async until(is, ms = 15000, what = "it") {
    const end = Date.now() + ms;
    for (;;) {
      const v = is();
      if (v) return v;
      if (Date.now() > end) throw new Error(`not within ${ms} ms: ${what}\n${this.screen()}`);
      await pause(5);
    }
  }

  /** The first event after `from` that fits. */
  after(from, fits, ms = 15000, what = "an event") {
    const since = typeof from === "number" ? from : from.at;
    return this.until(() => this.events.find((e) => e.at >= since && fits(e)), ms, what);
  }

  /** What the terminal has shown for `ms` without a change. */
  async still(ms = 400, within = 10000) {
    const end = Date.now() + within;
    let last = this.screen();
    let since = Date.now();
    while (Date.now() < end) {
      await pause(20);
      const now = this.screen();
      if (now !== last) [last, since] = [now, Date.now()];
      else if (Date.now() - since >= ms) break;
    }
    return last;
  }

  /** The lines a person can choose from: which one is marked, and what they say. */
  choices() {
    const lines = this.screen().split("\n").map((l) => l.replace(/^[\s│|]+/, ""));
    const mark = lines.findIndex((l) => /^[❯>] ?\S/.test(l));
    return { lines: lines.map((l) => l.replace(/^[❯>] ?/, "").replace(/^\d+\. /, "").trim()), mark };
  }

  /** Goes to a line of a dialog with the arrows and takes it. */
  async choose(what) {
    for (let i = 0; i < 12; i++) {
      const { lines, mark } = this.choices();
      const want = lines.findIndex((l, n) => what.test(l) && Math.abs(n - mark) < 12);
      if (want < 0 || mark < 0) throw new Error(`no choice like ${what}\n${this.screen()}`);
      if (want === mark) return this.press(KEYS.enter);
      this.press(want > mark ? KEYS.down : KEYS.up);
      await this.until(() => this.choices().mark !== mark, 2000, "the mark to move");
    }
    throw new Error(`could not reach ${what}`);
  }

  /** Goes through the first dialogs as a person would, up to the prompt. Tells which came. A mod that does not speak is a fault, except with `silent`. */
  async ready({ within = 60000, seen = () => {}, trust = true, silent = false } = {}) {
    const came = [];
    const end = Date.now() + within;
    while (Date.now() < end) {
      if (this.over) throw new Error(`ended before its first prompt\n${this.screen()}`);
      // A terminal in between may swallow the report; then the file alone has to do.
      const rests = this.file?.status === "idle" && this.events.findLast((e) => e.what === "file").at;
      if (rests && (this.osc === "idle" || Date.now() - rests > 4000)) {
        this.note("ready", { after: Date.now() - this.started, came });
        // The mod's first request comes a moment later.
        if (this.mod) await this.until(() => this.door.seen, silent ? 5000 : 15000, "the mod's sign of life").catch((e) => { if (!silent) throw e; });
        return came;
      }
      const now = await this.still(300, 1500);
      const d = DIALOGS.find((d) => d.is.test(now));
      if (d) {
        if (d.name === "trust" && !trust) return came;
        came.push(d.name);
        seen(d.name, now);
        if (d.choose) await this.choose(d.choose);
        else this.press(d.press);
        await this.until(() => !d.is.test(this.screen()) || this.over, 5000, `an answer to ${d.name}`).catch(() => {});
        await pause(200);
      } else if (/Press Enter|Enter to (confirm|continue)/i.test(now)) {
        came.push("unknown");
        seen("unknown", now);
        this.press("\r");
        await pause(500);
      }
    }
    throw new Error(`no prompt within ${within} ms\n${this.screen()}`);
  }

  /** Types a prompt as a person does and sends it. */
  async type(text) {
    this.press(pasted(text));
    await pause(150);
    return this.press(KEYS.enter);
  }

  /** At its prompt again. */
  idle(from, ms = 30000) {
    return this.after(from, (e) => e.what === "file" && e.status === "idle", ms, "the prompt again");
  }

  /** Main memory in KB, of the process alone. */
  memory() {
    try {
      if (WINDOWS) return Math.round(Number(execFileSync("powershell", ["-NoProfile", "-Command", `(Get-Process -Id ${this.pty.pid}).WorkingSet64`], { encoding: "utf8" })) / 1024);
      return Number(execFileSync("ps", ["-o", "rss=", "-p", String(this.pty.pid)], { encoding: "utf8" }));
    } catch { return null; }
  }

  /** Processor time used so far, in seconds. */
  work() {
    try {
      if (WINDOWS) return Number(execFileSync("powershell", ["-NoProfile", "-Command", `(Get-Process -Id ${this.pty.pid}).CPU`], { encoding: "utf8" }).replace(",", "."));
      const t = execFileSync("ps", ["-o", "time=", "-p", String(this.pty.pid)], { encoding: "utf8" }).trim().split(/[-:]/).map(Number);
      return t.reduce((a, b) => a * 60 + b, 0);
    } catch { return null; }
  }

  async end() {
    if (!this.over && this.pty) {
      this.pty.write(KEYS.ctrlC);
      await pause(150);
      if (!this.over) this.pty.write(KEYS.ctrlC);
      await this.until(() => this.over, 3000, "the end").catch(() => { try { this.pty.kill(); } catch { /* gone */ } });
    }
    clearInterval(this.watch);
    this.door.shut();
  }
}
