import { readFileSync } from "node:fs";
import { describe, expect, it, vi } from "vitest";
import type { PersonaGoes, PersonaNote, PersonaProject, PersonaShown, PersonaState, PersonaStill, PersonaTick, PersonaTurn } from "../api";
import { foldsOf } from "./parts";
import { ACCOUNT_TEXTS, accountLine, actLine, askedFor, busyOf, buttonsOf, calm, changedWords, countedLines, dayKey, dayLine, doingWord, draftOf, emptyLine, folderLine, folderList, fromLine, goesLines, goneLine, hintLine, howLong, isForgotten, keyDoes, kindWord, leftOut, looks, mainLine, mayWake, missing, movedUp, nameNote, needsTerminal, noteActs, notedAt, noteLine, notMarked, ordered, partsOf, passedLine, pieces, projectSays, protectionPage, refName, rightsOf, setupTexts, shortTime, signedOut, sorted, stateLine, stillLine, throughLine, timeOf, tooLong, turnActs, turnLine, type Draft, unmarked, usedLine, waitsOf, withOwn } from "./pure";

const HOUR = 3_600_000;
const tick = (id: string, o: Partial<PersonaTick> = {}): PersonaTick => ({ id, name: id, folders: [{ machine: "this computer", here: true, folder: "/w/" + id }], open: false, seen: 1, sessions: 0, has_keeper: false, ...o });
const shown = (o: Partial<PersonaShown> = {}): PersonaShown => ({
  id: "varde",
  name: "Ada",
  everyone: [],
  setUp: false,
  bounds: { accounts: [], name: null, model: "fable", effort: "medium", projects_open: [], quiet: [] },
  accounts: [{ name: "Main", configDir: "/a/.claude", loggedIn: true }],
  projects: [tick("shop"), tick("garden")],
  overview: { at: "Fri 25 Dec 2026 21:40", projects: [], accounts: [], hidden_projects: 0, quiet_left_out: 0, not_reached: [] },
  still: [],
  places: {},
  since: 0,
  list: [],
  notes: [],
  passed: [],
  counted: null,
  rights: {},
  acts: [],
  on: false,
  today: { usd: 0, turns: 0 },
  changed: [],
  canStart: false,
  whyNot: null,
  problem: null,
  ...o,
});

