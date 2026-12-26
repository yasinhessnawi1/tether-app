import { describe, expect, it } from "vitest";
import { atPrompt, programFacts, sessionSays, signOf, statusFacts, wordOf, type Facts } from "./signs";

describe("the sign of a state", () => {
  const table: [string, Facts, string][] = [
    ["waits for the person", { runs: true, asks: true }, "needs"],
    ["waits, and rang its bell too", { runs: true, asks: true, finished: true }, "needs"],
    ["waits at a limit", { runs: true, asks: true, limited: true }, "needs"],
    ["broken", { runs: true, broken: true, finished: true }, "error"],
    ["finished, not looked at", { runs: true, finished: true }, "done"],
    ["a page with news", { page: true, finished: true }, "done"],
    ["works", { runs: true, working: true }, "work"],
    ["works again after a limit", { runs: true, working: true, limited: true }, "work"],
    ["runs, at its limit", { runs: true, limited: true }, "limit"],
    ["closed at its limit", { limited: true }, "limit"],
    ["runs", { runs: true }, "ready"],
    ["a tab that ended", { ended: true }, "ended"],
    ["a page", { page: true }, "page"],
    ["closed", {}, "closed"],
  ];
  for (const [name, facts, sign] of table) it(name, () => expect(signOf(facts)).toBe(sign));

  it("reads the registry and the programs", () => {
    expect(["waiting", "busy", "idle", "shell", null, undefined].map((s) => signOf(statusFacts(s)))).toEqual(["needs", "work", "ready", "ready", "closed", "closed"]);
    expect(["blocked", "error", "working", "done", "idle", null].map((s) => signOf({ runs: true, ...programFacts(s) }))).toEqual(["needs", "error", "work", "ready", "ready", "ready"]);
  });
});

describe("a session in the list", () => {
  const tab = (state: string | null, news = false, since = 50) => ({ state, since, news });
  const table: [string, Parameters<typeof sessionSays>, string, number][] = [
    ["closed", [null, null], "closed", 0],
    ["runs elsewhere", [{ status: "busy", statusAt: 7 }, null], "work", 7],
    ["just started in a tab, not in the registry yet", [null, tab("working")], "work", 50],
    ["on an older machine", [{ status: "busy" }, null], "work", 0],
    ["its tab knows it sooner", [{ status: "idle", statusAt: 7 }, tab("blocked")], "needs", 50],
    ["it has stopped, says its tab", [{ status: "busy", statusAt: 7 }, tab("idle")], "ready", 7],
    ["finished, not looked at", [{ status: "idle", statusAt: 7 }, tab("done", true)], "done", 7],
    ["finished, and seen", [{ status: "idle", statusAt: 7 }, tab("done")], "ready", 7],
    ["asks something its tab does not tell", [{ status: "waiting", statusAt: 7 }, tab("idle")], "needs", 7],
    ["a tab that says nothing", [{ status: "busy", statusAt: 7 }, tab(null)], "work", 7],
    ["a tab from before this page", [{ status: "busy", statusAt: 7 }, tab("working", false, 0)], "work", 7],
    ["the same, but the list is behind", [{ status: "idle", statusAt: 7 }, tab("working", false, 0)], "work", 0],
    ["only something in the background works", [{ status: "shell", statusAt: 7 }, tab("working")], "ready", 7],
    ["at its limit", [{ status: "idle", statusAt: 7 }, null, true], "limit", 7],
  ];
  for (const [name, args, sign, since] of table) it(name, () => expect(sessionSays(...args)).toMatchObject({ sign, since }));
});

describe("the word beside it", () => {
  const now = 1_800_000_000_000;
  const ago = (min: number) => now - min * 60_000;
  const table: [Parameters<typeof wordOf>[0], number | undefined, string][] = [
    ["needs", ago(3), "asks, 3m"],
    ["needs", ago(0.5), "asks"],
    ["work", ago(4), "working 4m"],
    ["work", ago(130), "working 2h"],
    ["error", ago(9), "error, 9m"],
    ["done", ago(9), "finished"],
    ["ended", ago(9), "ended"],
    ["limit", ago(9), "limit"],
    // an older machine does not say since when, and the clock of another one may be ahead
    ["work", undefined, "working"],
    ["work", 0, "working"],
    ["needs", now + 90_000, "asks"],
  ];
  for (const [sign, since, word] of table) it(sign + " " + since + ": " + word, () => expect(wordOf(sign, { since, used: ago(300), now })).toBe(word));
  it("says that something runs in the background", () => {
    const { sign, beside } = sessionSays({ status: "shell", statusAt: 7 }, { state: "working", since: 50, news: false });
    expect(wordOf(sign, { beside, used: ago(300), now })).toBe("ready, more in the background");
    expect(sessionSays({ status: "shell" }, { state: "blocked", since: 50, news: false })).toEqual({ sign: "needs", since: 50 });
    expect(["idle", "shell", "busy", "waiting"].map((status) => atPrompt({ status }))).toEqual([true, true, false, false]);
  });
  it("says when it was used last, for one that does nothing", () => {
    expect(wordOf("ready", { since: ago(1), used: ago(300), now })).toBe("5h");
    expect(wordOf("closed", { used: ago(3000), now })).toBe("2d");
    expect(wordOf("closed", { now })).toBe("");
  });
});
