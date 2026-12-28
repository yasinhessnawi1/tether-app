import { readFileSync, readdirSync } from "node:fs";
import { expect, it } from "vitest";

/** One rem is 10 px at the usual size (base.css), and grows with the text. These are still in px: who changes one takes it off the list. */
const LATER = ["agents", "devices", "docs", "drive", "files", "idea", "mind", "own", "persona", "prs", "setting", "shelf", "talk"];

/** Lines, rings and corners are as thin on large text. */
const LINES = /^(?:border(?:-(?:top|right|bottom|left|radius|width|image|(?:top|bottom)-(?:left|right)-radius))*|outline(?:-offset|-width)?|box-shadow|text-(?:decoration(?:-thickness)?|underline-offset)|stroke-width|column-rule)$/;
/** A line that is drawn as a box, or the gap beside one. */
const THIN = 4;
/** What is measured by the window or the system, and not by the text. */
const KEPT = [
  "tokens.css --radius: 6px",
  "base.css font-size: 10px", // this says what a rem is
  "base.css --text: 13px", // look/index.ts sets it
  "base.css width: 10px", // the scrollbars
  "base.css height: 10px",
  "terminal.css padding: 6px 0 2px 10px", // room.ts counts the columns beside it
  "notch.css font-size: 10px",
  "notch.css width: 10px", // the scrollbar
];

/** The sizes in px that should be rem. The distance to the edge of the window may be px: calc(100vw - 8px).
    And --text is px: it is the size of terminal and files, which has steps of its own. */
function wrong(css: string, file: string): string[] {
  const bare = css.replace(/\/\*[\s\S]*?\*\//g, "").replace(/url\([^)]*\)/g, "");
  return [...bare.matchAll(/([\w-]+)\s*:\s*([^;{}]+)(?=[;}])/g)].flatMap(([, name, value]) => {
    const sizes = [...value.replace(/calc\(100d?v[wh] - [\d.]+px\)|max\(12px, var\(--text\) [-+] \dpx\)/g, "").matchAll(/(-?[\d.]+)px/g)].map((m) => Math.abs(Number(m[1])));
    const line = `${file} ${name}: ${value.trim()}`;
    // A shadow that something floats on is no ring, and stands in tokens.css.
    return LINES.test(name) || name === "--shadow" || sizes.every((n) => n <= THIN) || KEPT.includes(line) ? [] : [line];
  });
}

const sheets = readdirSync("src", { recursive: true }).map((f) => "src/" + f.replace(/\\/g, "/")).filter((f) => f.endsWith(".css"));
const nameOf = (f: string) => f.split("/").pop()!;

it("knows a size from a line", () => {
  const of = (css: string) => wrong(css, "x.css").length;
  expect(["a { padding: 8px; }", "a { font: 13px/1.4 x }", "a { margin: 0 -6px; }", "a { grid-template-columns: 1fr 90px; }", "a { width: calc(100% - 20px); }", "a { --row: 26px; }"].map(of)).toEqual([1, 1, 1, 1, 1, 1]);
  expect(["a { border: 1px solid x; }", "a { border-top-left-radius: 10px; }", "a { box-shadow: inset 3px 0 0 x; }", "a { width: 3px; }", "a { max-height: calc(100vh - 8px); }", "a { padding: 0.8rem; }", "/* 20px */ a { top: 0; }"].map(of)).toEqual([0, 0, 0, 0, 0, 0, 0]);
});

it("every sheet has its sizes in rem, or is still on the list", () => {
  const found = sheets.filter((f) => wrong(readFileSync(f, "utf8"), nameOf(f)).length).map((f) => nameOf(f).replace(".css", ""));
  expect(sheets.filter((f) => !LATER.includes(nameOf(f).replace(".css", ""))).flatMap((f) => wrong(readFileSync(f, "utf8"), nameOf(f)))).toEqual([]);
  // One that has none left does not stay on it.
  expect(LATER.filter((n) => !found.includes(n))).toEqual([]);
});
