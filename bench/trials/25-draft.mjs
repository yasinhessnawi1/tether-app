// Trial 25: words of the person stand in the box when Claude asks. Does the answer that Tether gives through its hook
// still count, do the words stay, and what does a digit do then?
import { KEYS, pause } from "../claude.mjs";
import { bash } from "../tools.mjs";

export const title = "a dialog over words that are not sent";
export const minutes = 6;

const DRAFT = "half a line of mine";
const asked = [{ question: "Which bird?", header: "bird", multiSelect: false, options: ["Heron", "Stork"].map((label) => ({ label, description: `A ${label}` })) }];
const says = (behavior, more = {}) => ({ hookSpecificOutput: { hookEventName: "PermissionRequest", decision: { behavior, ...more } } });
const command = { does: () => bash("touch made"), is: /touch made[\s\S]*proceed/ };
const question = { does: () => ({ name: "AskUserQuestion", input: { questions: asked } }), is: /Which bird\?/ };
const CASES = {
  "a command, yes": { ...command, says: says("allow") },
  "a command, no": { ...command, says: says("deny", { message: "The user said no." }) },
  "an agent's command, yes": { ...command, says: says("allow"), agent: true },
  "a question, answered": { ...question, says: says("allow", { updatedInput: { questions: asked, answers: { "Which bird?": "Stork" } } }) },
  "a command, a digit": { ...command, digit: true },
  "a question, a digit": { ...question, digit: true },
};

async function one(t, k) {
  const steps = [{ before: 3000, tools: [k.does()] }, { text: "That was it." }];
  const model = await t.model(k.agent
    ? { ask: [{ tools: [{ name: "Agent", input: { description: "Asks", prompt: "play:child", subagent_type: "general-purpose", run_in_background: true } }] }, { text: "It works." }], child: steps }
    : { ask: steps });
  let s = null;
  let stood = false;
  s = await t.session(model, {
    args: ["--permission-mode", "default", "--allowed-tools", "Agent"],
    decide: async () => {
      if (k.digit) return null;
      for (const end = Date.now() + 5000; !k.is.test(s.screen()) && Date.now() < end; ) await pause(20);
      stood = k.is.test(s.screen());
      await pause(1500);
      return k.says;
    },
  });
  const out = {};
  const play = k.agent ? "child" : "ask";
  const box = () => s.door.order("read", {}).then((r) => r.text ?? r, String);
  const went = () => s.events.some((e) => e.what === "model.asked" && e.play === play && e.step === 1);
  const lines = async () => (await s.still(300, 1500)).split("\n").filter((l) => l.trim()).slice(-14);
  try {
    await s.ready();
    await s.type("play:ask");
    await pause(1500);
    s.press(DRAFT);
    if (k.digit) {
      await s.until(() => k.is.test(s.screen()), 15000, "the dialog");
      await pause(1500);
      s.press("1");
      await pause(1500);
      out["a digit answered"] = went();
    } else {
      await s.until(went, 20000, "the answer to count").catch((e) => (out.fault = String(e).slice(0, 2500)));
      await pause(700);
      out["the dialog stood there"] = stood;
      out["the answer counted"] = went();
    }
    out["the box holds"] = await box();
    out.screen = await lines();
  } catch (e) {
    out.fault = String(e).slice(0, 2500);
  } finally {
    s.press(KEYS.esc);
    await pause(200);
    await s.end();
  }
  return out;
}

export async function run(t) {
  for (const [name, k] of Object.entries(CASES)) t.found[name] = await one(t, k).catch((e) => ({ fault: String(e).slice(0, 2000) }));
}
