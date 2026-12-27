import { describe, expect, it } from "vitest";
import { stateWord } from "../layout/bar";
import { atPrompt, finishedBy, nowOf, programFacts, sessionSays, signOf, sinceOf, statusFacts, wordOf, type Facts, type Heard } from "./signs";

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

type Row = Parameters<typeof sessionSays>;
/** As a tab says it that has heard all this. */
const tabOf = (heard: Heard, news = false, at = 50): NonNullable<Row[1]> => {
  const now = nowOf(heard);
  return { ...now, news, since: sinceOf(now.state, at, heard.live ?? null) };
};

describe("finished, where the terminal says nothing of itself", () => {
  const says = (state: string, background = false): Heard => ({ doing: { state, background } });
  /** What is known one after the other, and whether the tab has news at the end. The tab is not looked at. */
  const table: [string, Heard[], boolean][] = [
    ["a turn has ended", [says("prompt"), says("answers"), says("prompt")], true],
    ["it was at its prompt when it was first seen", [{}, says("prompt")], false],
    ["it answers still", [says("prompt"), says("answers")], false],
    ["it asks", [says("answers"), says("asks")], false],
    ["it was answered with a no", [says("asks"), says("prompt")], false],
    ["it was answered, and went on to its end", [says("asks"), says("answers"), says("prompt")], true],
    ["the turn has ended, and an agent runs on", [says("answers"), says("prompt", true)], false],
    ["and now the agent has ended too", [says("answers"), says("prompt", true), says("prompt")], true],
    ["the next turn has begun", [says("answers"), says("prompt"), says("answers")], false],
    ["it broke off", [says("answers"), says("failed")], false],
    ["only the registry knows it", [{ live: { status: "idle" } }, { live: { status: "busy" } }, { live: { status: "idle" } }], true],
    ["on a Mac the terminal says it, and nobody else", [{ own: "working", ...says("answers") }, { own: "working", ...says("prompt") }, { own: "idle", ...says("prompt") }], false],
  ];
  it.each(table)("%s", (_what, heard, news) => {
    let [now, has]: [ReturnType<typeof nowOf>, boolean] = [{ state: null, beside: false }, false];
    for (const h of heard) {
      const next = nowOf(h);
      has = finishedBy(h.own, now, next) ?? has;
      now = next;
    }
    expect(has).toBe(news);
  });
});

describe("what a session does now, from all who say something about it", () => {
  const doing = (state: string, background = false) => ({ state, background });
  const table: [string, Heard, string | null, string][] = [
    // Windows: the terminal says nothing at all.
    ["Windows, a turn runs", { doing: doing("answers"), live: { status: "idle" } }, "working", "working"],
    ["Windows, it asks", { doing: doing("asks"), live: { status: "busy" } }, "blocked", "asks"],
    ["Windows, at its prompt", { doing: doing("prompt"), live: { status: "busy" } }, "idle", "ready"],
    ["Windows, an agent runs beside its prompt", { doing: doing("prompt", true), live: { status: "busy" } }, "idle", "ready, more in the background"],
    ["Windows, only the registry has spoken yet", { live: { status: "busy" } }, "working", "working"],
    ["nobody has said anything", {}, null, "ready"],
    ["it has only just started", { doing: doing("starting") }, null, "ready"],
    // A Mac: the terminal says "working" also while only something beside the prompt works.
    ["a new turn while something runs beside it", { own: "working", doing: doing("answers"), live: { status: "shell" } }, "working", "working"],
    ["the turn is over, and the registry is behind", { own: "working", doing: doing("prompt", true), live: { status: "busy" } }, "idle", "ready, more in the background"],
    ["the terminal hears of the end first", { own: "idle", doing: doing("answers"), live: { status: "busy" } }, "idle", "ready"],
    ["the terminal hears of a question first", { own: "blocked", doing: doing("answers"), live: { status: "busy" } }, "blocked", "asks"],
    ["a turn has begun, and nobody else knows", { own: "working" }, "working", "working"],
    ["done, and a command runs on", { own: "done", live: { status: "shell" } }, "done", "ready, more in the background"],
    ["on another machine, only the registry knows of the agent", { own: "working", live: { status: "shell" } }, "idle", "ready, more in the background"],
    ["a dialog that the terminal does not tell", { own: "idle", live: { status: "waiting" } }, "blocked", "asks"],
    // The page in front is what the person sees.
    ["its page says that it works", { page: doing("answers"), own: "idle", live: { status: "shell" } }, "working", "working"],
    ["its page has seen the dialog", { page: doing("asks"), own: "idle", live: { status: "idle" } }, "blocked", "asks"],
    ["its page says that it broke off", { page: doing("failed"), own: "working" }, "error", "error"],
    ["its page is ready, and an agent runs", { page: doing("prompt"), own: "working", doing: doing("prompt", true) }, "idle", "ready, more in the background"],
    ["its page knows nothing yet", { page: doing("starting"), own: "working" }, "working", "working"],
  ];
  for (const [name, heard, state, word] of table)
    it(name, () => {
      const tab = tabOf(heard, false, 0);
      expect(tab.state).toBe(state);
      // The top bar has the sign of the tab. The row has its own, and it is the same.
      const sign = signOf({ ...programFacts(tab.state), runs: true });
      expect(stateWord(sign, tab)).toBe(word);
      const row = sessionSays(heard.live ?? null, tab);
      expect([row.sign, !!row.beside]).toEqual([sign, tab.beside]);
    });
});

describe("a session in the list", () => {
  const table: [string, Row, string, number][] = [
    ["closed", [null, null], "closed", 0],
    ["runs elsewhere", [{ status: "busy", statusAt: 7 }, null], "work", 7],
    ["just started in a tab, not in the registry yet", [null, tabOf({ own: "working" })], "work", 50],
    ["on an older machine", [{ status: "busy" }, null], "work", 0],
    ["its tab knows it sooner", [{ status: "idle", statusAt: 7 }, tabOf({ own: "blocked", live: { status: "idle", statusAt: 7 } })], "needs", 50],
    ["it has stopped, says its tab", [{ status: "busy", statusAt: 7 }, tabOf({ own: "idle", live: { status: "busy", statusAt: 7 } })], "ready", 50],
    ["finished, not looked at", [{ status: "idle", statusAt: 7 }, tabOf({ own: "done", live: { status: "idle", statusAt: 7 } }, true)], "done", 50],
    ["finished, and seen", [{ status: "idle", statusAt: 7 }, tabOf({ own: "done", live: { status: "idle", statusAt: 7 } })], "ready", 50],
    ["asks something its tab does not tell", [{ status: "waiting", statusAt: 7 }, tabOf({ own: "idle", live: { status: "waiting", statusAt: 7 } }, false, 0)], "needs", 7],
    ["a tab that says nothing", [{ status: "busy", statusAt: 7 }, tabOf({ own: null, live: { status: "busy", statusAt: 7 } }, false, 0)], "work", 7],
    ["a tab from before this page", [{ status: "busy", statusAt: 7 }, tabOf({ own: "working", live: { status: "busy", statusAt: 7 } }, false, 0)], "work", 7],
    ["the same, but the list is behind", [{ status: "idle", statusAt: 7 }, tabOf({ own: "working", live: { status: "idle", statusAt: 7 } }, false, 0)], "work", 0],
    ["only something in the background works", [{ status: "shell", statusAt: 7 }, tabOf({ own: "working", live: { status: "shell", statusAt: 7 } }, false, 0)], "ready", 7],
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
    const { sign, beside } = sessionSays({ status: "shell", statusAt: 7 }, tabOf({ own: "working", live: { status: "shell" } }));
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
