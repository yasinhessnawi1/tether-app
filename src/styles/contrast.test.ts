import { readFileSync, readdirSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { defaultHighlightStyle } from "@codemirror/language";
import { HUES } from "../viewer/hues";

const TOKENS = "src/styles/tokens.css";
const bare = (css: string) => css.replace(/\/\*[\s\S]*?\*\//g, "");
const read = (file: string) => bare(readFileSync(file, "utf8"));
const files = (end: string) => readdirSync("src", { recursive: true }).map((f) => "src/" + f.replace(/\\/g, "/")).filter((f) => f.endsWith(end));

type Colours = Record<string, string>;
const blocks = [...read(TOKENS).matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, name, body]) => ({
  name: name.trim().replace(/\s+/g, " "),
  vars: Object.fromEntries([...body.matchAll(/--([\w-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()])) as Colours,
}));
const block = (name: string): Colours => {
  const found = blocks.filter((b) => b.name === name);
  if (found.length !== 1) throw new Error(found.length + " blocks " + name);
  return found[0].vars;
};
const dark = block(':root, [data-theme="dark"]');
const light = { ...dark, ...block('[data-theme="light"]') };
const more = block(':root[data-contrast="more"], :root[data-contrast="more"] [data-theme="dark"]');
const screen = block(":root");
const looks: [string, Colours][] = [
  ["dark", dark],
  ["light", light],
  ["dark, more contrast", { ...dark, ...more }],
  ["light, more contrast", { ...light, ...more, ...block(':root[data-contrast="more"][data-theme="light"]') }],
];

const value = (all: Colours, name: string): string => {
  const v = all[name];
  const to = /^var\(--([\w-]+)\)$/.exec(v ?? "")?.[1];
  if (to) return value(all, to);
  if (!/^#[0-9a-f]{6}$/.test(v ?? "")) throw new Error(`--${name} is ${v}`);
  return v;
};
const bright = (hex: string) => {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const contrast = (a: string, b: string) => {
  const [x, y] = [bright(a), bright(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};

const GROUNDS = ["bg-elev", "bg", "bg-raised", "bg-input", "bg-hover", "bg-active", "signal-wash"];
const HUE = ["red", "green", "yellow", "blue", "magenta", "cyan", "white"];
const TEXT: [string, string[]][] = [
  ...["fg", "fg-muted", "fg-faint", "accent", "warn", "danger", "ok"].map((t): [string, string[]] => [t, GROUNDS]),
  ["accent-fg", ["accent"]],
  ["fill-fg", ["fill", "fill-hover", "danger-fill", "danger-hover"]],
  ["bg", ["warn"]],
  ["fg", ["t-select"]],
  ["t-dim", ["bg"]],
  ...[...HUE.map((n) => "t-" + n), ...["black", ...HUE].map((n) => "t-bright-" + n)].map((t): [string, string[]] => [t, ["bg"]]),
  ...["keyword", "string", "number", "name", "type"].map((t): [string, string[]] => ["c-" + t, ["bg", "bg-elev", "bg-hover"]]),
];
const SHAPES: [string, string[]][] = [
  ["edge", GROUNDS],
  ["signal-line", GROUNDS],
];

describe("the colours of tokens.css", () => {
  for (const [name, all] of looks)
    it("can be read: " + name, () => {
      const weak: string[] = [];
      for (const [pairs, least] of [[TEXT, 4.5], [SHAPES, 3]] as const)
        for (const [on, grounds] of pairs)
          for (const ground of grounds) {
            const n = contrast(value(all, on), value(all, ground));
            if (n < least) weak.push(`${on} on ${ground}: ${n.toFixed(2)}`);
          }
      expect(weak).toEqual([]);
    });

  it("can be read on the black of the notch", () => {
    for (const [name, all] of looks.filter(([n]) => n.startsWith("dark"))) {
      const on = (c: string) => contrast(value(all, c), value(screen, "screen"));
      expect(["fg", "fg-muted", "danger", "accent"].filter((c) => on(c) < 4.5), name).toEqual([]);
      expect(["edge", "signal", "signal-line"].filter((c) => on(c) < 3), name).toEqual([]);
      expect(["ok", "warn", "danger"].filter((c) => contrast(value(all, c), value(all, "bg-active")) < 3), name + ", the bars").toEqual([]);
    }
    expect(contrast(value(dark, "fg-muted"), value(screen, "screen"))).toBeCloseTo(8.85, 1);
  });

  it("are what the design has measured", () => {
    // Two pairs from its tables: the formula, and that the right blocks are read.
    expect(contrast(value(dark, "fg"), value(dark, "bg-active"))).toBeCloseTo(9.23, 1);
    expect(contrast(value(light, "ok"), value(light, "bg-active"))).toBeCloseTo(4.86, 1);
  });

  it("have the same names in the light and in the dark, and before", () => {
    const same = ["shadow", "veil"];
    const colours = Object.keys(dark).filter((n) => !["paper", "radius", "tab-h", "font-ui", "font-mono"].includes(n));
    expect(colours.filter((n) => !(n in block('[data-theme="light"]')))).toEqual([]);
    const before = block(':root[data-colours="before"], :root[data-colours="before"] [data-theme="dark"]');
    expect(colours.filter((n) => !(n in before) && !["fill-fg", "danger-fill", "danger-hover", ...same].includes(n))).toEqual([]);
  });
});

it("a dark terminal in a light window has every colour of the dark", () => {
  // Rules for :root alone would leave it those of the light window, or the dark ones without the choice.
  const names = blocks.map((b) => b.name).filter((n) => /data-(contrast|colours)/.test(n) && !n.includes('[data-theme="light"]'));
  expect(names.length).toBe(2);
  expect(names.filter((n) => !/^(\S+), \1 \[data-theme="dark"\]$/.test(n))).toEqual([]);
});

describe("every other file", () => {
  // A PDF is made for paper.
  const sheets = files(".css").filter((f) => f !== TOKENS);
  const scripts = files(".ts").filter((f) => !f.endsWith(".test.ts") && !/^src\/smoke/.test(f) && f !== "src/viewer/pdf.ts" && f !== "src/viewer/hues.ts");
  const all = [...sheets, ...scripts];
  const lines = (which: string[], wrong: (line: string) => boolean) =>
    which.flatMap((f) => (f.endsWith(".css") ? read(f) : readFileSync(f, "utf8").replace(/^\s*(\/\/|\*|\/\*).*$/gm, "")).split("\n").filter(wrong).map((l) => f + ": " + l.trim().slice(0, 120)));

  it("has no colour of its own", () => {
    expect(all.length).toBeGreaterThan(60);
    const named = /(?:color|background|border|outline|fill|stroke|shadow)[\w-]*["']?\s*:\s*["']?[^;,"']*\b(?:white|black|red|green|blue|gr[ae]y|yellow|orange)\b/i;
    expect(lines(sheets, (l) => /#[0-9a-f]{3,8}\b|\b(?:rgba?|hsla?|oklch)\(/i.test(l) || named.test(l))).toEqual([]);
    expect(lines(scripts, (l) => /["'`:\s]#(?:[0-9a-f]{3}|[0-9a-f]{6})\b(?!\w)|\b(?:rgba?|hsla?)\(\s*\d/i.test(l))).toEqual([]);
  });

  it("names only colours that exist", () => {
    // A name that nobody has set shows nothing, without a word: a missing one stood in two places.
    const own = new Set([...Object.keys(dark), ...Object.keys(screen), ...sheets.flatMap((f) => [...read(f).matchAll(/--([\w-]+):/g)].map((m) => m[1]))]);
    const byScript = ["depth", "level"];
    const used = all.flatMap((f) => [...(f.endsWith(".css") ? read(f) : readFileSync(f, "utf8")).matchAll(/var\(--([\w-]+)\)/g)].map((m) => [f, m[1]]));
    expect(used.filter(([, n]) => !own.has(n) && !byScript.includes(n))).toEqual([]);
  });

  it("writes nothing smaller than 12 px", () => {
    const small = (l: string): boolean => {
      for (const m of l.matchAll(/font(?:-size)?:\s*([^;}]+)/g)) {
        if (/^max\(12px,/.test(m[1])) continue;
        const [, n, unit] = /(?:^|\s)([\d.]+)(px|em|rem|%)/.exec(m[1]) ?? [];
        // One rem is 10 px, see base.css. Text in the viewer is measured against 15 px.
        if (n && Number(n) * { px: 1, rem: 10, em: 15, "%": 0.15 }[unit as "px"] < 11.99) return true;
      }
      return /font-?size["']?\s*[:,]\s*(?:String\()?["']?(?:\d|1[01])(?!\d|\.?\d*r?em)/i.test(l);
    };
    expect([small(".a { font-size: 11px; }"), small(".a { font: 10px/1.4 x; }"), small("fontSize: 11,"), small('fontSize: "11.5px"'), small('"font-size", String(11 * unit)'), small("font-size: 0.7em;"), small("font-size: 1.1rem;")]).toEqual([true, true, true, true, true, true, true]);
    expect([small(".a { font: 600 22px x; }"), small("fontSize: 12,"), small('fontSize: "13px"'), small("font-size: 2em;"), small("font: inherit;"), small("font: 1.2rem x;")]).toEqual([false, false, false, false, false, false]);
    expect(read("src/styles/base.css")).toMatch(/:root \{[^}]*font-size: 10px;/);
    expect(lines(all, small).filter((l) => !/^src\/(styles\/base|notch\/notch)\.css: (:root \{ )?font-size: 10px;/.test(l))).toEqual([]);
  });

  it("lets one rule say whether anything moves", () => {
    // ui/motion.ts asks the system and the person; a sheet that asks by itself knows only half of it.
    expect(all.filter((f) => f !== "src/ui/motion.ts" && /prefers-reduced-motion/.test(readFileSync(f, "utf8")))).toEqual([]);
    expect(lines(sheets, (l) => /animation:.*infinite|transition:/.test(l) && !/none !important/.test(l))).toEqual([]);
    expect(scripts.filter((f) => /\.animate\b/.test(readFileSync(f, "utf8")) && !/\bcalm\(/.test(readFileSync(f, "utf8")))).toEqual([]);
  });

  it("gives every kind of word in the editor one of the colours of code", () => {
    const theirs = defaultHighlightStyle.specs.flatMap((s) => ("color" in s ? [String(s.color)] : []));
    expect(theirs.filter((c) => !(c in HUES))).toEqual([]);
    expect(Object.values(HUES).filter((n) => !(n.slice(2) in dark))).toEqual([]);
  });
});
