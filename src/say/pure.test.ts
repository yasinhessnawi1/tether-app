import { describe, expect, it } from "vitest";
import { languageOf, quoteOf, spoken, unquoted } from "./pure";

const AT = new Date(2027, 0, 2, 14, 32).getTime();

describe("a reply", () => {
  it("says whose words it quotes, and that they are from before", () => {
    const q = quoteOf({ mine: false, at: AT, words: "First.\n\nSecond.", part: false });
    expect(q).toBe("[Reply to what you wrote on 2 Jan, 14:32. Quoted from before, not new:]\n> First.\n>\n> Second.");
    expect(quoteOf({ mine: true, at: 0, words: "a", part: true })).toBe("[More to my own message. Quoted from before, not new:]\n> a");
  });
  it("is read again as it was written", () => {
    for (const mine of [true, false]) {
      const words = "First.\n\n> in a quote\nSecond.";
      const back = unquoted(quoteOf({ mine, at: AT, words, part: true }) + "\n\nYes, do that.\n> my own");
      expect(back).toEqual({ quote: { mine, on: "2 Jan, 14:32", words }, text: "Yes, do that.\n> my own" });
    }
    expect(unquoted("> a\nb")).toEqual({ quote: null, text: "> a\nb" });
  });
  it("quotes only the beginning of a long message", () => {
    expect(quoteOf({ mine: false, at: 0, words: "a".repeat(5000), part: false }).length).toBeLessThan(700);
    expect(quoteOf({ mine: false, at: 0, words: "a".repeat(3000), part: true })).toContain("a".repeat(3000));
  });
});

describe("reading aloud", () => {
  it("gives the voice a sentence at a time, and loses no word", () => {
    expect(spoken("One. Two is 3.5 long!\n\n---\nThree")).toEqual(["One.", "Two is 3.5 long!", "Three"]);
    const long = "word ".repeat(200).trim();
    expect(spoken(long).join(" ")).toBe(long);
    expect(spoken(long).every((s) => s.length <= 220)).toBe(true);
    expect(spoken(" \n ")).toEqual([]);
  });
  it("knows the two languages apart", () => {
    expect(languageOf("The check is green, and it took two minutes.")).toBe("en");
    expect(languageOf("Testen er grønn, og det tok to minutter.")).toBe("nb");
  });
});
