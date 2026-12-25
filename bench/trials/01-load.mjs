// Trial 1: does the mod load without a question, beside other mods, and when is it refused?
import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { KEYS, WINDOWS, command, pause } from "../claude.mjs";

export const title = "loading the mod";
export const minutes = 10;

const put = (file, text) => (fs.mkdirSync(path.dirname(file), { recursive: true }), fs.writeFileSync(file, typeof text === "string" ? text : JSON.stringify(text)));

/** Another mod that hears the same events and adds a command. */
function other(dir, name) {
  put(path.join(dir, ".claude-plugin", "plugin.json"), { name, version: "0.1.0", description: "Another mod" });
  put(path.join(dir, "hooks", "hooks.json"), { modules: ["./register.js"] });
  put(path.join(dir, "hooks", "register.js"), `export function register(on) {
  on('session.start', async ($, e, next) => {
    await $.command.register({ name: '${name}-here', description: 'Says that it is here' })
    return next(e)
  })
  on('command.run', { command: '${name}-here' }, async () => ({ text: 'here' }))
  on('prompt.submit', async ($, e, next) => next(e))
  on('turn.step', async function* ($, e, next) { return yield* next(e) })
}
`);
}

export async function run(t) {
  const model = await t.model({ hello: [{ text: "Hello from the bench.", pieces: 5, gap: 20 }] });
  const look = async (name, o = {}, { trust = true, refused = false } = {}) => {
    const s = await t.session(model, { args: ["--permission-mode", "default"], ...o });
    const screens = [];
    let fault = null;
    const came = await s.ready({ within: 25000, trust, silent: true, seen: (n, text) => screens.push(text) }).catch((e) => ((fault = String(e).slice(0, 1200)), []));
    if (!trust) await pause(2500);
    t.save(`${name.replace(/\W+/g, "-")}.txt`, [...screens, s.screen()].join("\n\n=====\n\n"));
    const start = s.events.find((e) => e.what === "mod.session.start");
    const out = { dialogs: came, "a dialog names the mod": screens.some((x) => /tether-bench|\bmods?\b/i.test(x)), "the mod started": !!start };
    if (start) Object.assign(out, { "ms after the program": start.made - s.started, "after the trust dialog": came.includes("trust") ? start.made > s.events.filter((e) => e.what === "pressed").at(-1).at : undefined });
    // Where an organisation forbids it, a start that ends is the answer and no fault.
    if (fault) Object.assign(out, { [refused && s.over ? "it did not start" : "fault"]: fault, exit: s.events.find((e) => e.what === "exit") });
    else if (trust) {
      const from = s.note("sent");
      await s.type("play:hello");
      out["it answers"] = !!(await s.until(() => s.screen().includes("Hello from the bench."), 10000).catch(() => false));
      await pause(800);
      out["pieces from the mod"] = s.events.filter((e) => e.at >= from.at && e.what === "mod.piece").length;
      if (start) {
        const names = (await s.door.order("commands").catch(() => [])).map((c) => c.name);
        out["commands of other mods"] = names.filter((n) => /-here$/.test(n));
      }
    }
    t.found[name] = out;
    return s;
  };

  const first = await look("a new home");
  // What it writes into the folder of the mod.
  const files = (d) => fs.readdirSync(d, { recursive: true }).map(String).filter((f) => fs.statSync(path.join(d, f)).isFile());
  t.found["files in the mod's folder afterwards"] = files(path.join(first.root, "mod"));
  const from = first.note("plugin");
  await first.door.order("fill", { text: "/plugin" });
  first.press(KEYS.send);
  await pause(2500);
  t.save("plugin-1.txt", first.screen());
  first.press("\t");
  await pause(1500);
  t.save("plugin-2.txt", first.screen());
  void from;
  t.found["claude plugin validate"] = (() => { try { return command(["plugin", "validate", path.join(first.root, "mod")], first).slice(-1500); } catch (e) { return `${e.stdout}\n${e.stderr}`.slice(-2500); } })();
  await first.end();

  await (await look("the same home again", { root: first.root })).end();
  await (await look("trust not answered yet", {}, { trust: false })).end();

  // Beside a mod given to this session and one the person installed.
  {
    const market = path.join(first.root, "market");
    put(path.join(market, ".claude-plugin", "marketplace.json"), { name: "bench-market", owner: { name: "bench" }, plugins: [{ name: "installed", source: "./installed", description: "Another mod" }] });
    other(path.join(market, "installed"), "installed");
    const given = path.join(first.root, "given");
    other(given, "given");
    const said = [];
    for (const words of [["plugin", "marketplace", "add", market], ["plugin", "install", "installed@bench-market"]]) try { said.push(command(words, first).trim()); } catch (e) { said.push(`${e.stdout}\n${e.stderr}`.trim()); }
    const s = await look("beside two other mods", { root: first.root, plugins: [given] });
    t.found["beside two other mods"]["the installer said"] = said;
    await s.end();
  }

  await (await look("with disableAllHooks", { settings: { disableAllHooks: true } })).end();

  // An organisation that allows no folders on the command line. Only where the bench may write the file.
  if (!WINDOWS) {
    const dir = process.platform === "darwin" ? "/Library/Application Support/ClaudeCode" : "/etc/claude-code";
    const file = path.join(dir, "managed-settings.json");
    const managed = (text) => (execFileSync("sudo", ["mkdir", "-p", dir]), execFileSync("sudo", ["tee", file], { input: JSON.stringify(text), stdio: ["pipe", "ignore", "inherit"] }), execFileSync("sudo", ["chmod", "644", file]));
    try {
      managed({ disableSideloadFlags: true });
      await (await look("disableSideloadFlags, with --plugin-dir", {}, { refused: true })).end();
      const mcp = JSON.stringify({ mcpServers: { room: { command: process.execPath, args: ["-e", ""] } } });
      await (await look("disableSideloadFlags, with --mcp-config alone", { mod: false, args: ["--permission-mode", "default", "--mcp-config", mcp] }, { refused: true })).end();
      await (await look("disableSideloadFlags, with neither", { mod: false })).end();
      managed({ allowManagedModsOnly: true });
      await (await look("allowManagedModsOnly, with --plugin-dir")).end();
    } finally {
      execFileSync("sudo", ["rm", "-f", file]);
    }
  }
}
