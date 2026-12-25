import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import type { PersonaProject, PersonaShown, PersonaState, PersonaStill, PersonaTick, PersonaTurn } from "../api";
import { accountLine, buttonsOf, calm, dayKey, dayLine, doingWord, draftOf, fromLine, howLong, keyDoes, kindWord, leftOut, looks, mayWake, missing, movedUp, partsOf, pieces, sorted, stateLine, stillLine, timeOf, tooLong, turnActs, turnLine, usedLine, waitsOf, withOwn, type Draft } from "./pure";

const HOUR = 3_600_000;
const tick = (id: string, o: Partial<PersonaTick> = {}): PersonaTick => ({ id, name: id, machine: "this computer", folder: "/w/" + id, open: false, seen: 1, ...o });
const shown = (o: Partial<PersonaShown> = {}): PersonaShown => ({
  id: "varde",
  setUp: false,
  bounds: { account: null, name: null, model: "fable", effort: "medium", projects_open: [], quiet: [] },
  accounts: [{ name: "Main", configDir: "/a/.claude", loggedIn: true }],
  projects: [tick("shop"), tick("garden")],
  overview: { at: "Fri 25 Dec 2026 21:40", projects: [], accounts: [], hidden_projects: 0, quiet_left_out: 0, not_reached: [] },
  still: [],
  places: {},
  since: 0,
  list: [],
  on: false,
  today: { usd: 0, turns: 0 },
  changed: [],
  canStart: false,
  whyNot: null,
  problem: null,
  ...o,
});

describe("setting up", () => {
  it("chooses nothing for the person but a name that can be changed", () => {
    const d = draftOf(shown());
    expect(d).toMatchObject({ account: null, name: "Varde", model: "fable", effort: "medium" });
    expect(d.open.size).toBe(0);
    expect(missing(d)).toBe("Choose an account first.");
  });

  it("can be saved once an account, a name and a project are there", () => {
    const full: Draft = { account: "/a/.claude", name: "Varde", model: "fable", effort: "medium", open: new Set(["shop"]) };
    expect(missing(full)).toBeNull();
    expect(missing({ ...full, account: null })).toContain("account");
    expect(missing({ ...full, name: "  " })).toContain("name");
    expect(missing({ ...full, name: "æ".repeat(40) })).toBeNull();
    expect(missing({ ...full, name: "a".repeat(41) })).toContain("40");
    expect(missing({ ...full, open: new Set() })).toContain("project");
  });

  it("begins with what was saved", () => {
    const bounds = { account: "/a/.claude", name: "Ada", model: "own-1", effort: "high", projects_open: ["shop"], quiet: [] };
    const d = draftOf(shown({ bounds, projects: [tick("shop", { open: true }), tick("garden")] }));
    expect(d).toMatchObject({ account: "/a/.claude", name: "Ada", model: "own-1", effort: "high" });
    expect([...d.open]).toEqual(["shop"]);
    expect(withOwn(["fable", "opus"], "own-1")).toEqual(["own-1", "fable", "opus"]);
    expect(withOwn(["fable", "opus"], "opus")).toEqual(["fable", "opus"]);
    // an account that is gone is not chosen, and no other one takes its place
    expect(draftOf(shown({ bounds: { ...bounds, account: "/gone" } })).account).toBeNull();
  });

  it("lists the newest work first", () => {
    const all = [tick("b", { seen: 5 }), tick("c", { seen: 9 }), tick("a", { seen: 5 })];
    expect(sorted(all).map((p) => p.id)).toEqual(["c", "a", "b"]);
    expect(all[0].id).toBe("b");
  });
});

