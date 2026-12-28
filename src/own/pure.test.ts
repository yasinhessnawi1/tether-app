import { describe, expect, it } from "vitest";
import { askingText, before, changed, changedBefore, goingButtons, lastKnown, read, remembered, signature, stateText, whole, type Entries, type OwnMachine } from "./pure";

const storage = (over: Record<string, string> = {}) => {
  const all: Record<string, string> = {
    "tether.ses.names": JSON.stringify({ s1: "Invoices", s2: "", s3: 4 }),
    "tether.ses.archive": JSON.stringify({ "local:/c:s1": { to: "archive", at: 1700 }, "box:/c:s2": { to: "keep", at: 0 }, "local:/c:s3": { to: "gone", at: 1 }, "local:/c:s4": { to: "keep", at: 12.5 } }),
    "tether.project.pages": JSON.stringify({ "local|/work/shop": [{ id: "b1", name: "Prod", url: "https://example.com/" }, { id: "b2", name: "Dev", url: "http://localhost:3000/" }], "peer:x|/w": [{ id: "b3", name: "Docs", url: "https://example.org/" }, null] }),
    "tether.ses.archiveDays": "30",
    "tether.theme": "light",
    "tether.apps": "[]",
    "tether.project.dev": JSON.stringify({ "/work/shop": { command: "npm start" } }),
    ...over,
  };
  return (key: string) => all[key] ?? null;
};
const entries = (get = storage()): Entries => before(get).map((o) => [o.kind, o.key, o.value]);

describe("the settings from before there was a file", () => {
  it("arrive complete, and nothing else does", () => {
    const old = before(storage());
    expect(old.filter((o) => o.value !== null).map((o) => o.kind + " " + o.key)).toEqual(["name s1", "mark local:/c:s1", "mark box:/c:s2", "mark local:/c:s4", "button b1", "button b2", "button b3", "choice archiveDays", "choice theme"]);
    expect(old.filter((o) => o.kind === "mark").map((o) => o.at)).toEqual([1700, null, 12]);
    expect(old.find((o) => o.key === "b2")!.value).toEqual({ name: "Dev", url: "http://localhost:3000/", place: "local|/work/shop", pos: 1, repo: null });
  });

  it("arrive without half an emoji, which the backend would refuse with all the rest", () => {
    const cut = "x".repeat(79) + "\ud83d";
    const old = before(storage({
      "tether.ses.names": JSON.stringify({ s1: cut, s2: "Rocket \u{1f680}" }),
      "tether.project.pages": JSON.stringify({ "local|/w": [{ id: "b1", name: cut, url: "https://example.com/" }] }),
    }));
    expect(JSON.stringify(old)).not.toMatch(/\\ud[89a-f]/);
    const m = read(old.map((o) => [o.kind, o.key, o.value]));
    expect([m.names.get("s1"), m.names.get("s2"), m.buttons[0].name]).toEqual(["x".repeat(79), "Rocket \u{1f680}", "x".repeat(79)]);
    expect(whole([{ kind: "name", key: "s", value: null }])).toEqual([{ kind: "name", key: "s", value: null }]);
  });

  it("read as they were", () => {
    const m = read(entries());
    expect([...m.names]).toEqual([["s1", "Invoices"]]);
    expect(m.marks.get("local:/c:s1")).toEqual({ to: "archive", at: 1700 });
    expect(m.marks.size).toBe(3);
    expect(m.buttons.map((b) => b.id)).toEqual(["b1", "b2", "b3"]);
    expect([m.theme, m.archiveDays]).toEqual(["light", 30]);
  });

  it("are none when nothing was set, or it cannot be read", () => {
    const set = (get: (key: string) => string | null) => before(get).filter((o) => o.kind !== "here" && o.value !== null);
    expect(set(() => null)).toEqual([]);
    expect(set(() => "{nonsense")).toEqual([{ kind: "choice", key: "archiveDays", value: 14, at: null }]);
    expect(before(() => null).filter((o) => o.kind === "here" && o.value !== null)).toEqual([]);
    const m = read([]);
    expect([m.theme, m.archiveDays, m.names.size]).toEqual([null, 14, 0]);
  });

  it("changed by an older Tether that was back for a while are changes", () => {
    const was = remembered(before(storage()));
    expect(changedBefore(null, before(storage()))).toEqual([]);
    expect(changedBefore("nonsense", before(storage()))).toEqual([]);
    expect(changedBefore(was, before(storage()))).toEqual([]);
    const after = before(storage({ "tether.ses.names": JSON.stringify({ s9: "New" }), "tether.theme": "dark" }));
    expect(changedBefore(was, after)).toEqual([
      { kind: "name", key: "s9", value: "New" },
      { kind: "choice", key: "theme", value: "dark" },
      { kind: "name", key: "s1", value: null },
    ]);
  });

  const LOOK = {
    "tether.look.contrast": "more", "tether.look.terminal": "dark", "tether.look.colours": "before", "tether.look.cursor": "blink", "tether.look.motion": "none",
    "tether.look.size": "125", "tether.look.apart": "-1", "tether.tabs.claude.sorted": "1", "tether.tabs.shell.sorted": "0",
  };
  const NOW = { contrast: true, "terminal-dark": true, "colours-before": true, "cursor-blinks": true, calm: true, size: 125, apart: -1, "sorted-claude": true, "sorted-shell": false, updates: true, starts: true };

  it("of this device alone come along, each of them", () => {
    expect(read(entries(storage(LOOK))).here).toEqual(NOW);
    expect(read(entries(storage({ "tether.look.size": "111", "tether.look.apart": "9", "tether.look.contrast": "less" }))).here).toEqual(read([]).here);
  });

  it("of this device alone: an older Tether can change them, but the first time is no change", () => {
    const old = before(storage(LOOK));
    const until023 = JSON.stringify((JSON.parse(remembered(old)) as { kind: string }[]).filter((o) => o.kind !== "here"));
    expect(changedBefore(until023, old)).toEqual([]);
    const { "tether.look.contrast": _, ...without } = LOOK;
    expect(changedBefore(remembered(old), before(storage({ ...without, "tether.look.size": "150", "tether.look.apart": "-1" })))).toEqual([
      { kind: "here", key: "contrast", value: null },
      { kind: "here", key: "size", value: 150 },
    ]);
  });

  it("of this device alone: the page's copy is newer than the old keys", () => {
    const here = (get: (key: string) => string | null) => read(lastKnown(before(get), get).map((o) => [o.kind, o.key, o.value])).here;
    expect(here(storage(LOOK))).toEqual(NOW);
    expect(here(storage({ ...LOOK, "tether.own.here": JSON.stringify({ ...NOW, size: 90, calm: "no" }) }))).toEqual({ ...NOW, size: 90, calm: false });
    expect(here(storage({ ...LOOK, "tether.own.here": "[]" }))).toEqual(NOW);
  });
});

