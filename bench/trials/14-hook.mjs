// Beside the numbered trials: how Tether's hook is written. Today it is one line quoted for `sh`;
// `command` with `args` needs no shell. The first may fail where Windows has no Git Bash.
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { HERE, WINDOWS, pause } from "../claude.mjs";

export const title = "the hook as one line for a shell, and without a shell";
export const minutes = 6;

const yes = { hookSpecificOutput: { hookEventName: "PermissionRequest", decision: { behavior: "allow" } } };

export async function run(t) {
  const model = await t.model({
    make: [(r) => ({ tools: [r.tools.includes("Bash") ? { name: "Bash", input: { command: "touch made.txt", description: "Makes a file" } } : { name: "PowerShell", input: { command: "New-Item made.txt", description: "Makes a file" } }] }), { text: "Made." }],
  });
  const quoted = (s) => `'${s.replaceAll("'", "'\\''")}'`;
  const line = [process.execPath, path.join(HERE, "hook.mjs")].map(quoted).join(" ");
  const ways = {
    "one line, quoted for sh, as today": (h) => ({ PermissionRequest: [{ hooks: [{ type: "command", command: `${line} PermissionRequest`, timeout: h.timeout }] }] }),
    "command and args": (h) => ({ PermissionRequest: [{ hooks: [h] }] }),
  };
  t.found["Git Bash"] = WINDOWS ? { there: fs.existsSync("C:\\Program Files\\Git\\bin\\bash.exe"), "bash on the path": spawnSync("where", ["bash"], { encoding: "utf8" }).stdout.trim().split(/\r?\n/) } : "not Windows";
  for (const [way, hooks] of Object.entries(ways)) {
    const s = await t.session(model, { hooks, args: ["--permission-mode", "default"], decide: async () => yes });
    await s.ready();
    const from = s.note("sent");
    await s.type("play:make");
    const end = await s.after(from, (e) => e.what === "mod.turn.complete", 15000).catch(() => null);
    await pause(700);
    t.save(`${way.replace(/\W+/g, "-")}.txt`, s.screen());
    t.found[way] = {
      tools: model.requests.find((r) => r.main)?.tools.filter((x) => /Bash|PowerShell/.test(x)), "the hook reached the bench": s.events.some((e) => e.what === "hook"), "turn ended": !!end, "file made": fs.existsSync(path.join(s.cwd, "made.txt")),
      "the model then read": JSON.stringify(model.requests.filter((r) => r.main && r.step === 1).at(-1)?.body.messages.at(-1)?.content ?? "").slice(0, 700), "last lines": s.screen().split("\n").slice(-14),
    };
    if (!end) s.press("\x1b");
    await pause(300);
    await s.end();
  }
}
