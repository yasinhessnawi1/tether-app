import { describe, expect, it } from "vitest";
import { CARD_MS, Faces, LINES, type Cards } from "./face";
import type { Facts } from "./pure";

const facts = (f: Partial<Facts>): Facts => ({ state: "prompt", background: false, waitsFor: null, card: null, session: "s", cwd: null, branch: null, model: null, context: null, mode: null, version: null, newer: false, live: false, guessed: false, broken: null, missing: null, blocks: null, ...f });
const NONE: Cards = { here: false, ignored: false };
const CARD: Cards = { here: true, ignored: false };

const made = (chosen: "view" | "terminal" = "view") => {
  const counted: string[] = [];
  return { f: new Faces(chosen, (w) => counted.push(w)), counted };
};

describe("which face is in front", () => {
  it("the terminal until Claude is ready, then the page", () => {
    const { f, counted } = made();
    f.see(facts({ state: "starting" }), NONE, 0);
    expect(f.now()).toEqual({ face: "terminal", why: LINES.starting, asks: false });
    // a question before the first prompt, answered by hand, does not keep it there
    f.typed();
    f.see(facts({}), NONE, 10);
    expect(f.now().face).toBe("view");
    expect(counted).toEqual(["starting"]);
  });

  it("the terminal at once for what no card can answer", () => {
    for (const waitsFor of ["dialog open", "sandbox request", "something of tomorrow"]) {
      const { f, counted } = made();
      f.see(facts({ state: "asks", card: false, waitsFor }), NONE, 0);
      expect(f.now()).toEqual({ face: "terminal", why: LINES.asks, asks: true });
      expect(counted).toEqual([waitsFor]);
      f.see(facts({}), NONE, 50);
      expect(f.now().face).toBe("view");
    }
  });

  it("waits a moment for a card, and no longer", () => {
    const { f } = made();
    const asks = facts({ state: "asks", card: true, waitsFor: "permission prompt" });
    f.see(asks, NONE, 100);
    expect([f.now().face, f.next(100)]).toEqual(["view", CARD_MS]);
    f.see(asks, CARD, 900);
    f.see(asks, CARD, 100 + 10 * CARD_MS);
    expect([f.now().face, f.next(100 + 10 * CARD_MS)]).toEqual(["view", null]);
    // The card has gone, and Claude asks on.
    f.see(asks, NONE, 200 + 10 * CARD_MS);
    expect(f.now().asks).toBe(true);
    // One that comes late takes the page back.
    f.see(asks, CARD, 300 + 10 * CARD_MS);
    expect(f.now().face).toBe("view");
  });

  it("the terminal when nobody says what Claude asks", () => {
    const { f, counted } = made();
    f.see(facts({ state: "asks" }), NONE, 0);
    f.see(facts({ state: "asks" }), NONE, CARD_MS);
    expect([f.now().face, counted]).toEqual(["terminal", ["no card"]]);
  });

  it("the terminal when an answer was not taken, even with another card there", () => {
    const { f } = made();
    f.see(facts({ state: "asks", card: true }), { here: true, ignored: true }, 0);
    expect(f.now().why).toBe(LINES.ignored);
  });

  it("the terminal with the reason when nothing can be read", () => {
    const { f } = made();
    f.see(facts({ broken: "The transcript could not be read" }), NONE, 0);
    expect(f.now()).toEqual({ face: "terminal", why: "The transcript could not be read", asks: false });
  });

  it("the key goes there and back", () => {
    const { f } = made();
    f.see(facts({}), NONE, 0);
    expect([f.toggle(), f.now().face]).toEqual([true, "terminal"]);
    // the person's choice stays, whatever happens
    f.see(facts({ state: "asks", card: false, waitsFor: "dialog open" }), NONE, 5);
    f.see(facts({}), NONE, 9);
    expect(f.now()).toEqual({ face: "terminal", why: null, asks: false });
    expect([f.toggle(), f.now().face, f.choice]).toEqual([false, "view", "view"]);
  });

  it("the key first gives the keyboard to a terminal that came by itself", () => {
    const { f, counted } = made();
    const asks = facts({ state: "asks", card: false, waitsFor: "dialog open" });
    f.see(asks, NONE, 0);
    expect([f.toggle(), f.now()]).toEqual([true, { face: "terminal", why: LINES.asks, asks: false }]);
    expect([f.toggle(), f.now().face]).toEqual([false, "view"]);
    // it does not come again for the same question
    f.see(asks, NONE, 5000);
    expect([f.now().face, counted.length]).toEqual(["view", 1]);
    // but for the next one
    f.see(facts({}), NONE, 6000);
    f.see(asks, NONE, 7000);
    expect([f.now().face, counted.length]).toEqual(["terminal", 2]);
  });

  it("does not go away under the hands of who types there", () => {
    const { f } = made();
    f.see(facts({ state: "asks", card: false, waitsFor: "dialog open" }), NONE, 0);
    f.typed();
    f.see(facts({}), NONE, 10);
    expect(f.now()).toEqual({ face: "terminal", why: null, asks: false });
  });

  it("counts nothing for who has chosen the terminal", () => {
    const { f, counted } = made("terminal");
    f.see(facts({ state: "starting" }), NONE, 0);
    f.see(facts({ state: "asks", card: false }), NONE, 10);
    expect([f.now().face, counted]).toEqual(["terminal", []]);
  });
});