describe("the one that is awake", () => {
  const at = (state: PersonaState["state"], o: Partial<PersonaState> = {}): PersonaState => ({ state, tab: "persona-1", usd: null, tokens: null, ...o });

  it("says what it does and when the person is needed", () => {
    expect(stateLine(at("asleep", { tab: null }), "Ada")).toBe("Ada is asleep.");
    expect(stateLine(at("asleep"), "Ada")).toContain("ended by itself");
    expect(stateLine(at("starts"), "Ada")).toBe("Ada starts.");
    expect(stateLine(at("asks"), "Ada")).toContain("waits for you");
    expect(stateLine(at("noTools"), "Ada")).toContain("did not start");
    expect([stateLine(at("ready"), "Ada"), stateLine(at("works"), "Ada")]).toEqual(["Ada listens.", "Ada thinks."]);
    expect(stateLine(at("asleep"), "Ada", false)).toBe("Ada is off.");
    expect([usedLine({ usd: 0, turns: 0 }), usedLine({ usd: 0.418, turns: 9 })]).toEqual(["", "about $0.42 today, list price"]);
  });

  it("can be stopped while it thinks, and put to sleep at any other time", () => {
    expect(buttonsOf("asleep")).toEqual({ stop: false, sleep: false, again: false });
    expect(buttonsOf("works")).toEqual({ stop: true, sleep: false, again: false });
    expect(buttonsOf("noTools")).toEqual({ stop: false, sleep: true, again: true });
    for (const s of ["starts", "asks", "ready"] as const) expect(buttonsOf(s)).toEqual({ stop: false, sleep: true, again: false });
  });

  it("starts at a click into the field only when it is on, set up and asleep", () => {
    const s = shown({ on: true, canStart: true });
    expect(mayWake(s, at("asleep"))).toBe(true);
    for (const no of [mayWake(null, at("asleep")), mayWake(s, null), mayWake(s, at("ready")), mayWake({ ...s, on: false }, at("asleep")), mayWake({ ...s, canStart: false }, at("asleep"))]) expect(no).toBe(false);
  });
});

describe("the overview in words", () => {
  it("says what a session does and what waits", () => {
    expect((["works", "rests", "asks", "broke off", "ended", "not known"] as const).map(doingWord)).toEqual(["Works", "Rests", "Asks you", "Broke off", "Ended", "Not known"]);
    expect(doingWord("new" as never)).toBe("Not known");
    expect(kindWord({ kind: "question", called: "Q3" })).toBe("Q3, question");
    expect(kindWord({ kind: "permission" })).toBe("Asks for permission");
  });

  it("says in one line what stands still", () => {
    const still = (name: string, hours: number): PersonaStill => ({ id: "s-" + name + hours, project: name, name, title: "Work", since: 1000 * HOUR - hours * HOUR });
    const line = (...all: PersonaStill[]) => stillLine(all, 1000 * HOUR);
    expect(line()).toBeNull();
    expect(line(still("Shop", 3))).toBe("Shop has stood still for 3 hours.");
    expect(line(still("Shop", 3), still("Shop", 60))).toBe("Shop has stood still for 3 hours or longer.");
    expect(line(still("Import", 50), still("Shop", 72))).toBe("Import and Shop have stood still for 2 days or longer.");
    expect(line(...["A", "B", "C", "D", "E"].map((n) => still(n, 2)))).toBe("A, B, C and 2 more projects have stood still for 2 hours or longer.");
    expect([0, 1, 47, 48].map((n) => howLong(n * HOUR))).toEqual(["less than an hour", "1 hour", "47 hours", "2 days"]);
  });

  it("says what it leaves out", () => {
    const o = shown().overview;
    expect(leftOut(o)).toEqual([]);
    expect(leftOut({ ...o, hidden_projects: 1, quiet_left_out: 2, not_reached: ["Server"] })).toEqual(["1 more project without a tick.", "2 quiet projects left out.", "Not reached: Server."]);
    expect(accountLine({ name: "Main", five_hour: 0, week: 12, as_of: "" })).toBe("Main: 5 hours 0%, week 12%");
    expect(accountLine({ name: "Main", as_of: "" })).toBe("Main: not known");
  });

  it("is only drawn again when something else than the time has changed", () => {
    const a = shown();
    expect(looks({ ...a, overview: { ...a.overview, at: "later" } })).toBe(looks(a));
    expect(looks({ ...a, overview: { ...a.overview, hidden_projects: 1 } })).not.toBe(looks(a));
  });
});

