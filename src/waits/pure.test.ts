import { describe, expect, it } from "vitest";
import type { Ask } from "../notch/pure";
import { askText, drawn, Hold, HOLD_MS, laterNow, parseLater, putAside, queue, QUIET_MS, ROOM, type FromList, type FromTab, type Sources, type Wait } from "./pure";

const ask = (o: Partial<Ask> = {}): Ask => ({ id: 1, tab: null, session: "s1", cwd: "/home/a/garden-map", tool: "Bash", input: { command: "pnpm migrate --to 14" }, at: 1000, machine: "local", label: "", long: false, away: false, ways: [], agent: "", sent: null, ignored: false, doubt: false, ...o });
const question = (text: string, o: Partial<Ask> = {}) => ask({ tool: "AskUserQuestion", input: { questions: [{ question: text, header: "", options: [{ label: "Yes" }] }] }, ...o });
const written = (o: Partial<Ask> = {}) => ask({ tool: "WrittenQuestion", input: { questions: [{ question: "Shall I go on?" }] }, ...o });
const row = (id: string, o: Partial<FromList> = {}): FromList => ({ machine: "local", id, title: "Title of " + id, error: false, since: 0, ...o });
const tab = (id: string | null, o: Partial<FromTab> = {}): FromTab => ({ tab: "t-" + id, machine: "local", id, title: "Tab of " + id, error: false, msg: "", since: 0, ...o });
const q = (s: Partial<Sources>, seen?: Map<string, number>) => queue({ asks: [], list: [], tabs: [], room: false, ...s }, seen);
const keys = (all: Wait[]) => all.map((w) => w.key);

describe("the queue", () => {
  it("has one row for a session that three places know of", () => {
    const all = q({ asks: [ask({ tab: "t-s1" })], list: [row("s1", { since: 900 })], tabs: [tab("s1", { msg: "Allow this?" })] });
    expect(all).toHaveLength(1);
    expect(all[0]).toMatchObject({ key: "local|s1", kind: "hook", title: "Title of s1", text: "Run a command: pnpm migrate --to 14", at: 1000, tab: "t-s1" });
  });

  it("joins them by the terminal where the ids differ, and tells machines apart", () => {
    // It went on under another id, and the question still names the first one.
    expect(keys(q({ asks: [ask({ session: "old", tab: "t-s1" })], tabs: [tab("s1")], list: [row("s1")] }))).toEqual(["local|s1"]);
    expect(keys(q({ asks: [ask({ tab: "t-null" })], tabs: [tab(null)] }))).toEqual(["tab|t-null"]);
    expect(q({ list: [row("s1"), row("s1", { machine: "peer:b" })] })).toHaveLength(2);
  });

  it("puts what Claude asks before what a terminal says, and what rests last; within each the oldest first", () => {
    const all = q({
      asks: [written({ session: "w", at: 1 }), ask({ session: "b", at: 50 }), ask({ session: "a", at: 40, id: 2 })],
      list: [row("late", { since: 30 }), row("early", { since: 20 }), row("unknown")],
    });
    expect(keys(all)).toEqual(["local|a", "local|b", "local|early", "local|late", "local|unknown", "local|w"]);
  });

  it("takes the time of the question, else of the change, else when it was first seen", () => {
    const at = (s: Partial<Sources>, seen?: Map<string, number>) => q(s, seen)[0].at;
    expect(at({ asks: [ask({ at: 7 })], list: [row("s1", { since: 5 })] })).toBe(7);
    expect(at({ tabs: [tab("s1", { since: 6 })], list: [row("s1", { since: 5 })] })).toBe(6);
    expect(at({ tabs: [tab("s1")], list: [row("s1", { since: 5 })] })).toBe(5);
    expect(at({ list: [row("s1")] }, new Map([["local|s1", 3]]))).toBe(3);
    expect(at({ list: [row("s1")] })).toBe(0);
  });

  it("puts the words of a terminal in quotes, and says so where there are none", () => {
    const text = (s: Partial<Sources>) => q(s)[0].text;
    expect(text({ tabs: [tab("s1", { msg: 'Which "zone"?\nSign in again' })] })).toBe(`says "Which 'zone'? Sign in again"`);
    expect(text({ tabs: [tab("s1")] })).toBe("Waits for you in its tab");
    expect(text({ tabs: [tab("s1", { error: true })] })).toBe("Stopped with an error in its tab");
    expect(text({ list: [row("s1")] })).toBe("Waits for you in its terminal");
    // Only Tether's own finding stands there without quotes.
    expect(text({ tabs: [tab("s1", { error: true, msg: "x" })], list: [row("s1", { signedOut: "Studio" })] })).toBe("Sign in again: Studio");
  });

  it("writes what Tether says itself whole and without quotes", () => {
    const said = "A persona set this going, and Tether's guard was not there. Tether has stopped it.";
    expect(q({ tabs: [tab("s1", { msg: said, why: said, error: true, since: 5 })] })[0]).toMatchObject({ text: said, error: true, at: 5, tab: "t-s1" });
  });

  it("writes what Claude's hook says as it is, with what cannot be seen made seen", () => {
    expect(askText(question("Which time zone?"))).toBe("Which time zone?");
    expect(askText(question("a\u202Eb"))).toBe("a<U+202E>b");
    expect(askText(written())).toBe("Shall I go on?");
    expect(askText(ask({ agent: "tests" }))).toBe("agent tests: Run a command: pnpm migrate --to 14");
    expect(askText(ask({ tool: "mcp__mail__send_it", input: { to: "x" } }))).toBe("Use send it from mail");
    expect(askText(ask({ long: true }))).toBe("Run a command");
    expect(askText(ask({ ignored: true, sent: "Yes" }))).toMatch(/still asks/);
    expect(askText(question("x".repeat(500))).length).toBeLessThan(210);
  });

  it("leaves out what was answered, and shows the older of two questions of one session", () => {
    expect(q({ asks: [ask({ sent: "Yes" })] })).toEqual([]);
    expect(q({ asks: [ask({ sent: "Yes", ignored: true })] })).toHaveLength(1);
    expect(q({ asks: [question("second", { at: 9, id: 2 }), question("first", { at: 5 })] }).map((w) => w.text)).toEqual(["first"]);
    expect(q({ asks: [written({ at: 1 }), question("stops it", { at: 5, id: 2 })] })[0].text).toBe("stops it");
  });

  it("says in Tether's own words why a tab waits, not as if its program had said it", () => {
    expect(q({ tabs: [tab("s1", { why: "Its old Claude still runs there." })] })[0].text).toBe("Its old Claude still runs there.");
  });

  it("has the room, which is no session", () => {
    expect(q({ room: true })[0]).toMatchObject({ key: ROOM, session: null, tab: null });
  });
});