describe("entries", () => {
  it("that are not what they should be are left out", () => {
    const button = { name: "X", url: "https://example.com/", place: "local|/w" };
    const m = read([
      ["name", "s1", 4],
      ["mark", "k", { to: "archive" }],
      ["button", "b1", { ...button, url: "javascript:alert(1)" }],
      ["button", "b2", null],
      ["button", "b3", { ...button, place: "" }],
      ["button", "b4", button],
      ["choice", "theme", "pink"],
      ["choice", "archiveDays", 9],
      ["sound", "bell", "loud"],
    ]);
    expect([m.names.size, m.marks.size, m.theme, m.archiveDays]).toEqual([0, 0, null, 14]);
    expect(m.buttons).toEqual([{ ...button, id: "b4", pos: 0, repo: null }]);
  });

  it("change, go away, and are equal in any order", () => {
    const all = changed(entries(), [{ kind: "name", key: "s1", value: null }, { kind: "choice", key: "theme", value: "dark" }, { kind: "name", key: "s2", value: "Two" }]);
    const m = read(all);
    expect([...m.names]).toEqual([["s2", "Two"]]);
    expect(m.theme).toBe("dark");
    expect(signature(all)).toBe(signature([...all].reverse()));
    expect(signature([["button", "b", { a: 1, b: 2 }]])).toBe(signature([["button", "b", { b: 2, a: 1 }]]));
    expect(signature(all)).not.toBe(signature(entries()));
  });
});

describe("what the dialog says", () => {
  const at = new Date(2026, 0, 5, 14, 32).getTime();
  const m = (state: OwnMachine["state"], why = ""): OwnMachine => ({ machine: "peer:x", name: "studio", state, why, at });
  it("of a machine", () => {
    expect(stateText(m("together"), true, at)).toBe("the same, 14:32");
    expect(stateText(m("waits"), true, at)).toContain("yes there");
    expect(stateText(m("old"), true, at)).toBe("needs a newer Tether");
    expect(stateText(m("away", "studio is not reachable"), true, at)).toBe("studio is not reachable. It catches up when it is back.");
    expect(stateText(m("away"), true, at)).toBe("not reachable. It catches up when it is back.");
    expect(stateText(m("new"), true, at)).toBe("not asked yet");
    expect(stateText(m("new"), false, at)).toBe("can take part");
    for (const on of [true, false]) {
      expect(stateText(m("server"), on, at)).toContain("nothing");
      expect(stateText(m("oneWay"), on, at)).toContain("Pair them again");
    }
  });
  it("of buttons: each that goes, also when one that stays has its name", () => {
    const b = (id: string, place: string) => ({ id, name: "Logs", url: "https://example.com/" + id, place, pos: 0, repo: null });
    const all = [b("1", "local|/a"), b("2", "local|/b"), b("3", "peer:x|/c"), b("4", "box|/d")];
    expect(goingButtons(all, ["1"]).map((x) => x.id)).toEqual(["2", "3"]);
  });
  it("of those that ask", () => {
    expect(askingText(["studio"])).toBe("studio shares its settings.");
    expect(askingText(["a", "b", "c"])).toBe("a, b and c share their settings.");
  });
});
