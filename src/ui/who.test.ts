import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { CLAIM_MS, OTHER, PERSON, as, asNow, byMenu, madeBy, madeNow, stillTheirs, who, whoIs } from "./who";

const real = (type: string) => ({ type, isTrusted: true });
const made = (type: string) => ({ type, isTrusted: false });

describe("who acts", () => {
  // Each way that leads to TermTabs.activate, and what the browser says while it runs.
  it.each([
    ["a click on a tab, a row or +", null, real("click"), true],
    ["a key of the app", null, real("keydown"), true],
    ["Enter in a form", null, real("submit"), true],
    ["a file let go over the terminal", null, real("drop"), true],
    ["a press by a session", { person: false, name: "Tests" }, made("click"), false],
    ["a press by a session that nobody named", null, made("click"), false],
    ["a step of a session that opens a tab", { person: false, name: "Tests" }, undefined, false],
    ["a session that comes back", null, made("tether://came-back"), false],
    ["one that goes on after it broke, from a timer", null, undefined, false],
    ["the window came to the front", null, real("focus"), false],
    ["a frame said something", null, real("message"), false],
    ["the menu of the Mac, or a click on the notch", PERSON, undefined, true],
  ])("%s", (_what, told, event, person) => {
    expect(whoIs(told, event).person).toBe(person);
  });

  it("is said for as long as the work runs, and no longer", () => {
    expect(who()).toEqual(OTHER);
    expect(as({ person: false, name: "Tests" }, () => who().name)).toBe("Tests");
    expect(() => as(PERSON, () => { throw new Error("x"); })).toThrow();
    expect(who()).toEqual(OTHER);
  });

  it("is kept over a wait", async () => {
    const go = as({ person: false, name: "Tests" }, asNow);
    const mine = as(PERSON, asNow);
    await Promise.resolve();
    expect(go(who)).toEqual({ person: false, name: "Tests" });
    expect(mine(who)).toEqual(PERSON);
  });

  // A session presses, and then the person takes "New" from the menu of the Mac: no key and no click of it
  // reaches the page. Whose dialog is it, when it opens at once and when it opens after a wait?
  const session = { person: false, name: "Tests", key: "a" };
  const open = () => {
    const dialog = {};
    madeNow(dialog);
    return dialog;
  };
  const openLater = async () => {
    const begun = asNow();
    await Promise.resolve();
    await Promise.resolve();
    return begun(open);
  };
  it("a dialog belongs to whoever opened it, whatever a session pressed last", async () => {
    as(session, () => {});
    expect(madeBy(byMenu(open), "a")).toBe(false);
    const late = byMenu(openLater);
    // and once more while the person waits for it
    const own = as(session, open);
    expect(madeBy(await late, "a")).toBe(false);
    expect(madeBy(own, "a")).toBe(true);
    expect(madeBy(await as(session, openLater), "a")).toBe(true);
    // Another session of the same name, and one that opens by itself.
    expect(madeBy(as({ ...session, key: "b" }, open), "a")).toBe(false);
    expect(madeBy(open(), "a")).toBe(false);
  });

  it("a press in the menu of the Mac is one more act of the person", async () => {
    const begun = as(PERSON, asNow);
    expect(byMenu(who)).toEqual(PERSON);
    // They went on to something else, so what began before takes no keyboard from it.
    expect(begun(who)).toEqual(OTHER);
  });

  it.each([
    ["at once", [0, 1], [-1, -1], [400, 1], true],
    ["they have typed or clicked since", [0, 1], [-1, -1], [400, 2], false],
    ["it took too long", [0, 1], [-1, -1], [CLAIM_MS + 1, 1], false],
    ["it waited for their answer in a dialog", [0, 1], [60_000, 3], [60_500, 3], true],
    ["they went on after the answer", [0, 1], [60_000, 3], [60_500, 4], false],
    ["an answer from before does not count", [5000, 4], [1000, 3], [5000 + CLAIM_MS + 1, 4], false],
  ] as const)("after a wait: %s", (_what, began, answered, now, is) => {
    const mark = ([at, acts]: readonly [number, number]) => ({ at, acts });
    expect(stillTheirs(mark(began), mark(answered), mark(now))).toBe(is);
  });

  it("nothing else gives a terminal the keyboard", () => {
    const tabs = readFileSync("src/terminal/tabs.ts", "utf8");
    // Every place that focuses a terminal asks who acts, in one of these two.
    expect(tabs.match(/view\.focus\(\)/g)).toHaveLength(1);
    expect(tabs.match(/view\.show\(/g)).toHaveLength(1);
    expect(tabs).not.toMatch(/activate\([^)]*(true|false)\)/);
  });
});