describe("the field", () => {
  it("keeps what was pasted apart from what was typed", () => {
    expect(partsOf([{ text: "a page", own: false }, { text: "my list", own: true }, { text: " \n", own: false }], "What do you think?")).toEqual([{ pasted: "a page" }, { typed: "my list" }, { typed: "What do you think?" }]);
    expect(partsOf([], "  \n ")).toEqual([]);
    expect(partsOf([{ text: "a page", own: false }], "")).toEqual([{ pasted: "a page" }]);
  });

  it("counts characters as Tether does", () => {
    expect(tooLong([{ typed: "😀".repeat(20_000) }])).toBeNull();
    expect(tooLong([{ typed: "a".repeat(20_000) }, { pasted: "b" }])).toContain("20001");
  });

  it("sends at Enter, but not in the middle of a word", () => {
    const key = (k: string, o = {}) => ({ key: k, shiftKey: false, isComposing: false, keyCode: 13, altKey: false, ctrlKey: false, metaKey: false, ...o });
    expect(keyDoes(key("Enter"), false)).toBe("send");
    expect([keyDoes(key("Enter", { shiftKey: true }), false), keyDoes(key("Enter", { isComposing: true }), false), keyDoes(key("Enter", { keyCode: 229 }), false)]).toEqual([null, null, null]);
    expect([keyDoes(key("Escape"), true), keyDoes(key("Escape"), false), keyDoes(key("a"), true)]).toEqual(["stop", null, null]);
  });

  it("takes no click for a button that has just appeared", () => {
    expect([calm(1000, 1599), calm(1000, 1600)]).toEqual([false, true]);
  });
});

describe("the talk", () => {
  const now = new Date(2026, 11, 25, 21, 40).getTime();
  const turn = (o: Partial<PersonaTurn>): PersonaTurn => ({ n: 1, at: now, speaker: "owner", parts: [], about: null, state: "over", end: null, answer: null, live: null, ...o });

  it("makes a button only of a short name that is known", () => {
    const known = { "s-41c0": 1, "q-12ab": 1 };
    expect(pieces("It rests [s-41c0], see q-12ab.", 5, known, 1)).toEqual([{ text: "It rests [" }, { ref: "s-41c0" }, { text: "], see " }, { ref: "q-12ab" }, { text: "." }]);
    for (const t of ["[s-9999]", "xs-41c0", "s-41c0x", "s-41c0-1", "constructor"]) expect(pieces(t, 5, known, 1)).toEqual([{ text: t }]);
    // one from before this start of Tether meant something else
    expect(pieces("[s-41c0]", 5, known, 6)).toEqual([{ text: "[s-41c0]" }]);
    expect(pieces("s-41c0 s-41c0", 5, known, 1)).toEqual([{ ref: "s-41c0" }, { text: " " }, { ref: "s-41c0" }]);
    expect(pieces("", 5, known, 1)).toEqual([]);
  });

  it("has a line for each day", () => {
    const at = (month: number, day: number, year = 2026) => new Date(year, month - 1, day, 0, 1).getTime();
    expect([at(12, 25), at(12, 24), at(12, 23), at(12, 31, 2025)].map((t) => dayLine(t, now))).toEqual(["Today", "Yesterday", "Wednesday 23 December", "Wednesday 31 December 2025"]);
    expect([dayKey(at(3, 1)), timeOf(now, now), timeOf(at(12, 26), now)]).toEqual(["2026-03-01", "21:40", "26 Dec 00:01"]);
  });

  it("says what has become of a message, and what can be done", () => {
    expect(turnLine(turn({ end: { end: "answered" } }), now)).toBeNull();
    expect(turnLine(turn({ state: "waits" }), now)).toContain("Waits");
    expect(turnLine(turn({ state: "held", end: { end: "limit", until: now + 60_000 } }), now)).toContain("until 21:41");
    expect(turnLine(turn({ state: "held", end: { end: "failed", why: "It did not arrive." } }), now)).toBe("It did not arrive.");
    expect(turnActs(turn({ state: "waits" }))).toEqual({ back: "Take back", send: null });
    expect(turnActs(turn({ state: "held", end: { end: "failed", why: "" } }))).toEqual({ back: "Take back", send: "Send again" });
    expect(turnActs(turn({ state: "held", end: { end: "limit", until: null } })).back).toBe("Leave it");
    for (const state of ["sent", "answers", "over"] as const) expect(turnActs(turn({ state }))).toEqual({ back: null, send: null });
    expect([fromLine({ speaker: "owner" }), fromLine({ speaker: "unknown" })?.slice(0, 12)]).toEqual([null, "Not from you"]);
  });
});