describe("setting up", () => {
  const account = (name: string, loggedIn = true) => ({ name, configDir: "/" + name, loggedIn });

  it("ticks every account that is signed in at first, and no project", () => {
    const d = draftOf(shown({ accounts: [account("a"), account("b", false), account("c")] }));
    expect(d).toMatchObject({ order: ["/a", "/b", "/c"], name: "Varde", model: "fable", effort: "medium" });
    expect([...d.accounts]).toEqual(["/a", "/c"]);
    expect(d.open.size).toBe(0);
    expect(missing(d)).toBe("Tick at least one project first.");
    expect(missing(draftOf(shown({ accounts: [account("b", false)] })))).toBe("Tick at least one account first.");
  });

  it("keeps the order of the person, and ticks nothing that comes later", () => {
    const bounds = { ...shown().bounds!, accounts: ["/c", "/gone", "/a"] };
    const d = draftOf(shown({ bounds, accounts: [account("a"), account("b"), account("c")] }));
    expect([d.order, [...d.accounts]]).toEqual([["/c", "/a", "/b"], ["/c", "/a"]]);
    expect(ordered(["/b", "/a"], [account("a"), account("b"), account("new")])).toEqual(["/b", "/a", "/new"]);
  });

  it("says what a tick means for an account", () => {
    const all = ACCOUNT_TEXTS.join(" ");
    for (const t of [/also belongs to each account with a tick/, /terms do not say whether changing accounts this way is allowed/, /90%/, /stays in that folder/, /an account that has the talk in its folder, the talk ends at once/]) expect(all).toMatch(t);
  });

  it("can be saved once an account, a name and a project are there", () => {
    const full: Draft = { order: ["/a/.claude"], accounts: new Set(["/a/.claude"]), name: "Varde", model: "fable", effort: "medium", open: new Set(["shop"]) };
    expect(missing(full)).toBeNull();
    expect(missing({ ...full, accounts: new Set() })).toContain("account");
    expect(missing({ ...full, name: "  " })).toContain("name");
    expect(missing({ ...full, name: "æ".repeat(40) })).toBeNull();
    expect(missing({ ...full, name: "a".repeat(41) })).toContain("40");
    expect(missing({ ...full, open: new Set() })).toContain("project");
  });

  it("begins with what was saved", () => {
    const bounds = { accounts: ["/a/.claude"], name: "Ada", model: "own-1", effort: "high", projects_open: ["shop"], quiet: [] };
    const d = draftOf(shown({ bounds, projects: [tick("shop", { open: true }), tick("garden")] }));
    expect(d).toMatchObject({ name: "Ada", model: "own-1", effort: "high" });
    expect([[...d.accounts], [...d.open]]).toEqual([["/a/.claude"], ["shop"]]);
    expect(withOwn(["fable", "opus"], "own-1")).toEqual(["own-1", "fable", "opus"]);
    expect(withOwn(["fable", "opus"], "opus")).toEqual(["fable", "opus"]);
    // an account that is gone is not chosen, and no other one takes its place
    expect(draftOf(shown({ bounds: { ...bounds, accounts: ["/gone"] } })).accounts.size).toBe(0);
  });

  it("names the switch while it is off, and both places of the talk", () => {
    expect(setupTexts(false)[0]).toContain("switch it on at the top");
    expect(setupTexts(true)[0]).toContain("It is switched on");
    for (const on of [true, false]) {
      expect(setupTexts(on).join(" ")).toMatch(/not a bill/);
      expect(setupTexts(on).join(" ")).toMatch(/under persona, and in Claude's transcript, under projects in the folder of each account it has been on, or was only started on/);
    }
    expect([emptyLine("Ada", false), hintLine(false)].map((t) => /\boff\b/.test(t))).toEqual([true, true]);
    expect(emptyLine("Ada", true)).toMatch(/starts when you click into the field/);
    expect(emptyLine("Shop's keeper", true, "Shop")).toContain("knows Shop and no other project");
  });

  it("warns of an account that is signed out", () => {
    const s = { accounts: [{ name: "Main", configDir: "/a", loggedIn: true }, { name: "Work", configDir: "/b", loggedIn: false }] };
    expect([signedOut(s, new Set(["/a"])), signedOut(s, new Set()), signedOut(s, new Set(["/gone"]))]).toEqual([null, null, null]);
    expect(signedOut(s, new Set(["/b"]))).toBe("Work is signed out, so it cannot start. Log in first.");
    expect(signedOut(s, new Set(["/a", "/b"]))).toBe("Work is signed out, so passed over until you log in.");
  });

  it("counts every folder of a project", () => {
    const at = (folder: string) => ({ machine: "this computer", here: true, folder });
    expect(folderLine({ folders: [at("/w/shop")] })).toBe("this computer, /w/shop");
    expect(folderLine({ folders: [at("/w/shop"), at("/w/garden"), at("/w/x")] })).toBe("this computer, /w/shop and 2 more folders");
    expect(folderList({ folders: [at("/w/shop"), at("/w/garden")] })).toContain("\nthis computer, /w/garden");
    expect(folderLine({ folders: [] })).toBe("");
  });

  it("says what somebody else wrote, and what a click does with it", () => {
    const c = { was: null, is: "x", sha: "" };
    expect(changedWords({ ...c, file: "talks/varde.jsonl" })).toMatchObject({ back: "Take these lines out" });
    expect(changedWords({ ...c, file: "memory/varde.sqlite" })).toMatchObject({ back: "Take these pieces out", what: expect.stringContaining("memory") as string });
    expect(changedWords({ ...c, file: "list.json" })).toMatchObject({ back: "Take the file away", what: expect.stringContaining("Our list") as string });
    expect(changedWords({ ...c, file: "projects.json", was: "y" })).toMatchObject({ back: "Put back what counts" });
  });

  it("says what a note is and what can be done with it", () => {
    const now = new Date(2026, 11, 27, 12).getTime();
    const n = (o: Partial<PersonaNote> = {}): PersonaNote => ({ id: "k-1", quote: "Be brief.", text: "Brief", project: null, at: now, days: 1, turn: 4, state: "tried", ...o });
    expect(noteLine(n(), now)).toBe("In use. After 30 days it ends, unless you keep it. Said 12:00.");
    // It is only what the persona says, so it asks for the click and does not stand for it.
    expect(noteLine(n({ days: 2, project: "Shop" }), now)).toContain("You said it on two days, by what it says. Only for Shop.");
    const does = (state: PersonaNote["state"]) => noteActs(n({ state })).map((a) => a.does);
    expect([does("tried"), does("kept"), does("back"), does("old"), does("full"), does("closed")]).toEqual([["keep", "back"], ["back"], ["use"], ["use"], ["use"], ["back"]]);
    // Undo stands only where it takes something away.
    const all = [n(), n({ id: "k-2", state: "kept" }), n({ id: "k-3", state: "back" }), n({ id: "k-4", turn: 5 }), n({ id: "k-5", turn: null })];
    expect(notedAt(all, 4).map((x) => x.id)).toEqual(["k-1", "k-2"]);
  });

  it("names what goes with a forgotten message", () => {
    const none: PersonaGoes = { notes: [], passed: [], items: [], closing: false, damaged: false, transcripts: [], in_head: false };
    expect(goesLines(none, "Ada")).toHaveLength(2);
    const all = goesLines({ ...none, notes: ["Brief"], passed: ["It is late"], items: ["Buy nails", "Paint"], closing: true, damaged: true }, "Ada").join(" ");
    for (const part of ["“Brief”", "“It is late”", "“Buy nails”, “Paint”", "Ada wrote for itself", "damaged files", "cannot be undone"]) expect(all).toContain(part);
    expect(isForgotten({ speaker: "owner", parts: [] })).toBe(true);
    expect([goneLine({ at: 1, aside: true }, 2), goneLine({ at: 1, aside: false }, 2)].map((t) => /had this message forgotten/.test(t))).toEqual([false, true]);
    expect([isForgotten({ speaker: "owner", parts: [{ typed: "a" }] }), isForgotten({ speaker: "tether", parts: [] })]).toEqual([false, false]);
  });

  it("says who left a note and whether it was read", () => {
    const now = Date.now();
    const line = (told: number | null, open: boolean) => passedLine({ id: "m-1", from: "Shop's keeper", kind: "doubt", text: "x", at: now, told, open }, "Ada", now);
    expect(line(null, true)).toMatch(/^Shop's keeper, .*looks wrong\. Ada gets it with your next message there\.$/);
    expect(line(null, false)).toContain("Ada does not get it");
    expect(line(now, false)).toContain("Ada got it");
  });

  it("says in two lines what was counted, and nothing before there is something", () => {
    const none = { messages: { default: 0, acceptEdits: 0, plan: 0, auto: 0, bypass: 0, other: 0 }, pushes: 0, stops: { permission: 0, question: 0, limit: 0, broke: 0, tasks: 0, unclear: 0 }, away: { fine: 0, tight: 0, full: 0, asleep: 0, notKnown: 0 } };
    const c = (sum: object) => countedLines({ on: true, since: "2026-12-05", sum: { ...none, ...sum } });
    expect(c({})).toEqual([]);
    expect(countedLines({ on: true, since: null, sum: none })).toEqual([]);
    expect(c({ pushes: 1 })).toEqual(["Since 5 Dec no session stood still for 15 minutes.", "Sessions pushed about 1 time."]);
    const all = c({ stops: { ...none.stops, permission: 3, unclear: 1 }, messages: { ...none.messages, auto: 199, plan: 1 }, away: { ...none.away, fine: 5400, asleep: 1800 }, pushes: 2 });
    expect(all).toEqual([
      "Since 5 Dec sessions stood still for 15 minutes 4 times: 3 at a permission or a plan and 1 with no sign whether work is left.",
      "You were away for 2 hours, and this computer was 75% fine and 25% asleep. You sent 200 messages: 99% in auto mode and under 1% in plan mode. Sessions pushed about 2 times.",
    ]);
  });

  it("lists the newest work first", () => {
    const all = [tick("b", { seen: 5 }), tick("c", { seen: 9 }), tick("a", { seen: 5 })];
    expect(sorted(all).map((p) => p.id)).toEqual(["c", "a", "b"]);
    expect(all[0].id).toBe("b");
  });
});

describe("the one that is awake", () => {
  const at = (state: PersonaState["state"], o: Partial<PersonaState> = {}): PersonaState => ({ state, busy: false, tab: "persona-1", usd: null, tokens: null, account: null, waits: null, asks: [], awake: [], ...o });

  it("says what it does and when the person is needed", () => {
    expect(stateLine(at("asleep", { tab: null }), "Ada")).toBe("Ada is asleep.");
    expect(stateLine(at("asleep"), "Ada")).toContain("ended by itself");
    expect(stateLine(at("starts"), "Ada")).toBe("Ada starts.");
    expect(stateLine(at("asks"), "Ada")).toContain("waits for you");
    expect(stateLine(at("slow"), "Ada")).toMatch(/takes long.*may be asking/);
    expect((["asleep", "starts", "slow", "asks", "noTools", "works", "ready"] as const).filter(needsTerminal)).toEqual(["slow", "asks", "noTools"]);
    expect(stateLine(at("noTools"), "Ada")).toContain("did not start");
    expect([stateLine(at("ready"), "Ada"), stateLine(at("works"), "Ada")]).toEqual(["Ada listens.", "Ada thinks."]);
    expect(stateLine(at("asleep"), "Ada", false)).toBe("Ada is off.");
    expect(stateLine(at("asleep", { waits: "Main is at a limit until 21:40." }), "Ada")).toBe("Ada waits. Main is at a limit until 21:40. It goes on by itself when one has room, while Tether runs.");
    expect([usedLine({ usd: 0.418, turns: 9 }, "Main"), usedLine({ usd: 0, turns: 0 }, "Main")]).toEqual(["on Main, about $0.42 today, list price", "on Main"]);
    expect([usedLine({ usd: 0, turns: 0 }), usedLine({ usd: 0.418, turns: 9 })]).toEqual(["", "about $0.42 today, list price"]);
  });

  it("can be stopped while it thinks, and put to sleep at any other time", () => {
    expect(buttonsOf("asleep")).toEqual({ stop: false, sleep: false, again: false });
    expect(buttonsOf("works")).toEqual({ stop: true, sleep: false, again: false });
    expect(buttonsOf("noTools")).toEqual({ stop: false, sleep: true, again: true });
    for (const s of ["starts", "slow", "asks", "ready"] as const) expect(buttonsOf(s)).toEqual({ stop: false, sleep: true, again: false });
  });

  it("starts at a click into the field only when it is on, set up and asleep", () => {
    const s = shown({ on: true, setUp: true, canStart: true });
    expect(mayWake(s, at("asleep"))).toBe(true);
    // what the last look said may be old: Tether looks again and says why not
    expect(mayWake({ ...s, canStart: false }, at("asleep"))).toBe(true);
    for (const no of [mayWake(null, at("asleep")), mayWake(s, null), mayWake(s, at("ready")), mayWake({ ...s, on: false }, at("asleep")), mayWake({ ...s, setUp: false }, at("asleep"))]) expect(no).toBe(false);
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
  const turn = (o: Partial<PersonaTurn>): PersonaTurn => ({ n: 1, at: now, speaker: "owner", parts: [], about: null, state: "over", end: null, answer: null, live: null, moved: [], aside: false, ...o });

  it("makes a button only of a short name that is known", () => {
    const known = { "s-41c0": { name: "The import" }, "q-12ab": { name: "" } };
    const s = { ref: "s-41c0", name: "The import", opens: true };
    expect(pieces("It rests [s-41c0], see q-12ab.", 5, known, 1)).toEqual([{ text: "It rests [" }, s, { text: "], see " }, { ref: "q-12ab", name: "", opens: true }, { text: "." }]);
    for (const t of ["[s-9999]", "xs-41c0", "s-41c0x", "s-41c0-1", "constructor"]) expect(pieces(t, 5, known, 1)).toEqual([{ text: t }]);
    // one from before this start of Tether meant something else
    expect(pieces("[s-41c0]", 5, known, 6)).toEqual([{ text: "[s-41c0]" }]);
    expect(pieces("s-41c0 s-41c0", 5, known, 1)).toEqual([s, { text: " " }, s]);
    expect(pieces("", 5, known, 1)).toEqual([]);
    // the names that were kept with it can still be read
    expect(pieces("[s-41c0]", 5, known, 6, { "s-41c0": "Another one" })[1]).toEqual({ ref: "s-41c0", name: "Another one", opens: false });
    expect(pieces("s-9999", 5, known, 1, { "s-9999": "Gone" })).toEqual([{ ref: "s-9999", name: "Gone", opens: false }]);
    expect(pieces("s-41c0", 5, { "s-41c0": { name: "" } }, 1, { "s-41c0": "Then" })).toEqual([{ ref: "s-41c0", name: "Then", opens: true }]);
    expect([refName(s), refName({ ref: "d-1111", name: "docs/STATE.md in Shop" }), refName({ ref: "q-1111", name: "" })]).toEqual(["it says: The import", "docs/STATE.md in Shop", ""]);
  });

  it("has a line for each day", () => {
    const at = (month: number, day: number, year = 2026) => new Date(year, month - 1, day, 0, 1).getTime();
    expect([at(12, 25), at(12, 24), at(12, 23), at(12, 31, 2025)].map((t) => dayLine(t, now))).toEqual(["Today", "Yesterday", "Wednesday 23 December", "Wednesday 31 December 2025"]);
    expect([dayKey(at(3, 1)), timeOf(now, now), timeOf(at(12, 26), now)]).toEqual(["2026-03-01", "21:40", "26 Dec 00:01"]);
  });

  it("says what has become of a message, and what can be done", () => {
    expect(turnLine(turn({ end: { end: "answered" } }), now)).toBeNull();
    expect(turnLine(turn({ state: "waits" }), now)).toContain("Waits");
    expect(turnLine(turn({ state: "held", end: { end: "limit", until: now + 60_000, begun: false } }), now)).toBe("Its account met a usage limit, until 21:41.");
    expect(turnLine(turn({ state: "held", end: { end: "limit", until: null, begun: true } }), now)).toContain("not sent again by itself");
    expect(turnLine(turn({ state: "held", end: { end: "failed", why: "It did not arrive." } }), now)).toBe("It did not arrive.");
    expect(turnActs(turn({ state: "waits" }))).toEqual({ back: "Take back", send: null });
    expect(turnActs(turn({ state: "held", end: { end: "failed", why: "" } }))).toEqual({ back: "Take back", send: "Send again" });
    expect(turnActs(turn({ state: "held", end: { end: "limit", until: null, begun: true } })).back).toBe("Leave it");
    for (const state of ["sent", "answers", "over"] as const) expect(turnActs(turn({ state }))).toEqual({ back: null, send: null });
    expect([fromLine({ speaker: "owner" }), fromLine({ speaker: "unknown" })?.slice(0, 12)]).toEqual([null, "Not from you"]);
  });
});

describe("the side", () => {
  it("has a placeholder that can be read", () => {
    expect(readFileSync("src/persona/persona.css", "utf8")).toMatch(/\.psn-root ::placeholder \{ color: var\(--fg-muted\)/);
  });

  it("names first what stops a session", () => {
    const wait = (id: string, kind: "question" | "permission" | "stopping") => ({ id, kind, ask: id, since: "" });
    const project = (name: string, ...waits: PersonaProject["waits"]): PersonaProject => ({ id: name, name, sessions: [], waits });
    const o = { ...shown().overview, projects: [project("Shop", wait("a", "question"), wait("b", "permission")), project("Garden", wait("c", "stopping"))] };
    expect(waitsOf(o).map((w) => [w.id, w.project])).toEqual([["b", "Shop"], ["c", "Garden"], ["a", "Shop"]]);
  });

  it("says a time as short as it can be, and leaves what is none", () => {
    const now = new Date(2027, 0, 1, 9, 30).getTime();
    expect(["Fri 1 Jan 2027 08:09", "Thu 31 Dec 2026 23:50", "Sat 2 Jan 2027 02:00", "Tue 5 Jan 2027 02:00", "Thu 24 Dec 2026 12:01"].map((t) => shortTime(t, now))).toEqual(["08:09", "yesterday 23:50", "tomorrow 02:00", "5 Jan 02:00", "24 Dec 2026 12:01"]);
    expect(["", "not known", "Fri 1 Jan 2027 08:09 UTC"].map((t) => shortTime(t, now))).toEqual(["", "not known", "Fri 1 Jan 2027 08:09 UTC"]);
  });

  const session = (id: string, doing: PersonaProject["sessions"][number]["doing"], limit_until?: string) => ({ id, title: id, account: "Main", machine: "here", doing, last_worked: "Fri 1 Jan 2027 08:09", limit_until });
  it("shows what works, first what cannot go on, and one that asks only when its question is not known", () => {
    const wait = { id: "w", kind: "permission" as const, ask: "?", since: "" };
    const o = { ...shown().overview, projects: [{ id: "a", name: "Shop", waits: [wait], sessions: [session("1", "works"), session("2", "asks"), session("3", "rests"), session("4", "rests", "tomorrow")] }, { id: "b", name: "Garden", waits: [], sessions: [session("5", "asks"), session("6", "broke off"), session("7", "ended")] }] };
    const got = busyOf(o);
    expect([got.asks, got.now].map((all) => all.map((x) => x.id))).toEqual([["5"], ["6", "4", "1"]]);
  });

  it("says in the closed line of a project what needs the person", () => {
    const now = new Date(2027, 0, 1, 9, 30).getTime();
    const p = (o: Partial<PersonaProject>): PersonaProject => ({ id: "a", name: "Shop", waits: [], sessions: [], ...o });
    const wait = { id: "w", kind: "question" as const, ask: "?", since: "" };
    const notes = { id: "d", file: "STATE.md", changed: "", older_than_the_work: false, needs_you: { from: "", at: "", text: "Look", cut: false } };
    expect(projectSays(p({ waits: [wait], more_waits: 2, notes, sessions: [session("1", "works"), session("2", "works")] }), now)).toBe("3 wait, its notes need you, 2 work");
    expect(projectSays(p({ sessions: [session("1", "asks"), session("2", "broke off")] }), now)).toBe("1 asks, 1 broke off");
    expect(projectSays(p({ sessions: [{ ...session("1", "ended"), last_worked: "Thu 31 Dec 2026 23:50" }, session("2", "rests")] }), now)).toBe("last work 08:09");
    expect(projectSays(p({}), now)).toBe("no session in the last month");
  });

  it("moves an item up", () => {
    expect([movedUp(["a", "b", "c"], "c"), movedUp(["a", "b"], "a"), movedUp(["a", "b"], "x")]).toEqual([["a", "c", "b"], ["a", "b"], ["a", "b"]]);
  });
});

describe("the lines that open", () => {
  it("stay as the person left them, for each persona, also after a restart", () => {
    const kept = new Map<string, string>();
    vi.stubGlobal("localStorage", { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v) });
    const one = foldsOf("varde");
    one.set("list", false);
    one.set("counted", true);
    one.set("keepers", true);
    one.set("keepers", undefined);
    const [again, other] = [foldsOf("varde"), foldsOf("p-1")];
    expect(["list", "counted", "keepers", "constructor"].map((k) => again.get(k))).toEqual([false, true, undefined, undefined]);
    expect(other.get("list")).toBeUndefined();
    kept.set("tether.persona.lines.varde", "nothing of ours");
    expect(foldsOf("varde").get("list")).toBeUndefined();
    vi.unstubAllGlobals();
  });
});

describe("the colours", () => {
  // What stands on what is computed for all of them in styles/contrast.test.ts.
  const css = readFileSync("src/persona/persona.css", "utf8");

  it("uses no other ones for its texts", () => {
    const used = [...css.matchAll(/[{;]\s*color:\s*var\(--([\w-]+)\)/g)].map((m) => m[1]);
    expect([...new Set(used)].filter((c) => !["fg", "fg-muted", "psn-ok", "psn-warn", "danger"].includes(c))).toEqual([]);
    expect(css).not.toContain("--fg-faint");
  });
});

describe("the keepers", () => {
  it("proposes the ticked projects that were used most, and none that has one", () => {
    const open = { open: true };
    const all = [tick("a", { ...open, sessions: 1 }), tick("b", { ...open, sessions: 9 }), tick("c", { sessions: 20 }), tick("d", { ...open, sessions: 5, has_keeper: true }), tick("e", { ...open, sessions: 3 }), tick("f", open), tick("g", { ...open, sessions: 2 })];
    const { first, rest } = askedFor(all);
    expect(first.map((p) => p.id)).toEqual(["b", "e", "g"]);
    expect(rest.map((p) => p.id)).toEqual(["a", "f"]);
    expect(askedFor([tick("f", open)])).toMatchObject({ first: [], rest: [{ id: "f" }] });
  });

  it("shows a right where it is, also when the project has no tick any more", () => {
    const { first, rest } = rightsOf({ projects: [tick("a", { open: true }), tick("b"), tick("c", { open: true }), tick("d")], rights: { c: "given", d: "ended" } });
    expect([first.map((p) => p.id), rest.map((p) => p.id)]).toEqual([["c", "d"], ["a"]]);
    expect(looks(shown({ rights: { a: "given" } }))).not.toBe(looks(shown()));
  });

  it("says how GitHub guards the first branch, and never that it does when nobody knows", () => {
    expect(mainLine({ branch: "main", is: "yes" })).toBe("GitHub protects “main”.");
    expect(mainLine({ branch: "main", is: "part" })).toContain("only in part");
    expect(mainLine({ branch: "main", is: "no" })).toContain("does not protect");
    const at = (repo: string, is: "yes" | "part" | "no" | "unknown") => protectionPage(repo, { branch: "main", is });
    expect([at("an-org/shop", "no"), at("an-org/shop", "part")]).toEqual(Array(2).fill("https://github.com/an-org/shop/settings/branches"));
    expect([at("an-org/shop", "yes"), at("an-org/shop", "unknown"), at("git.example.org/an-org/shop", "no"), at("/w/far.git", "no")]).toEqual([null, null, null, null]);
    expect(mainLine({ branch: null, is: "unknown" })).toBe("Whether GitHub protects the main branch is not known.");
  });

  it("counts what still waits for a mark", () => {
    const ways = [{ key: "branch main", free: false }, { key: "make deploy", free: false }, { key: "branch side", free: true }];
    expect(ways.map(unmarked)).toEqual(["Not marked: waits", "Not marked: waits", "Not marked: goes through"]);
    expect([notMarked(ways, new Map()), notMarked(ways, new Map([["branch main", "test"]])), notMarked(ways, new Map([["branch main", 1], ["make deploy", 1]])), notMarked([], new Map())]).toEqual(["2 not marked, so they wait.", "1 not marked, so it waits.", "", ""]);
  });

  it("says in one line what a right let through", () => {
    const t = { at: 1, repo: "a/b", branch: "main", commit: "0123456789", folder: "/w/a", session: "s" };
    expect(throughLine({ ...t, what: "push", of: "" }, t.at)).toContain("Push of main at 0123456, from /w/a");
    expect(throughLine({ ...t, what: "merge", of: "#7" }, t.at)).toContain("Merge of #7 into main at 0123456");
    expect(throughLine({ ...t, what: "deploy", of: "make deploy-dev", commit: "" }, t.at)).toContain("Deploy: make deploy-dev, from");
  });

  it("says of a session that was told to go on what became of it", () => {
    const a = { n: 1, at: 1, who: "Ada", project: "p", title: null, open: 1, state: "told" as const, works: true };
    expect(actLine(a, a.at)).toMatch(/^Ada told it to go on, \d\d:\d\d, with 1 task open\. It works on that now\.$/);
    expect(actLine({ ...a, works: false, open: 2 }, a.at)).toMatch(/2 tasks open\. It has stopped again\.$/);
    expect(actLine({ ...a, state: "stopped" }, a.at)).toContain("You stopped it.");
    for (const state of ["not", "will", "before"] as const) expect(actLine({ ...a, state }, a.at)).toMatch(/^Ada wanted it to go on/);
    expect(looks(shown({ acts: [a] }))).not.toBe(looks(shown({ acts: [{ ...a, works: false }] })));
  });

  it("says beside a name who is awake and where something waits", () => {
    const one = (waits: boolean) => ({ id: "p-1", name: "Shop's keeper", waits });
    expect([nameNote(one(false), false), nameNote(one(true), false), nameNote(one(true), true)]).toEqual(["", "waits for you", "awake, waits for you"]);
  });
});
