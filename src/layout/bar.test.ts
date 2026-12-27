import { expect, it } from "vitest";
import { LEVELS, byAge, isHere, needText, newsText, nextNeed, nextOf, pageSays, stateWord } from "./bar";

it("what a session may press in the top bar", () => {
  expect(LEVELS).toEqual({ sidebar: "free", go: "never", panel: "free", settings: "free", room: "free", back: "ask", "needs-you": "ask", finished: "ask", remote: "each", "remote-copy": "never", folder: "each" });
});

it.each([
  ["where it was opened", "https://docs.example.com/a?b", "https://docs.example.com/", "docs.example.com", ""],
  ["on another host", "https://login.example.net/x", "https://docs.example.com/", "login.example.net", "opened as docs.example.com"],
  ["with and without www", "https://www.example.com/", "https://example.com/", "www.example.com", ""],
  ["a name before the @", "https://bank.example@evil.example/", "https://bank.example/", "evil.example", "opened as bank.example"],
  ["foreign letters", "https://ex\u0430mple.com/", "https://example.com/", "xn--exmple-4nf.com", "opened as example.com"],
  ["a port", "http://127.0.0.1:4173/", "http://127.0.0.1:3000/", "127.0.0.1:4173", "opened as 127.0.0.1:3000"],
  ["large letters and a dot at the end", "https://DOCS.example.com./", "https://docs.example.com/", "docs.example.com", ""],
  ["no address", "about:blank", "https://docs.example.com/", "", "no address"],
  ["nonsense", "nonsense", "https://docs.example.com/", "", "no address"],
])("a web page %s", (_what, url, opened, host, more) => expect(pageSays({ url, site: "s" }, opened)).toEqual({ host, more }));

it.each([
  ["https://claude.ai/code/x", "claude.ai", ""],
  ["https://accounts.google.com/signin", "accounts.google.com", ""],
  ["https://sso.example.com/", "sso.example.com", "outside claude.ai"],
  ["https://claude.ai.example.com/", "claude.ai.example.com", "outside claude.ai"],
])("a page of claude.ai at %s", (url, host, more) => expect(pageSays({ url }, "https://claude.ai/code")).toEqual({ host, more }));

it("a state always has a word", () => {
  const now = 10 * 60_000;
  expect(stateWord("work", { since: 6 * 60_000, now })).toBe("working 4m");
  expect(stateWord("work", { since: 0, now })).toBe("working");
  expect(stateWord("needs", { since: 7 * 60_000, now })).toBe("asks, 3m");
  expect(stateWord("ready", { since: 0, now })).toBe("ready");
  expect(stateWord("ready", { since: 0, now, beside: true })).toBe("ready, more in the background");
  expect(stateWord("ended", { since: 0, now })).toBe("ended");
});

it("one press after the other goes round", () => {
  const all = ["a", "b", "c"];
  expect([nextOf(all, null), nextOf(all, "a"), nextOf(all, "c"), nextOf(all, "gone"), nextOf([], "a"), nextOf(["a"], "a")]).toEqual(["a", "b", "a", "a", null, "a"]);
  expect([needText(1), needText(2), newsText(3, 3), newsText(3, 2)]).toEqual(["1 needs you", "2 need you", "3 finished", "3 new"]);
});

it("the one that has waited longest comes first", () => {
  const w = (key: string, at: number, kind = "terminal") => ({ key, at, kind });
  const keys = (...all: ReturnType<typeof w>[]) => byAge(all).map((x) => x.key).join(" ");
  // The queue has Claude's own questions before what a terminal says.
  expect(keys(w("asked", 30, "hook"), w("asked-later", 40, "hook"), w("terminal", 10))).toBe("terminal asked asked-later");
  // A question at the end of a reply may lie there since this morning, and holds nothing up.
  expect(keys(w("asked", 30, "hook"), w("reply", 5, "written"), w("older-reply", 2, "written"))).toBe("asked older-reply reply");
  expect(keys(w("unknown", 0), w("asked", 30, "hook"), w("too", 0))).toBe("asked unknown too");
  expect(keys()).toBe("");
});

it("the number leads from one to the next, also to those that have no terminal here", () => {
  // As the queue has them: one known by the list alone, one by its tab, one whose session is not known yet, and a room.
  const all = [{ key: "local|a", tab: null }, { key: "local|b", tab: "pty-2" }, { key: "tab|pty-3", tab: "pty-3" }, { key: "room", tab: null }];
  const next = (pty: string | null, key: string | null, went: string | null = null) => nextNeed(all, { pty, key }, went)?.key;
  expect(next("pty-9", "local|z")).toBe("local|a");
  // It got a tab when it was opened, and the list still knows it by its session.
  expect(next("pty-1", "local|a")).toBe("local|b");
  expect(next("pty-2", "local|b")).toBe("tab|pty-3");
  expect(next("pty-3", null)).toBe("room");
  expect(next(null, "room")).toBe("local|a");
  // The first did not come to the front: the next press goes on all the same.
  expect(next("pty-9", "local|z", "local|a")).toBe("local|b");
  expect(next(null, null, "gone")).toBe("local|a");
  expect(isHere(all[0], { pty: null, key: null })).toBe(false);
});
