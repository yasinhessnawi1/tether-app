// Trial 32: what Claude Code draws by itself that Tether's page shows in a place of its own: the recap after the person
// was away, and the list of agents. How do they stand on the screen, in every state that list has?
import fs from "node:fs";
import { KEYS, pause } from "../claude.mjs";
import { bash } from "../tools.mjs";

export const title = "the recap and the list of agents, as they stand on the screen";
export const minutes = 12;

const warm = { input_tokens: 50, cache_read_input_tokens: 30000 };
const RECAP = "Two herons were counted and one is missing. Next is a look at the pond.";
const LONG = "Two herons were counted in the reeds this morning, one is missing, and nobody has looked at the pond since. ".repeat(3).trim();
const agent = (n) => ({ name: "Agent", input: { description: `Agent ${n}`, prompt: `play:child-${n}`, subagent_type: "general-purpose", run_in_background: true } });
const child = (seconds) => [{ text: "I look.", tools: [bash(`sleep ${seconds}; echo over`)] }, { text: "The end." }];
const wide = { CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: undefined, CLAUDE_CODE_ENABLE_AWAY_SUMMARY: "1" };

export async function run(t) {
  const part = async (name, play) => {
    const out = (t.found[name] = {});
    const see = async (s, what) => {
      out[what] = (await s.still(700, 5000)).split("\n").slice(-22);
      t.save(`${name}-${what}.txt`, s.screen());
    };
    try { await play(out, see); } catch (e) { out.fault = String(e).slice(0, 3000); }
  };
  const turn = async (s, what) => {
    const from = s.note("turn");
    await s.type(`play:${what}`);
    await s.after(from, (e) => e.what === "mod.turn.complete" && !e.agentId, 25000, "the end of the turn");
    await pause(1500);
  };
  const args = ["--permission-mode", "default", "--allowed-tools", "Bash,Agent"];

  const recap = async () => {
    const talk = [{ usage: warm, text: "I counted two herons. The third one is missing." }];
    const model = await t.model({ talk: [...talk, ...Array(6).fill({ usage: warm, text: RECAP })] });
    await Promise.all([
      part("recap-away", async (out, see) => {
        const s = await t.session(model, { args, env: wide });
        await s.ready();
        for (let i = 0; i < 3; i++) await turn(s, "talk");
        const from = s.press("\x1b[O");
        await s.after(from, (e) => e.what === "row" && e.subtype === "away_summary", 420000, "the recap").then((e) => (out.row = e.row), (e) => (out.none = String(e).split("\n")[0]));
        await see(s, "away");
        s.press("\x1b[I");
        await see(s, "back");
      }),
      ...[["recap-again", RECAP, 120], ["recap-long", LONG, 120], ["recap-long-narrow", LONG, 64]].map(([name, words, cols]) => part(name, async (out, see) => {
        const s = await t.session(model, { args, env: wide, cols });
        await s.ready();
        await turn(s, "talk");
        const file = s.transcript();
        await s.end();
        const rows = fs.readFileSync(file, "utf8").trim().split("\n").map((l) => JSON.parse(l));
        const last = rows.filter((r) => r.uuid).at(-1);
        const { cwd, sessionId, version, userType, entrypoint } = last;
        fs.appendFileSync(file, JSON.stringify({ parentUuid: last.uuid, isSidechain: false, type: "system", subtype: "away_summary", content: `${words} (disable recaps in /config)`, timestamp: new Date().toISOString(), uuid: "00000000-0000-4000-8000-000000000032", isMeta: false, userType, entrypoint, cwd, sessionId, version }) + "\n");
        const again = await t.session(model, { root: s.root, args: [...args, "--resume", sessionId], env: wide, cols });
        await again.ready();
        await see(again, "opened");
        again.press("half a sentence");
        await see(again, "typed");
      })),
    ]);
  };

  const list = (name, n, o = {}, downs = 4) => part(name, async (out, see) => {
    const plays = { work: [{ usage: warm, text: "All begin.", tools: Array.from({ length: n }, (_, i) => agent(i)) }, ...Array(n + 4).fill({ usage: warm, text: "They run." })] };
    for (let i = 0; i < n; i++) plays[`child-${i}`] = child(i === 0 ? 8 : 240);
    const s = await t.session(await t.model(plays), { args, ...o });
    await s.ready();
    await turn(s, "work");
    await see(s, "first");
    for (let k = 1; k <= downs; k++) {
      s.press(KEYS.down);
      await see(s, `down-${k}`);
    }
    s.press(KEYS.enter);
    await see(s, "opened");
    s.press(KEYS.esc);
    await see(s, "esc");
    s.press(KEYS.esc);
    await pause(6000);
    await see(s, "one-over");
  });

  await Promise.all([recap(), list("two", 2), list("nine", 9), list("nine-low", 9, { rows: 24 }), list("nine-narrow", 9, { cols: 64 }), list("nine-far", 9, {}, 10), list("fullscreen", 4, { env: { CLAUDE_CODE_NO_FLICKER: "1" } })]);
}
