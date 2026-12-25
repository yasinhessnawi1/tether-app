// Trial 5: which commands open something in the terminal, who reports it, how fast, and does the report end?
import { KEYS, pause } from "../claude.mjs";
import { witnesses } from "../tools.mjs";

export const title = "commands that open something in the terminal";
export const minutes = 35;

const TERMINAL = "background desktop btw logout remote-control rewind voice access artifacts buddy bug changelog chrome feedback hooks ide install-github-app keybindings login mobile notifications passes plugin powerup privacy-settings rate-limit-options remote-env sandbox scroll-speed setup-bedrock setup-vertex skills status stop tags teleport theme tui ultrareview workflows".split(" ");
const PICKERS = "model effort output-style config permissions memory mcp resume tasks context usage diff export copy help agents add-dir color fast statusline doctor".split(" ");
const WITH_WORDS = ["btw what is a heron", "rename a heron"];

export async function run(t) {
  const list = [...TERMINAL, ...PICKERS, ...WITH_WORDS];
  const rows = {};
  let commands = null;
  const one = async (name) => {
    const model = await t.model({ hello: [{ text: "Hello." }] });
    if (WITH_WORDS.includes(name)) model.side = () => "A grey bird.";
    // These two are switched off together with the traffic that Claude Code can do without.
    const env = ["bug", "feedback"].includes(name) ? { CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: undefined } : {};
    const s = await t.session(model, { env, args: ["--permission-mode", "default"] });
    try {
      await s.ready();
      commands ??= await s.door.order("commands");
      // Something to rewind, copy and export.
      const first = s.note("sent");
      await s.type("play:hello");
      await s.idle(first);
      await pause(400);
      const before = s.screen();
      const from = s.note("sent");
      await s.door.order("fill", { text: `/${name}` });
      const key = s.press(KEYS.send);
      await pause(3000);
      const open = s.screen();
      t.save(`${name}.txt`, open);
      const said = witnesses(s, key);
      const seen = (what, fits) => s.events.find((e) => e.at >= key.at && e.what === what && fits(e));
      const file = seen("file", (e) => e.status === "waiting");
      const mod = seen("mod.session.state", (e) => e.status === "waiting");
      const osc = seen("osc", (e) => e.state === "blocked");
      const ran = seen("mod.command.run", () => true);
      const done = seen("mod.command.done", () => true);
      const row = {
        "in the list": !!commands?.some((c) => c.name === name.split(" ")[0]), ran: !!ran, "came back": !!done, printed: done?.text?.slice(0, 160),
        file: file && `${file.waitingFor}, ${file.at - key.at} ms`, mod: mod && `${mod.waitingFor}, ${mod.made - key.at} ms`, osc: osc && `${osc.state} ${osc.kind ?? ""}, ${osc.at - key.at} ms`,
        "Claude ended": s.over, "session file now": `${s.file?.status} ${s.file?.waitingFor ?? ""}`.trim(), "model asked": s.events.some((e) => e.at >= key.at && e.what === "model.asked" && e.main),
        said,
      };
      if (!s.over) {
        // A dialog covers the box: it cannot be filled then.
        const probe = await s.door.order("fill", { text: "x" }).catch((e) => ({ refusal: String(e) }));
        row["the box takes text"] = probe.isFilled ? true : probe.refusal ?? false;
        if (probe.isFilled) await s.door.order("fill", { text: "" });
        // Closed as a person would.
        const closed = s.note("closing");
        for (let i = 0; i < 4 && !(await s.door.order("fill", { text: "" }).catch(() => ({}))).isFilled; i++) (s.press(KEYS.esc), await pause(700));
        await pause(500);
        row["closed with Esc"] = !!(await s.door.order("fill", { text: "" }).catch(() => ({}))).isFilled;
        const back = (what) => s.events.find((e) => e.at >= closed.at && e.what === what && e.status !== "waiting");
        if (file) row["the file's report ends"] = !!back("file") || s.file?.status !== "waiting";
        if (mod) row["the mod's report ends"] = !!back("mod.session.state");
        t.save(`${name}-closed.txt`, s.screen());
      }
      row["the screen changed"] = open !== before;
      rows[name] = row;
      s.note("end of trial", { from });
    } catch (e) {
      rows[name] = { fault: String(e).slice(0, 900) };
    }
    await s.end().catch(() => {});
  };
  const todo = [...list];
  await Promise.all([0, 1, 2].map(async () => {
    while (todo.length) await one(todo.shift());
  }));
  for (const name of list) t.found[name] = rows[name];
  t.save("commands.json", commands);
}
