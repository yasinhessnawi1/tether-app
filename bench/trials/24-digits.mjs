// Trial 24: a digit for a note while an agent works beside the prompt. Which dialogs take 0? Tether relies on "none".
// How fast a dialog takes a digit is trial 26.
import fs from "node:fs";
import path from "node:path";
import { HERE, KEYS, pause } from "../claude.mjs";
import { bash, results, witnesses } from "../tools.mjs";

export const title = "a digit beside an agent, and the dialogs that could take it";
export const minutes = 28;

const lines = (screen, n = 22) => screen.split("\n").filter((l) => l.trim()).slice(-n);
const options = (n) => ["Heron", "Stork", "Crane"].slice(0, n).map((label) => ({ label, description: `A ${label}` }));
const question = (name, more = {}) => ({ question: `Which ${name}?`, header: name, multiSelect: false, options: options(3), ...more });
const script = "export const meta = { name: 'count', description: 'Counts herons', phases: [{ title: 'Count' }] }\nphase('Count')\nawait agent('play:quiet', { label: 'one' })\n";
const garden = (t, name) => ["--mcp-config", JSON.stringify({ mcpServers: { garden: { command: process.execPath, args: [path.join(HERE, "form-server.mjs"), path.join(t.dir, `server-${name.replace(/\W+/g, "-")}.jsonl`)] } } })];

/** Each kind of dialog: what the model does, and words that stand on the screen only while it is open. */
const KINDS = {
  command: { does: () => bash("touch made"), is: /touch made[\s\S]*proceed/ },
  "a new file": { does: (c) => ({ name: "Write", input: { file_path: path.join(c, "new.txt"), content: "x\n" } }), is: /Do you want to create/ },
  "an edit": { does: (c) => ({ name: "Edit", input: { file_path: path.join(c, "old.txt"), old_string: "one", new_string: "two" } }), is: /Do you want to make this edit/, read: true },
  "a file outside": { does: (c) => ({ name: "Read", input: { file_path: path.join(c, "..", "beside", "far.txt") } }), is: /Do you want to proceed|Do you want to allow/ },
  "a page of the web": { does: () => ({ name: "WebFetch", input: { url: "https://garden.example/", prompt: "Look" } }), is: /Do you want to allow|proceed/ },
  "a tool of a server": { does: () => ({ name: "mcp__garden__form", input: {} }), is: /Do you want to proceed/, garden: true },
  "a form": { does: () => ({ name: "mcp__garden__form", input: {} }), is: /Which bed shall I plant/, garden: true, args: ["--allowed-tools", "mcp__garden"] },
  "an address": { does: () => ({ name: "mcp__garden__address", input: {} }), is: /Sign in at the garden/, garden: true, args: ["--allowed-tools", "mcp__garden"] },
  "a question": { does: () => ({ name: "AskUserQuestion", input: { questions: [question("bird")] } }), is: /Which bird\?/ },
  "a question, several answers": { does: () => ({ name: "AskUserQuestion", input: { questions: [question("bird", { multiSelect: true })] } }), is: /Which bird\?/ },
  "two questions": { does: () => ({ name: "AskUserQuestion", input: { questions: [question("bird"), question("pond")] } }), is: /Which bird\?/ },
  "a plan": { plan: true, is: /Would you like to proceed/ },
  "a workflow": { does: () => ({ name: "Workflow", input: { script } }), is: /workflow\?|Run .*workflow|proceed/i },
  "a skill": { does: () => ({ name: "Skill", input: { skill: "wade" } }), is: /Use skill|Do you want to proceed/ },
  "a removal in auto mode": { does: (c) => bash(`rm -rf ${c.replaceAll("\\", "/")}/../work/`), is: /Dangerous rm|proceed/, args: ["--permission-mode", "auto"], yes: true },
  "the network of the sandbox": { does: () => bash("curl -m 9 -s https://garden.example/; echo over"), is: /garden\.example[\s\S]*(allow|network)/i, settings: { sandbox: { enabled: true, autoAllowBashIfSandboxed: true } }, may: true },
  "the network of the sandbox, a command beside": { does: () => bash("sleep 3; curl -m 9 -s https://garden.example/; echo over", { run_in_background: true }), is: /garden\.example[\s\S]*(allow|network)/i, settings: { sandbox: { enabled: true, autoAllowBashIfSandboxed: true } }, may: true },
};
const BY_AGENT = ["command", "an edit", "a tool of a server", "a form", "an address", "a question", "a skill", "a removal in auto mode", "the network of the sandbox"];
const yes = { hookSpecificOutput: { hookEventName: "PermissionRequest", decision: { behavior: "allow" } } };

