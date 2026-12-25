import { describe, expect, it } from "vitest";
import type { PersonaShown, PersonaState, PersonaStill, PersonaTick } from "../api";
import { accountLine, buttonsOf, doingWord, draftOf, howLong, kindWord, leftOut, looks, missing, sorted, stateLine, stillLine, withOwn, type Draft } from "./pure";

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
    expect(stateLine(at("asks"), "Ada")).toContain("not ready yet");
    expect(stateLine(at("noTools"), "Ada")).toContain("did not start");
    expect(stateLine(at("ready", { usd: 0.123 }), "Ada")).toBe("Ada is ready. This talk has used $0.12 by list price.");
  });

  it("can be started only when it is asleep, and stopped at any other time", () => {
    expect(buttonsOf("asleep")).toEqual({ start: true, stop: false, again: false });
    expect(buttonsOf("noTools")).toEqual({ start: false, stop: true, again: true });
    for (const s of ["starts", "asks", "works", "ready"] as const) expect(buttonsOf(s)).toEqual({ start: false, stop: true, again: false });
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
