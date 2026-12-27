import fs from "node:fs";
import { describe, expect, it } from "vitest";
import { compare, names, PAGES, versions } from "./compare.mjs";
import { clean, newer } from "./form.mjs";
import { mapWaits, waits } from "./gate.mjs";

const json = (f) => JSON.parse(fs.readFileSync(f, "utf8"));
const map = json("compat/claude-code.json");
const known = json("compat/names.json");
const entry = (id) => map.entries.find((e) => e.id === id);

const pages = {
  "commands.md": "| `/clear [name]` | Start anew. Aliases: `/reset`, `/new` |\n| `/effort [low\\|high]` | How hard |\n| `/tasks` | Work. Also available as `/bashes` |\n| `/design consent`, `/design-login` | Removed |\n",
  "keybindings.md": "| `chat:cancel` | Escape | Cancel |\n",
  "tools-reference.md": "| Tool | Description |\n| - | - |\n| `Bash` | Runs |\n\n| `SubagentStart` or more | Not a tool |\n",
  "settings-reference.md": "### `theme`\n#### Fields for `theme`\n",
  "changelog.md": "**2.2.0**\n\n* Changed the permission prompt\n* Nicer colours\n\n**2.1.359**\n\n* Added `/tide`\n* The transcript has a new row\n\n**2.1.358**\n\n* Changed hooks\n",
  "claude-code.d.ts": "      'not.this': X;\n  export type EngineResultOf = {\n      'turn.step': A;\n  };\n      waitingFor?: 'dialog open' | 'input needed';\n",
};

describe("the map of Claude Code", () => {
  it("has an entry for every name of its version", () => {
    expect(known.version).toBe(map.version);
    expect(known.names.length).toBeGreaterThan(690);
    expect(known.names.filter((id) => !entry(id))).toEqual([]);
  });

  it("names nothing twice, and gives everything a way that exists", () => {
    const ids = map.entries.map((e) => e.id);
    expect(ids.filter((id, i) => ids.indexOf(id) !== i)).toEqual([]);
    const ways = {
      command: ["text", "view", "terminal", "gone"],
      key: ["view", "terminal"],
      dialog: ["card", "terminal"],
      waiting: ["card", "terminal"],
      tool: ["row"],
      row: ["row", "work", "none"],
      setting: ["used", "look", "claude"],
      event: ["used", "unused"],
    };
    expect(map.entries.filter((e) => !ways[e.id.split(":")[0]]?.includes(e.way) || (e.bare && !ways.command.includes(e.bare)))).toEqual([]);
    const commands = map.entries.filter((e) => e.id.startsWith("command:"));
    // What the page has for them is there.
    const controls = /CONTROLS = \[([^\]]*)\]/.exec(fs.readFileSync("src/talk/panels.ts", "utf8"))[1].match(/[a-z]+/g);
    const pressed = map.entries.filter((e) => /^(command|key):/.test(e.id));
    expect(pressed.filter((e) => (e.to && !controls.includes(e.to)) || ((e.bare === "view" || (e.way === "view" && e.id.startsWith("command:"))) && !e.to))).toEqual([]);
    expect(controls.filter((c) => !pressed.some((e) => e.to === c))).toEqual([]);
    expect(commands.filter((e) => (e.way === "gone") !== !!e.gone)).toEqual([]);
    expect(commands.filter((e) => e.as && (!entry(e.as) || entry(e.as).as || entry(e.as).way !== e.way))).toEqual([]);
  });

  it("says for every dialog how Tether hears of it, and has one for every reason to wait", () => {
    const heard = map.entries.filter((e) => e.id.startsWith("waiting:")).map((e) => e.id.slice(8));
    const dialogs = map.entries.filter((e) => e.id.startsWith("dialog:"));
    expect(dialogs.filter((d) => ![...heard, "start", "nothing"].includes(d.waits))).toEqual([]);
    expect(heard.filter((w) => !dialogs.some((d) => d.waits === w))).toEqual([]);
    // A card can only be where the permission hook is heard.
    expect(dialogs.filter((d) => d.way === "card" && entry("waiting:" + d.waits)?.way !== "card")).toEqual([]);
  });
});