async function one(t, kind, agent) {
  const k = KINDS[kind];
  const name = kind + (agent ? ", by an agent" : "");
  const out = {};
  let cwd = "";
  const steps = [
    ...(k.read ? [() => ({ tools: [{ name: "Read", input: { file_path: path.join(cwd, "old.txt") } }] })] : []),
    ...(k.plan ? [
      (r) => {
        const to = (JSON.stringify(r.body.messages) + JSON.stringify(r.body.system ?? "")).match(/[^\s"'`\\]*(?:\\\\[^\s"'`\\]+)*[/\\]+plans[/\\]+[\w-]+\.md/)?.[0]?.replace(/\\\\/g, "\\");
        return { tools: [{ name: "Write", input: { file_path: to ?? "/nowhere/plan.md", content: "1. Count the herons\n" } }] };
      },
      { tools: [{ name: "ExitPlanMode", input: {} }] },
    ] : [() => ({ tools: [k.does(cwd)] })]),
    { text: "That was it." },
  ];
  const model = await t.model(agent
    ? { ask: [{ tools: [{ name: "Agent", input: { description: "Asks", prompt: "play:child", subagent_type: "general-purpose", run_in_background: true } }] }, { text: "It works." }], child: [{ before: 2500, text: "I look." , tools: [bash("echo begun")] }, ...steps] }
    : { ask: steps });
  model.side = () => "<block>no</block>";
  const s = await t.session(model, {
    args: ["--permission-mode", k.plan ? "plan" : "default", ...(agent ? ["--allowed-tools", "Agent,Bash(echo:*)"] : []), ...(k.args ?? []), ...(k.garden ? garden(t, name) : [])],
    settings: k.settings ?? {},
    before: (x) => {
      cwd = x.cwd;
      fs.writeFileSync(path.join(x.cwd, "old.txt"), "one\n");
      fs.mkdirSync(path.join(x.root, "beside"), { recursive: true });
      fs.writeFileSync(path.join(x.root, "beside", "far.txt"), "far\n");
      const skill = path.join(x.home, ".claude", "skills", "wade");
      fs.mkdirSync(skill, { recursive: true });
      fs.writeFileSync(path.join(skill, "SKILL.md"), "---\nname: wade\ndescription: Wades\nallowed-tools: Bash(touch:*)\n---\nWade.\n");
    },
    decide: async () => (await pause(300), k.yes ? yes : null),
  });
  try {
    await s.ready();
    const from = s.note("sent");
    await s.type("play:ask");
    const there = await s.until(() => k.is.test(s.screen()), 15000, `the dialog of ${name}`).catch(() => null);
    out["the hook heard"] = s.events.filter((e) => e.what === "hook").map((e) => `${e.at - from.at} ms ${e.tool}${e.ask.agent_id ? " (agent)" : ""}`);
    if (!there) {
      out.dialog = "none came";
      out.screen = lines(s.screen());
      out["the model read"] = results(model, agent ? "child" : "ask", steps.length - 1 + (agent ? 1 : 0)).map((x) => x.slice(0, 300));
      if (!k.may && !agent) out.fault = `no dialog of ${name}\n${s.screen()}`;
      return out;
    }
    await pause(1800);
    const before = await s.still(300, 1500);
    t.save(`${name.replace(/\W+/g, "-")}.txt`, before);
    out.dialog = lines(before, 14);
    out.says = witnesses(s, from);
    const asked = model.requests.length;
    for (const digit of ["0", "0"]) s.press(digit), await pause(700);
    const after = await s.still(300, 1500);
    out["after 0"] = { open: k.is.test(after), "the model went on": model.requests.length > asked, "the screen is the same": after === before, ...(after === before ? {} : { screen: lines(after) }) };
    if (k.is.test(after)) {
      s.press("1");
      await pause(1500);
      const last = await s.still(300, 1500);
      out["after 1"] = { open: k.is.test(last), "the model went on": model.requests.length > asked, ...(k.is.test(last) ? { screen: lines(last) } : {}) };
    }
  } catch (e) {
    out.fault = String(e).slice(0, 2500);
  } finally {
    s.press(KEYS.esc);
    await pause(200);
    await s.end();
  }
  return out;
}

/** Dialogs that a person opens. */
async function opened(t, out) {
  const model = await t.model({ hello: [{ text: "Hello." }] });
  const s = await t.session(model, { args: ["--permission-mode", "default"] });
  await s.ready();
  await s.type("play:hello");
  await pause(2500);
  for (const name of ["model", "permissions", "mcp", "config", "theme", "hooks", "agents", "resume", "plugin", "rewind", "export", "effort"]) {
    await s.door.order("fill", { text: `/${name}` }).catch(String);
    s.press(KEYS.send);
    await pause(1800);
    const before = await s.still(300, 1500);
    const box = await s.door.order("fill", { text: "" }).catch(() => ({}));
    if (box.isFilled) { out[name] = "no dialog"; continue; }
    s.press("0");
    await pause(700);
    const after = await s.still(300, 1500);
    out[name] = { "the screen is the same": after === before, ...(after === before ? {} : { before: lines(before, 10), after: lines(after, 10) }) };
    for (let i = 0; i < 4 && !(await s.door.order("fill", { text: "" }).catch(() => ({}))).isFilled; i++) (s.press(KEYS.esc), await pause(500));
  }
  await s.end();
}

export async function run(t) {
  await opened(t, (t.found["opened by the person"] = {})).catch((e) => (t.found["opened by the person"].fault = String(e).slice(0, 2000)));
  const todo = [...Object.keys(KINDS).map((k) => [k, false]), ...BY_AGENT.map((k) => [k, true])];
  for (const [k, a] of todo) t.found[k + (a ? ", by an agent" : "")] = null;
  await Promise.all([0, 1, 2].map(async () => {
    while (todo.length) {
      const [k, a] = todo.shift();
      t.found[k + (a ? ", by an agent" : "")] = await one(t, k, a).catch((e) => ({ fault: String(e).slice(0, 2000) }));
    }
  }));
}
