// Trial 23: what `claude plugin ... --json` says beside a session, for a page that lists plugins, switches them on
// and off, updates and installs them. And does the running session take it up?
import { execFile } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { BIN, pause } from "../claude.mjs";

export const title = "plugins listed and changed by Claude's own command";
export const minutes = 10;

const write = (file, text) => (fs.mkdirSync(path.dirname(file), { recursive: true }), fs.writeFileSync(file, typeof text === "string" ? text : JSON.stringify(text, null, 1)));

export async function run(t) {
  const model = await t.model({ hello: [{ text: "Hello." }] });
  const s = await t.session(model, {});
  await s.ready();
  const shop = path.join(s.root, "shop");
  const made = path.join(s.root, "made");
  const plugin = (at, name, version) => {
    write(path.join(at, ".claude-plugin", "plugin.json"), { name, version, description: "Counts herons" });
    write(path.join(at, "commands", `${name}-count.md`), "---\ndescription: Counts them\n---\nplay:hello\n");
  };
  plugin(path.join(shop, "heron"), "heron", "1.0.0");
  plugin(made, "reed", "1.0.0");
  write(path.join(shop, ".claude-plugin", "marketplace.json"), { name: "shop", owner: { name: "Nobody" }, plugins: [
    { name: "heron", source: "./heron", description: "Counts herons", version: "1.0.0" },
    { name: "reed", source: { source: "command", command: `node -p "'${made.replaceAll("\\", "/")}'"` }, description: "Runs a command" },
    { name: "broken", source: "./nothing-there", description: "Is not there" },
  ] });
  const run = (...args) => new Promise((done) => {
    const from = Date.now();
    execFile(BIN, ["plugin", ...args], { env: s.env, cwd: s.cwd, timeout: 90000 }, (e, out, err) => done({ args: args.join(" "), code: e ? (e.code ?? String(e)) : 0, ms: Date.now() - from, out: out.slice(0, 6000), err: err.slice(0, 1500) }));
  });
  const all = (t.found.commands = []);
  const go = async (...args) => { const r = await run(...args); all.push(r); return r; };
  const last = (r) => { try { return JSON.parse(r.out.trim().split("\n").at(-1)); } catch { return null; } };
  await go("list", "--json");
  await go("marketplace", "add", shop, "--json");
  await go("list", "--json", "--available");
  await go("install", "heron@shop", "--scope", "user", "--json");
  await go("list", "--json");
  const names = async () => { const v = await s.door.order("commands").catch(String); return Array.isArray(v) ? v.map((c) => c.name).filter((n) => /count/.test(n)) : v; };
  t.found["the session knows before a reload"] = await names();
  await s.type("/reload-plugins");
  await pause(4000);
  t.save("reloaded.txt", s.screen());
  t.found["the session knows after it"] = await names();
  await go("disable", "heron@shop", "--json");
  await go("disable", "heron@shop", "--json");
  await go("enable", "heron@shop", "--json");
  plugin(path.join(shop, "heron"), "heron", "1.1.0");
  await go("update", "heron@shop", "--json");
  const asks = await go("install", "reed@shop", "--scope", "user", "--json");
  const sha = last(asks)?.shownCommand?.sha256;
  if (sha) await go("install", "reed@shop", "--scope", "user", "--json", "--accept-command", sha);
  await go("install", "broken@shop", "--scope", "user", "--json");
  await go("disable", "nobody@shop", "--json");
  await go("list", "--json");
  await s.end();
}
