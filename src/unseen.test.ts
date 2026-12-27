import { describe, expect, it } from "vitest";
import { isEmpty, seen, visible } from "./unseen";

describe("what nobody sees", () => {
  it("is shown, everywhere", () => {
    for (const c of ["\u{E0100}", "\u034F", "\u17B4", "\u17B5", "\u180B", "\u180F", "\uFE00", "\uFE0F", "\u200D", "\u202E", "\u3164", "\u{E0041}", "\u2028", "\u0600"]) {
      const code = "a<U+" + c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0") + ">b";
      expect([seen("a" + c + "b"), visible("a" + c + "b"), isEmpty(c)]).toEqual([code, code, true]);
    }
  });
  it("leaves letters and emoji as they are", () => {
    for (const t of ["bær på åker, én", "bær på åker, én".normalize("NFD"), "\u2764\uFE0F 1\uFE0F\u20E3 \u{1F469}\u{1F3FD}", "日本 हिन्दी ខ្មែរ\n\tx"]) expect([seen(t), visible(t)]).toEqual([t, t]);
    expect(seen("\u2764\uFE0F\u200D\u{1F525} 9\u202FPM")).toBe("\u2764\uFE0F\u200D\u{1F525} 9\u202FPM");
    expect(visible("\u{1F469}\u200D\u{1F4BB} 9\u202FPM")).toBe("\u{1F469}<U+200D>\u{1F4BB} 9<U+202F>PM");
  });
});