describe("the side", () => {
  it("names first what stops a session", () => {
    const wait = (id: string, kind: "question" | "permission" | "stopping") => ({ id, kind, ask: id, since: "" });
    const project = (name: string, ...waits: PersonaProject["waits"]): PersonaProject => ({ id: name, name, sessions: [], waits });
    const o = { ...shown().overview, projects: [project("Shop", wait("a", "question"), wait("b", "permission")), project("Garden", wait("c", "stopping"))] };
    expect(waitsOf(o).map((w) => [w.id, w.project])).toEqual([["b", "Shop"], ["c", "Garden"], ["a", "Shop"]]);
  });

  it("moves an item up", () => {
    expect([movedUp(["a", "b", "c"], "c"), movedUp(["a", "b"], "a"), movedUp(["a", "b"], "x")]).toEqual([["a", "c", "b"], ["a", "b"], ["a", "b"]]);
  });
});

describe("the colours", () => {
  const read = (file: string) => readFileSync(file, "utf8");
  const vars = (css: string): Record<string, string> => Object.fromEntries([...css.matchAll(/--([\w-]+):\s*(#[0-9a-f]{6})/g)].map((m) => [m[1], m[2]]));
  const block = (css: string, begin: string) => css.slice(css.indexOf(begin)).split("}")[0];
  const css = read("src/persona/persona.css");
  const tokens = read("src/styles/tokens.css");
  const dark = vars(block(tokens, ":root {"));
  const light = { ...dark, ...vars(block(tokens, ':root[data-theme="light"] {')), ...vars(block(css, ':root[data-theme="light"] .psn-root {')) };
  const bright = (hex: string) => {
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const contrast = (a: string, b: string) => {
    const [x, y] = [bright(a), bright(b)].sort((p, q) => q - p);
    return (x + 0.05) / (y + 0.05);
  };

  it("can be read on both grounds, in the light and in the dark", () => {
    const grounds: [string, Record<string, string>][] = [["dark", { ...dark, "psn-ok": dark.ok, "psn-warn": dark.warn }], ["light", light]];
    for (const [name, all] of grounds)
      for (const text of ["fg", "fg-muted", "psn-ok", "psn-warn", "danger"]) for (const ground of ["bg", "bg-elev"]) expect(contrast(all[text], all[ground]), `${name}: ${text} on ${ground}`).toBeGreaterThanOrEqual(4.5);
  });

  it("uses no other ones for its texts", () => {
    const used = [...css.matchAll(/[{;]\s*color:\s*var\(--([\w-]+)\)/g)].map((m) => m[1]);
    expect([...new Set(used)].filter((c) => !["fg", "fg-muted", "psn-ok", "psn-warn", "danger"].includes(c))).toEqual([]);
    expect(css).not.toContain("--fg-faint");
  });
});
