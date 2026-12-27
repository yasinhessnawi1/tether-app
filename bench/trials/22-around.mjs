// Trial 22: what Claude Code draws around its prompt. Which of it does a mod hear, which stands only on the screen,
// can the screen be cut into "above the box", "the box" and "below it", and what do a digit, Tab and Space do there?
import fs from "node:fs";
import path from "node:path";
import { HERE, KEYS, pause, WINDOWS } from "../claude.mjs";
import { bash } from "../tools.mjs";

export const title = "what stands around the prompt, and who can hear it";
export const minutes = 18;

const last = (kept) => {
  const c = kept.body.messages.filter((m) => m.role === "user").at(-1)?.content;
  return typeof c === "string" ? c : (c ?? []).map((b) => b.text ?? "").join("\n");
};
const warm = { input_tokens: 50, cache_read_input_tokens: 30000 };
const aside = (kept) => ({ usage: warm, text: /suggest/i.test(last(kept)) ? "now count the herons" : "Two herons were counted and one is missing." });
const talk = [{ usage: warm, text: "I looked at the reeds and counted two herons. The third one is missing, so I would look at the pond next." }, aside, aside, aside];

/** The screen in three parts, as Tether would cut it: the box is what stands between the last two long rules. */
function cut(screen) {
  const lines = screen.split("\n");
  const rules = lines.flatMap((l, i) => (/─{20,}/.test(l) ? [i] : []));
  const [from, to] = rules.slice(-2);
  if (to === undefined) return { whole: false, rules: rules.length, below: lines.slice(-8) };
  return { whole: /^[\s│]*[❯>!]/.test(lines[from + 1] ?? ""), above: lines.slice(Math.max(0, from - 8), from), rule: lines[from].slice(-60), box: lines.slice(from + 1, to), below: lines.slice(to + 1) };
}

/** Each different thing a place was told, without what only counts on. */
function sites(s, from) {
  const out = {};
  for (const e of s.events.filter((e) => e.at >= from.at && e.what === "mod.site")) {
    const { scroll, view, viewport, tokenSamples, ...props } = e.props;
    (out[e.component] ??= []).push(JSON.stringify(props).slice(0, 900));
  }
  return Object.fromEntries(Object.entries(out).map(([k, v]) => [k, [...new Set(v)].slice(0, 14)]));
}

const rows = (s) => s.events.filter((e) => e.what === "row" && e.type === "system").map((e) => { const { uuid, parentUuid, sessionId, cwd, version, gitBranch, ...r } = e.row; return JSON.stringify(r).slice(0, 700); });

async function around(t, name, { env = {}, settings = {}, args = [], cols = 120, before } = {}, play) {
  const out = (t.found[name] = {});
  const model = await t.model({ talk, work: [
    { usage: warm, text: "Two things.", tools: [bash("echo begun; sleep 600", { run_in_background: true, description: "Wait for the heron" }), { name: "Agent", input: { description: "Look for the heron", prompt: "play:child", subagent_type: "general-purpose", run_in_background: true } }] },
    { usage: warm, text: "Both run." }, aside, aside, aside,
  ], child: [{ text: "one", tools: [bash("sleep 45; echo one")] }, { text: "The end." }] });
  const s = await t.session(model, {
    cols, before, plugins: [path.join(HERE, "around")],
    args: ["--permission-mode", "default", "--allowed-tools", "Bash,Agent", ...args],
    env: { CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: undefined, CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION: "true", BENCH_NOTE: "1", ...env },
    settings: { feedbackSurveyRate: 0, statusLine: { type: "command", command: `"${process.execPath}" "${path.join(HERE, "statusline.mjs")}"` }, ...settings },
  });
  const from = s.note("sent");
  const see = async (what) => { const now = await s.still(700, 6000); t.save(`${name}-${what}.txt`, now); return cut(now); };
  try {
    await s.ready();
    await play(s, out, see, model);
  } catch (e) {
    out.fault = String(e).slice(0, 3000);
  }
  out.sites = sites(s, from);
  out["system rows"] = rows(s);
  out["side questions"] = model.requests.filter((r) => r.step > 0 || !r.main).map((r) => `${r.name} ${r.step} ${r.main} ${last(r).slice(-160)}`).slice(0, 20);
  s.press(KEYS.esc);
  await s.end();
}