describe("looking for what is new", () => {
  it("finds the names on the pages", () => {
    expect(Object.keys(pages).sort()).toEqual(Object.keys(PAGES).sort());
    expect(names(pages)).toEqual([
      "command:/bashes", "command:/clear", "command:/design consent", "command:/design-login", "command:/effort", "command:/new", "command:/reset", "command:/tasks",
      "event:turn.step", "key:chat:cancel", "setting:theme", "tool:Bash", "waiting:dialog open", "waiting:input needed",
    ]);
  });

  it("says what came, what went, and which lines matter", () => {
    const had = { version: "2.1.358", entries: [...names(pages).filter((n) => n !== "tool:Bash").map((id) => ({ id })), { id: "tool:Old" }, { id: "tool:Older", gone: "2.0.0" }, { id: "row:user" }] };
    expect(compare(pages, had)).toEqual({ from: "2.1.358", to: "2.2.0", new: ["tool:Bash"], gone: ["tool:Old"], lines: ["2.2.0: Changed the permission prompt", "2.1.359: The transcript has a new row"] });
  });

  it("does not take a page of another form for an empty one", () => {
    expect(() => compare({ ...pages, "tools-reference.md": "<html>" }, map)).toThrow(/tool/);
    expect(() => compare({ ...pages, "changelog.md": "" }, map)).toThrow(/changelog/);
  });

  it("knows which version is newer", () => {
    expect([newer("2.1.10", "2.1.9"), newer("2.2.0", "2.1.99"), newer("2.1.9", "2.1.9"), newer("2.1.9", "2.1.10")]).toEqual([true, true, false, false]);
    expect(versions(pages["changelog.md"]).map((v) => v.version)).toEqual(["2.2.0", "2.1.359", "2.1.358"]);
  });

  it("lets only the form of news through", () => {
    const news = { from: "2.1.358", to: "2.1.359", new: ["command:/tide"], gone: [], lines: ["2.1.359: Added a prompt"], bench: "passed" };
    expect(clean(JSON.stringify({ ...news, more: "x" }))).toEqual(news);
    for (const bad of [{ to: "$(id)" }, { new: ["command:/tide; rm"] }, { new: "x" }, { gone: ["row:user"] }, { lines: ["a\u001b[2J"] }, { lines: ["x".repeat(301)] }, { lines: [{}] }, { bench: "yes" }])
      expect(() => clean(JSON.stringify({ ...news, ...bad })), JSON.stringify(bad)).toThrow();
  });
});

describe("the gate", () => {
  const before = { version: "1.0.0", since: { mod: "1" }, off: [{ ability: "live", from: "1.0.0", why: "x" }], entries: [{ id: "command:/a", way: "text" }] };
  const news = { new: ["command:/b"] };
  const after = (o = {}) => ({ ...before, version: "1.0.1", entries: [...before.entries, { id: "command:/b", way: "terminal" }], ...o });
  const changed = [{ how: "M", file: "compat/claude-code.json" }];

  it("lets new entries, new examples and a brake pass", () => {
    const more = after({ off: [...before.off, { ability: "fill", from: "1.0.1", why: "y" }] });
    expect(waits([...changed, { how: "A", file: "src-tauri/tests/fixtures/transcripts/1.0.1.jsonl" }], before, more, news)).toEqual([]);
  });

  it("keeps back everything else in the map", () => {
    const why = (o) => mapWaits(before, after(o), news).length;
    expect(why({ entries: [{ id: "command:/a", way: "terminal" }] })).toBe(1);
    expect(why({ entries: [] })).toBe(1);
    expect(why({ entries: [...before.entries, { id: "command:/c", way: "text" }] })).toBe(1);
    expect(why({ entries: [...before.entries, { id: "command:/b", way: "view" }] })).toBe(1);
    expect(why({ entries: [...before.entries, { id: "command:/b", way: "text", now: true }] })).toBe(1);
    expect(why({ entries: [...before.entries, ...before.entries] })).toBe(1);
    expect(why({ off: [] })).toBe(1);
    expect(why({ since: { mod: "0" } })).toBe(1);
  });

  it("keeps back every other file, and every change of an example", () => {
    for (const [how, file] of [
      ["M", "src-tauri/tests/fixtures/transcripts/1.0.0.jsonl"], ["D", "src-tauri/tests/fixtures/transcripts/1.0.0.jsonl"], ["D", "compat/claude-code.json"],
      ["A", "src-tauri/tests/fixtures/transcripts/../../x.jsonl"], ["A", "src-tauri/tests/fixtures/transcripts/a.rs"], ["M", "compat/names.json"],
      ["A", "src/talk/x.test.ts"], ["M", "scripts/claude-watch/gate.mjs"], ["M", ".github/workflows/build.yml"], ["M", "package.json"], ["M", "bench/model.mjs"],
    ])
      expect(waits([{ how, file }], before, before, news), how + " " + file).toHaveLength(1);
  });
});
