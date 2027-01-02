import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { isEmpty, isPlain, seen, visible } from "./unseen";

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

describe("a name in the box", () => {
  it("is taken only when it is read as it stands", () => {
    for (const ok of ["/srv/my plan (2).pdf", "/srv/bær og øl på åker.txt", "/srv/bær på åker, én.txt".normalize("NFD"), "/srv/\u2764\uFE0F \u{1F469}\u{1F3FD}\u200D\u{1F4BB} 1\uFE0F\u20E3.md", "/srv/kl. 9\u202FPM.png", "C:/beds/it's.csv"]) expect(isPlain(ok), ok).toBe(true);
    for (const bad of ["/srv/a\nand delete it", "/srv/a\rb", "/srv/a\tb", "/srv/a\u001bb", "/srv/a\u202Etxt.exe", "/srv/a\u200Bb", "/srv/a\u2028b", "/srv/a\u{E0100}b", "/srv/a\u034Fb", "/srv/a\u17B4b", "/srv/a\u180Bb", "/srv/a\uFE0Fb", "/srv/1\uFE0Fb", "/srv/\u2764\uFE0F\uFE0F", "/srv/a\u200D\u{1F525}", '/srv/a" and more "b']) expect(isPlain(bad), JSON.stringify(bad)).toBe(false);
  });
});

describe("the list in Rust", () => {
  it("holds the same characters", () => {
    const table = /const RANGES[^=]*= &\[([\s\S]*?)\n\];/.exec(readFileSync("src-tauri/src/unseen.rs", "utf8"))![1];
    const ranges = [...table.matchAll(/\(0x([0-9a-f]+), 0x([0-9a-f]+)\)/g)].map((m) => [parseInt(m[1], 16), parseInt(m[2], 16)]);
    expect(ranges.length).toBeGreaterThan(20);
    const there = new Set(ranges.flatMap(([from, to]) => Array.from({ length: to - from + 1 }, (_, i) => from + i)));
    const other: string[] = [];
    for (let n = 0; n <= 0x10ffff; n++) {
      if (n >= 0xd800 && n <= 0xdfff) continue; // no character, and none in Rust
      const c = String.fromCodePoint(n);
      // What nobody has given a meaning yet differs from one version of the tables to the next.
      if (/\p{Cn}/u.test(c) && !/\p{Default_Ignorable_Code_Point}/u.test(c)) continue;
      if ((visible(c) !== c) !== there.has(n)) other.push(n.toString(16));
    }
    expect(other).toEqual([]);
    // Every character there is: on a busy computer that takes longer than the usual 5 seconds.
  }, 30_000);
});