const turn = async (s, what) => {
  const from = s.note("turn");
  await s.type(`play:${what}`);
  await s.after(from, (e) => e.what === "mod.turn.complete" && !e.agentId, 25000, "the end of the turn");
  await pause(2500);
};
const pressed = (s, from) => s.events.filter((e) => e.at >= from.at && e.what === "mod.pressed-note").map((e) => e.hotkey);

export async function run(t) {
  await around(t, "suggested", { env: { BENCH_NOTE: "0" } }, async (s, out, see) => {
    for (let i = 0; i < 3; i++) await turn(s, "talk");
    out.suggested = s.events.filter((e) => e.what === "mod.prompt.suggest").map((e) => e.text);
    out.dim = await see("dim");
    out["read while dim"] = await s.door.order("read").catch(String);
    s.press("\t");
    out.taken = await see("taken");
    out["read when taken"] = await s.door.order("read").catch(String);
    await s.door.order("fill", { text: "" }).catch(String);
    const from = s.note("recap");
    await s.type("/recap");
    await pause(4000);
    out.recap = await see("recap");
    out["recap, rows"] = s.events.filter((e) => e.at >= from.at && e.what === "row").map((e) => JSON.stringify(e.row).slice(0, 500));
  });

  for (const [name, o] of Object.entries({ note: {}, "note, narrow": { cols: 64 }, "note, fullscreen": { env: { CLAUDE_CODE_NO_FLICKER: "1" } } }))
    await around(t, name, o, async (s, out, see) => {
      await turn(s, "work");
      out.first = await see("first");
      let from = s.note("digit");
      s.press("1");
      await pause(800);
      out["digit in the empty box"] = { pressed: pressed(s, from), box: (await see("digit")).box };
      await s.door.order("fill", { text: "half a sentence " }).catch(String);
      await pause(500);
      from = s.note("digit");
      s.press("2");
      await pause(800);
      out["digit behind a draft"] = { pressed: pressed(s, from), box: (await see("draft")).box };
      await s.door.order("fill", { text: "" }).catch(String);
      await pause(500);
      s.press(KEYS.down);
      out["arrow down"] = await see("down");
      s.press(KEYS.enter);
      out["enter there"] = await see("enter");
      s.press(KEYS.esc);
      await pause(500);
      out["after esc"] = await see("esc");
    });

  await around(t, "survey", { settings: { feedbackSurveyRate: 1 }, env: { BENCH_NOTE: "0" } }, async (s, out, see) => {
    for (let i = 0; i < 6; i++) await turn(s, "talk");
    out.screen = await see("survey");
    if (/How is Claude/.test(s.screen())) {
      s.press("0");
      out.dismissed = await see("dismissed");
    }
  });

  if (!WINDOWS)
    await around(t, "no transcript", { env: { BENCH_NOTE: "0" } }, async (s, out, see) => {
      await turn(s, "talk");
      const file = s.transcript();
      fs.chmodSync(file, 0o400);
      fs.chmodSync(path.dirname(file), 0o500);
      await turn(s, "talk");
      await turn(s, "talk");
      out.screen = await see("warning");
      fs.chmodSync(path.dirname(file), 0o700);
      fs.chmodSync(file, 0o600);
    });

  for (const mode of ["tap", "hold"])
    await around(t, `voice ${mode}`, { env: { BENCH_NOTE: "0" } }, async (s, out, see) => {
      await s.type(`/voice ${mode}`);
      await pause(2500);
      out.asked = await see("asked");
      s.press(" ");
      out.space = await see("space");
      for (let i = 0; i < 30; i++) (s.press(" "), await pause(33));
      out.held = await see("held");
    });
  await around(t, "voice from the settings", { env: { BENCH_NOTE: "0" }, settings: { voice: { enabled: true, mode: "tap" } } }, async (s, out, see) => {
    out.first = await see("first");
    s.press(" ");
    out.space = await see("space");
  });
}
