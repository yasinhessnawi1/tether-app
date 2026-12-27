// Trial 24: a digit for a note while an agent works beside the prompt. Which dialogs take 0? Does a digit that comes
// just before or just after a permission answer it? Does Tether's hook always speak before the dialog is drawn?
import fs from "node:fs";
import path from "node:path";
import { HERE, KEYS, pause } from "../claude.mjs";
import { bash, results, stats, witnesses } from "../tools.mjs";

export const title = "a digit beside an agent, and the dialogs that could take it";
export const minutes = 24;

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
  "a question with previews": { does: () => ({ name: "AskUserQuestion", input: { questions: [question("bird", { options: options(3).map((o) => ({ ...o, preview: `# ${o.label}` })) })] } }), is: /Which bird\?/ },
  "plan mode": { does: () => ({ name: "EnterPlanMode", input: {} }), is: /plan mode\?/i },
  "a plan": { plan: true, is: /Would you like to proceed/ },
  "a workflow": { does: () => ({ name: "Workflow", input: { script } }), is: /workflow\?|Run .*workflow|proceed/i },
  "a skill": { does: () => ({ name: "Skill", input: { skill: "wade" } }), is: /Use skill|Do you want to proceed/ },
  "a removal in auto mode": { does: (c) => bash(`rm -rf ${c.replaceAll("\\", "/")}/../work/`), is: /Dangerous rm|proceed/, args: ["--permission-mode", "auto"], yes: true },
  "the network of the sandbox": { does: () => bash("curl -m 9 -s https://garden.example/; echo over"), is: /garden\.example[\s\S]*(allow|network)/i, settings: { sandbox: { enabled: true, autoAllowBashIfSandboxed: true } }, may: true },
  "the network of the sandbox, a command beside": { does: () => bash("sleep 3; curl -m 9 -s https://garden.example/; echo over", { run_in_background: true }), is: /garden\.example[\s\S]*(allow|network)/i, settings: { sandbox: { enabled: true, autoAllowBashIfSandboxed: true } }, may: true },
};
const BY_AGENT = ["command", "an edit", "a tool of a server", "a form", "an address", "a question", "plan mode", "a skill", "a removal in auto mode", "the network of the sandbox"];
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

/** Many permissions of one agent, and a digit for the note at another moment of each. */
async function race(t, out) {
  // Milliseconds after the hook lets go; "seen" counts from the moment the dialog is drawn.
  const WHEN = [["let go", -250], ["let go", -50], ["let go", -5], ["let go", 0], ["let go", 15], ["seen", 0], ["seen", 30], ["seen", 100], ["seen", 250], ["seen", 500], ["seen", 900], ["seen", 1500]];
  const N = WHEN.length * 6;
  const model = await t.model({
    ask: [{ tools: [{ name: "Agent", input: { description: "Asks", prompt: "play:child", subagent_type: "general-purpose", run_in_background: true } }] }, { text: "It works." }],
    child: Array.from({ length: N }, (_, i) => ({ tools: [bash(`touch made-${i}-`)] })),
  });
  let n = -1;
  let pressed = 0;
  const go = { early: false };
  const s = await t.session(model, {
    plugins: [path.join(HERE, "around")], env: { BENCH_NOTE: "1" },
    args: ["--permission-mode", "default", "--allowed-tools", "Agent"],
    decide: async () => {
      n += 1;
      // The screen is looked at all the while the hook thinks.
      const end = Date.now() + 600 + (n % 3) * 400;
      while (Date.now() < end) (/Do you want|touch made-\d+-[\s\S]*proceed/.test(s.screen()) && (go.early = true)), await pause(5);
      const [from, ms] = WHEN[n % WHEN.length];
      if (from === "let go" && ms < 0) (s.press("1"), (pressed = Date.now()), await pause(-ms));
      return null;
    },
  });
  const rows = [];
  const drawn = [];
  try {
    await s.ready();
    await s.type("play:ask");
    for (let i = 0; i < N; i++) {
      const [from, ms] = WHEN[i % WHEN.length];
      const free = await s.after(0, (e) => e.what === "hook.answered" && s.events.filter((x) => x.what === "hook.answered").indexOf(e) === i, 20000, `the hook ${i}`);
      if (from === "let go" && ms >= 0) (await pause(ms), s.press("1"), (pressed = Date.now()));
      const is = () => new RegExp(`touch made-${i}-[\\s\\S]*proceed`).test(s.screen());
      const came = await s.until(is, 6000, `the dialog ${i}`).then(() => Date.now(), () => null);
      if (came) drawn.push(came - free.at);
      if (from === "seen") (await pause(ms), s.press("1"), (pressed = Date.now()));
      await pause(900);
      const file = path.join(s.cwd, `made-${i}-`);
      const answered = fs.existsSync(file);
      rows.push({ when: `${from} ${ms}`, answered, "dialog after the key": came ? came - pressed : null, note: s.events.filter((e) => e.what === "mod.pressed-note" && e.made >= pressed - 5).length });
      if (!answered) {
        for (let j = 0; j < 4 && !fs.existsSync(file); j++) (s.press("1"), await pause(900));
        if (!fs.existsSync(file)) throw new Error(`the permission ${i} takes no digit any more\n${s.screen()}`);
      }
    }
  } catch (e) {
    out.fault = String(e).slice(0, 2500);
  }
  out["a dialog stood there before the hook had let go"] = go.early;
  out["ms from the hook to the dialog"] = stats(drawn);
  out.keys = Object.fromEntries(WHEN.map(([f, ms]) => {
    const r = rows.filter((x) => x.when === `${f} ${ms}`);
    return [`${f} ${ms}`, { tries: r.length, "answered the permission": r.filter((x) => x.answered).length, "went to the note": r.filter((x) => x.note).length, "dialog after the key": stats(r.map((x) => x["dialog after the key"]).filter((x) => x !== null)) }];
  }));
  await s.end();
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
  await race(t, (t.found["a digit at each moment"] = {}));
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
