// Trial 18, for older versions of Claude Code (`claude=<version>`): does one that does not know the hooks of
// trial 17 start with them all the same, and does it still run the hook that it knows?
import fs from "node:fs";
import path from "node:path";
import { KEYS, pause } from "../claude.mjs";
import { bash } from "../tools.mjs";
import { word } from "./17-hears.mjs";

export const title = "new hooks in an older Claude Code";
export const minutes = 6;

const yes = { hookSpecificOutput: { hookEventName: "PermissionRequest", decision: { behavior: "allow" } } };

export async function run(t) {
  for (const how of ["without", "with"]) {
    const w = word(path.join(t.dir, `word-${how}`));
    const model = await t.model({ two: [{ tools: [bash("echo one")] }, { tools: [bash("touch made.txt")] }, { text: "Over it is." }] });
    const s = await t.session(model, { mod: false, decide: async () => yes, args: ["--permission-mode", "default", ...w.args.slice(w.args.indexOf("--mcp-config"))], ...(how === "with" ? { hooks: w.hooks } : {}) });
    const out = (t.found[how] = {});
    try {
      await s.ready({ within: 40000 });
      await s.type("play:two");
      await s.until(() => s.screen().includes("Over it is."), 25000, "the answer").catch((e) => (out.answer = String(e).slice(0, 1500)));
      await pause(800);
    } catch (e) { out.start = String(e).slice(0, 2500); }
    t.save(`${how}.txt`, s.screen());
    Object.assign(out, { "file made": fs.existsSync(path.join(s.cwd, "made.txt")), "the hook it knows": s.events.filter((e) => e.what === "hook").length, "the new ones": w.heard(), over: s.over, screen: s.screen().split("\n").slice(-25) });
    s.press(KEYS.esc);
    await s.end();
  }
}
