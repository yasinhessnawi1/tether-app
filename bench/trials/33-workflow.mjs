// Trial 33: how a running workflow stands on the screen, alone and with agents beside it, in every state that the keys
// lead to. The page shows what runs in a place of its own, so none of it may come along from the terminal.
import { KEYS, pause } from "../claude.mjs";
import { bash } from "../tools.mjs";

export const title = "a running workflow, as it stands on the screen";
export const minutes = 6;

const script = (n) => `export const meta = { name: 'two-looks', description: 'Looks twice', phases: [{ title: 'Look' }, { title: 'Tell' }] }
phase('Look')
const all = await parallel([${Array.from({ length: n }, (_, i) => `() => agent('play:child-${i}', { label: 'look ${i}' })`).join(", ")}])
phase('Tell')
return all
`;
const agent = (n) => ({ name: "Agent", input: { description: `Agent ${n}`, prompt: `play:child-${n}`, subagent_type: "general-purpose", run_in_background: true } });

export async function run(t) {
  const yes = { hookSpecificOutput: { hookEventName: "PermissionRequest", decision: { behavior: "allow" } } };
  const one = async (name, flows, agents, o = {}) => {
    const out = (t.found[name] = {});
    try {
      const plays = { work: [{ text: "It begins.", tools: [...Array.from({ length: flows }, () => ({ name: "Workflow", input: { script: script(4) } })), ...Array.from({ length: agents }, (_, i) => agent(i))] }, ...Array(8).fill({ text: "It runs." })] };
      for (let i = 0; i < 4; i++) plays[`child-${i}`] = [{ text: "I look.", tools: [bash(`sleep ${i ? 200 : 25}; echo over`)] }, { text: "The end." }];
      const hooks = (h) => ({ PermissionRequest: [{ hooks: [h] }] });
      const s = await t.session(await t.model(plays), { args: ["--permission-mode", "default", "--allowed-tools", "Bash,Agent,Workflow"], hooks, decide: async () => yes, ...o });
      const see = async (what) => {
        out[what] = (await s.still(700, 5000)).split("\n").slice(-24);
        t.save(`${name}-${what}.txt`, s.screen());
      };
      await s.ready();
      const from = s.note("turn");
      await s.type("play:work");
      await s.after(from, (e) => e.what === "mod.turn.complete" && !e.agentId, 30000, "the end of the turn");
      await pause(3000);
      await see("first");
      for (let k = 1; k <= 4; k++) {
        s.press(KEYS.down);
        await see(`down-${k}`);
      }
      s.press(KEYS.enter);
      await see("opened");
      s.press(KEYS.esc);
      await see("esc");
      s.press(KEYS.esc);
      await pause(20000);
      await see("one-over");
    } catch (e) { out.fault = String(e).slice(0, 3000); }
  };
  await Promise.all([one("flow", 1, 0), one("flows", 2, 0), one("flow-agents", 1, 3), one("flow-narrow", 1, 2, { cols: 64 }), one("flow-full", 1, 1, { env: { CLAUDE_CODE_NO_FLICKER: "1" } })]);
}
