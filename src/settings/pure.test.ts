import { readFileSync, readdirSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { IDS } from "../commands";
import { HERE, MOST_APART, SIZES, USUAL } from "../look/pure";
import { ARCHIVE_DAYS } from "../sessions/pure";
import { ENTRIES, ENTRY_IDS, PARTS, PART_IDS, entries } from "./pure";

/** The page's own files, without the tests and the window run. */
const files = (readdirSync("src", { recursive: true }) as string[]).map((f) => f.replaceAll("\\", "/")).filter((f) => f.endsWith(".ts") && !/\.test\.ts$|(^|\/)smoke/.test(f));
const text = new Map(files.map((f) => [f, readFileSync("src/" + f, "utf8")]));

/**
 * Every dialog and small form of the window, by the file that opens it and how many it opens. In the settings under
 * these entries, or where it is, and why. One that is new has to be put here first.
 */
const DIALOGS: Record<string, [count: number, where: string]> = {
  "settings/index.ts": [1, "the settings"],
  "settings/of.ts": [1, "- those of another device, from its card and from Go to anything"],
  "devices/check.ts": [1, "connections"],
  "devices/pair.ts": [1, "machine-add"],
  "devices/accounts.ts": [1, "machines"],
  "devices/phone.ts": [1, "phone"],
  "own/dialog.ts": [1, "same-settings"],
  "talk/setting.ts": [1, "pages"],
  "ui/messages.ts": [1, "messages"],
  "apps/index.ts": [1, "apps"],
  "docs/bar.ts": [1, "project"],
  "docs/dev.ts": [1, "project"],
  "docs/form.ts": [1, "- the form that the three above are made of"],
  "main.ts": [2, "- yes or no, and a session that comes from another machine"],
  "go/index.ts": [1, "- go to anything"],
  "move/index.ts": [1, "- something done to one session"],
  "sessions/index.ts": [1, "- the name of one session"],
  "sessions/dialogs.ts": [1, "- a new session"],
  "notes/dialog.ts": [1, "- the notes of one project, in its menu"],
  "idea/index.ts": [2, "- a new idea, and its folder"],
  "agents/rooms.ts": [1, "- one room of the agents"],
  "prs/index.ts": [1, "- one pull request"],
  "mind/index.ts": [1, "- a map to look at"],
};

/** Everything that this device keeps of the page: a choice is in the settings, the rest is not one. */
const KEPT: Record<string, string> = {
  "tether.own.theme": "theme",
  "tether.theme": "theme",
  "tether.look.size": "size",
  "tether.look.sites": "- the size of one web page, in the menu of its tab",
  "tether.look.apart": "apart",
  "tether.look.contrast": "contrast",
  "tether.look.terminal": "terminal-dark",
  "tether.look.colours": "colours-before",
  "tether.look.cursor": "cursor-blinks",
  "tether.look.motion": "calm",
  "tether.talk": "pages",
  "tether.ses.archiveDays": "archive",
  "tether.tabs.": "- the order and the use of tabs",
  "tether.tabs.claude.sorted": "sorted",
  "tether.tabs.shell.sorted": "sorted",
  "tether.apps": "apps",
  "tether.project.pages": "project",
  "tether.project.dev": "project",
  "tether.persona.lines.": "- on the persona's own page",
  "tether.persona.name": "- on the persona's own page",
  "tether.ses.names": "- the name of one session",
  "tether.ses.archive": "- one session put away or kept",
  "tether.source.skip": "- one version, left out in its message",
  "tether.waits.later": "- Later, for one that asks",
  "tether.news.by": "- the order above the news",
  "tether.prs.repos": "- what the list of pull requests shows, above it",
  "tether.prs.filter": "- the same",
  "tether.prs.unfinished": "- what was not sent yet",
  "tether.idea.draft": "- what was not sent yet",
  "tether.idea.draft.by": "- who wrote it",
  "tether.artifact.account": "- which account opened a page last",
  "tether.remote.account": "- which account was shown last",
  "tether.remote.ready": "- what was found",
  "tether.agents.part": "- what was open",
  "tether.rooms.open": "- what was open",
  "tether.rooms.seen": "- what was seen",
  "tether.docs.seen": "- what was seen",
  "tether.disk.seen": "- what was seen",
  "tether.update.told": "- what was said",
  "tether.update.reopen": "- what was open",
  "tether.own.here": "- the look as it was last, for the first moment",
  "tether.own.before": "- what was taken over",
  "tether.layout": "- the places of the splitters, by hand or double click",
  "tether.pages": "- what was open",
  "tether.tab.active": "- what was open",
  "tether.ses.view": "- what was open",
  "tether.ses.open": "- what was open",
  "tether.ses.projects": "- what was joined or separated in the menu of a project",
  "tether.ses.limits": "- what was found",
  "tether.ses.combos": "- what was found",
};

const isEntry = (where: string) => (ENTRY_IDS as string[]).includes(where);

describe("nothing is lost", () => {
  it("every dialog is in the settings, or stays where it is", () => {
    const found = Object.fromEntries([...text].map(([f, t]) => [f, (t.match(/(?<!function )\bopen(Modal|Form)\(/g) ?? []).length] as const).filter(([, n]) => n > 0));
    expect(found).toEqual(Object.fromEntries(Object.entries(DIALOGS).map(([f, [n]]) => [f, n])));
    for (const [, where] of Object.values(DIALOGS)) expect([where, isEntry(where) || where === "the settings" || where.startsWith("- ")]).toEqual([where, true]);
  });

  it("every value that is kept has its place", () => {
    const found = new Set([...text.values()].flatMap((t) => [...t.matchAll(/"(tether\.[a-zA-Z.]+)"/g)].map((m) => m[1])));
    expect([...found].sort()).toEqual(Object.keys(KEPT).sort());
    for (const [key, where] of Object.entries(KEPT)) expect([key, isEntry(where) || where.startsWith("- ")]).toEqual([key, true]);
  });

  it("the settings keep nothing themselves", () => {
    for (const [f, t] of text) if (f.startsWith("settings/")) expect([f, /localStorage/.test(t)]).toEqual([f, false]);
  });
});

describe("the entries", () => {
  it("each part has some, in the order of the parts", () => {
    const order = ENTRY_IDS.map((id) => PART_IDS.indexOf(ENTRIES[id].part));
    expect(order).toEqual([...order].sort((a, b) => a - b));
    for (const mac of [true, false]) for (const p of PART_IDS) expect([p, entries(mac, p).length > 0]).toEqual([p, true]);
    expect(Object.keys(PARTS)).toEqual(["look", "keys", "attention", "sessions", "accounts", "machines", "apps", "about"]);
  });

  it("have names of their own", () => expect(new Set(ENTRY_IDS.map((id) => ENTRIES[id].name)).size).toBe(ENTRY_IDS.length));

  // The window run presses and fills each one; this is the rule it goes by.
  it("a session changes only accounts and machines, by a button that asks", () => {
    expect(ENTRY_IDS.filter((id) => ENTRIES[id].level === "each")).toEqual(["accounts", "account-add", "machines", "machine-add"]);
    // The others with a looser level have nothing to press.
    expect(ENTRY_IDS.filter((id) => ENTRIES[id].level === "free")).toEqual(["keys", "calls", "version"]);
    expect(ENTRY_IDS.filter((id) => (ENTRIES[id].level as string) === "ask")).toEqual([]);
    // Without a level a control would have that of the dialog.
    expect(text.get("settings/index.ts")).toContain('h("section", { "data-agent": "never" })');
    expect(text.get("settings/of.ts")).toContain('h("section", { "data-agent": "never"');
  });

  it("what only the person could press in the menu bar is still the person's", () => {
    const look = IDS.filter((id) => /^(theme|size)-|^(contrast|terminal-dark|colours-before|cursor-blinks|calm|phone|pages)$/.test(id));
    expect(look.length).toBeGreaterThan(12);
    for (const e of entries(true, "look")) expect([e.name, e.level]).toEqual([e.name, "never"]);
    for (const id of ["phone", "pages", "connections", "same-settings", "updates", "messages", "switch"] as const) expect([id, ENTRIES[id].level]).toEqual([id, "never"]);
  });
});

// src-tauri/src/settings.rs reads the same table, and has tests of its own for it.
describe("the table for window and terminal", () => {
  const sets = ENTRY_IDS.flatMap((id) => ENTRIES[id].set ?? []);
  const of = (home: string) => sets.filter((s) => s.at[0] === home);

  it("has each entry for both", () => {
    const window = text.get("settings/index.ts")!;
    for (const id of ENTRY_IDS) {
      expect([id, !!ENTRIES[id].set !== !!ENTRIES[id].show]).toEqual([id, true]);
      // What is added is a button in the list of what is there.
      if (!id.endsWith("-add")) expect([id, new RegExp(`(row|block|choice)\\(\\s*"${id}"`).test(window)]).toEqual([id, true]);
    }
  });

  it("has words of its own for each, plain ones", () => {
    const words = ENTRY_IDS.flatMap((id) => [...(ENTRIES[id].set ?? []).map((s) => s.word), ...(ENTRIES[id].show ? [ENTRIES[id].show.word] : [])]);
    expect(new Set(words).size).toBe(words.length);
    for (const w of [...words, ...sets.flatMap((s) => s.to.map(([v]) => v))]) expect(w).toMatch(/^[a-z0-9-]+$/);
    for (const s of sets) expect([s.word, s.to.some(([w]) => w === s.usual)]).toEqual([s.word, true]);
  });

  it("knows all that this device has for itself, with what is usual", () => {
    const here = [...of("here"), ...of("service")];
    expect(here.map((s) => s.at[1]).sort()).toEqual([...HERE].sort());
    for (const s of here) expect([s.word, s.to.find(([w]) => w === s.usual)![1]]).toEqual([s.word, USUAL[s.at[1] as keyof typeof USUAL]]);
    const values = (word: string) => sets.find((s) => s.word === word)!.to.map(([, v]) => v);
    expect(values("text-size")).toEqual([...SIZES]);
    expect(values("terminal-text")).toEqual(Array.from({ length: 2 * MOST_APART + 1 }, (_, i) => i - MOST_APART));
    expect(values("archive-after")).toEqual([...ARCHIVE_DAYS]);
    expect(values("theme")).toEqual([null, "light", "dark"]);
  });
});