describe("later", () => {
  const known = new Set(["local|s1"]);
  const aside = (s: Partial<Sources>) => putAside({}, q(s)[0], 5000);
  const stays = (had: ReturnType<typeof aside>, s: Partial<Sources>, now = 6000) => Object.keys(laterNow(had, q(s), known, now)).length === 1;

  it("holds until the session asks something new", () => {
    const one = aside({ asks: [ask()] });
    expect(stays(one, { asks: [ask()] })).toBe(true);
    expect(stays(one, { asks: [ask({ at: 2000 })] }), "another question").toBe(false);
    expect(stays(one, { asks: [ask({ sent: "Yes", ignored: true })] }), "Claude did not take the answer").toBe(false);
    // The question went to its terminal, where it still stands.
    expect(stays(one, { list: [row("s1", { since: 900 })] })).toBe(true);
    const said = aside({ tabs: [tab("s1", { msg: "Which zone?" })] });
    expect(stays(said, { tabs: [tab("s1", { msg: "Which zone?", since: 77 })] })).toBe(true);
    expect(stays(said, { tabs: [tab("s1", { msg: "Delete it?" })] })).toBe(false);
    expect(stays(said, { asks: [ask()] })).toBe(false);
    const waiting = aside({ list: [row("s1", { since: 900 })] });
    expect(stays(waiting, { list: [row("s1", { since: 950 })] }), "it waited, worked, and waits again").toBe(false);
  });

  it("survives a restart, where a tab has not said its words yet", () => {
    const one = parseLater(JSON.stringify(aside({ tabs: [tab("s1", { msg: "Which zone?", since: 80 })], list: [row("s1", { since: 90 })] })));
    expect(stays(one, { list: [row("s1", { since: 90 })] })).toBe(true);
    expect(stays(one, {})).toBe(true); // seen for the first time without waiting: not yet
    expect(Object.keys(laterNow(one, [], new Set(), 6000)), "its machine has not been read").toHaveLength(1);
    for (const raw of [null, "", "[]", "{", '{"a":{"ask":1}}', '{"a":null}']) expect(parseLater(raw)).toEqual({});
  });

  it("ends when the session has not waited for a while, and not at a blink", () => {
    const one = aside({ list: [row("s1")] });
    const first = laterNow(one, [], known, 10_000);
    expect(first["local|s1"].quiet).toBe(10_000);
    expect(laterNow(first, q({ list: [row("s1")] }), known, 12_000)["local|s1"].quiet).toBeUndefined();
    expect(laterNow(first, [], known, 10_000 + QUIET_MS)).toEqual({});
  });
});

describe("rows that stand still", () => {
  it("holds while the pointer moves and a second longer, and while a button is down", () => {
    const h = new Hold();
    expect(h.left(0)).toBe(0);
    h.moved(100);
    expect(h.left(100 + HOLD_MS - 1)).toBe(1);
    expect(h.left(100 + HOLD_MS), "a pointer that only lies there holds nothing").toBe(0);
    h.pressed(5000, true);
    expect(h.left(999_999)).toBe(Infinity);
    h.pressed(6000, false);
    expect(h.left(6500)).toBe(500);
    h.typed();
    expect(h.left(6500), "typing lets go at once").toBe(0);
  });

  it("keeps what stands there, grey when it is gone, and lets nothing new in", () => {
    const [a, b, c, d] = q({ list: ["a", "b", "c", "d"].map((id, i) => row(id, { since: i + 1 })) });
    expect(drawn([], [a, b, c, d], false).map((r) => r.wait.key)).toEqual([a, b, c].map((w) => w.key));
    expect(drawn([], [a, b, c, d], false, true)).toHaveLength(4);
    expect(drawn([a, b], [b, c], true).map((r) => [r.wait.key, r.gone])).toEqual([[a.key, true], [b.key, false]]);
    expect(drawn([], [a], true)).toEqual([]);
    expect(drawn([a, b], [b, c], false).map((r) => r.wait.key)).toEqual([b.key, c.key]);
  });
});
