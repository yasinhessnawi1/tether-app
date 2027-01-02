// Claude's own lines around its prompt, cut out of the terminal's screen: a note above the box, and what stands
// below it. Nothing here knows what a line means, so that a new one is never hidden. No page in here.
import type { IBuffer, IBufferCell } from "@xterm/xterm";
import { visible } from "../unseen";

/** A part of a line that looks the same. Colours are what CSS takes; "" is the usual one. */
export interface Span { text: string; fg: string; bg: string; bold: boolean; dim: boolean; italic: boolean; under: boolean }
export type Line = Span[];
export interface Choice { digit: number; says: string }
export interface Strip {
  above: Line[];
  below: Line[];
  /** All of the text below, also what `below` leaves out. */
  foot: string;
  /** The digits that the note takes. */
  choices: Choice[];
  /** The note as it stood there, to see whether it is still the same. */
  as: string;
}

export const textOf = (l: Line): string => l.map((s) => s.text).join("");
/** Longer than a note is something else. */
const MOST = 14;

/** From one edge to the other; a name can stand in it. */
const isRule = (s: string): boolean => /^─{8}.*─$/.test(s.trimEnd()) && (s.match(/─/g) ?? []).length >= 20;
/** Where what was said ends. Its further lines stand further in, and a note begins at the edge. */
const SAID = /^\s?[●❯⏺∷✻✽✶✳✢·*∗⎿╭╰│▐▝▘█▛▜>]/;
const TIP = /^\s*⎿\s+Tip:/;
/** What happened while the person was away. The page has it among what was said. */
const RECAP = /^\s?※ recap:/;
/**
 * The first line of the list of agents, which the page has under its own box: the main conversation, chosen or not.
 * Workflows without an agent beside them have no such line: theirs are known by how far they are.
 */
const LIST = /^\s*(?:[❯>]\s+)?[●◯○⏺]\s+(?:main\b|\S.*\s[▰▱]{5,}\s)/;

/** A line that is nothing but choices, such as "1: Look   0: Dismiss". */
export function choicesOf(s: string): Choice[] {
  const parts = s.trim().split(/\s{2,}(?=\d: \S)/);
  const all = parts.map((p) => /^(\d): (\S.*)$/.exec(p)).filter((m) => m !== null).map((m) => ({ digit: Number(m[1]), says: m[2] }));
  return all.length === parts.length && new Set(all.map((c) => c.digit)).size === all.length ? all : [];
}

/** What the page has in a place of its own, or what only the terminal's keys can do. */
const KNOWN = [
  /^\S+\s+(manual|plan|auto|accept edits|bypass permissions|default) mode( on)?$/i, /^\S+\s+(accept edits|bypass permissions) on$/i,
  /^\d+ (background tasks?|shells?|agents?|local agents?|monitors?|bashes)$/i, /^[←→↑↓] (for|to)\b/, /^[←→↑↓] to…$/, /^enter to view/i, /^[↑↓]\/[↑↓] to select$/, /^(x|esc) to stop$/, /^\/tasks to see subagents$/, /^…$/, /^shift\+tab/i, /^esc to interrupt$/i, /^\? for shortcuts$/, /^(ctrl\+\S+ )+to /i,
];
const known = (s: string): boolean => KNOWN.some((k) => k.test(s.replace(/\s*\((shift\+tab|ctrl\+\S+|esc)[^)]*\)$/i, "").trim()));
const EFFORT = /(^|\s{2,})\S \S+ · \/effort\s*$/;

/** Takes the end of a line away. */
function shorter(l: Line, to: number): Line {
  const out: Line = [];
  let at = 0;
  for (const s of l) {
    if (at >= to) break;
    out.push({ ...s, text: s.text.slice(0, to - at) });
    at += s.text.length;
  }
  return out;
}

/** Null: nobody can say for sure where Claude's box is. */
export function cut(lines: Line[]): Strip | null {
  const text = lines.map(textOf);
  const rules = text.flatMap((t, i) => (isRule(t) ? [i] : []));
  const [from, to] = rules.slice(-2);
  if (to === undefined || to - from < 2 || !/^[❯>!]/.test(text[from + 1])) return null;

  // A question in a frame, which Claude puts right above its box.
  let end = from;
  if (/^╰/.test(text[from - 1] ?? "")) {
    let top = from - 1;
    while (top >= 0 && !/^╭/.test(text[top])) top--;
    if (top >= 0 && from - top <= MOST && text.slice(top + 1, from).every((t) => /^[│╰]/.test(t))) end = top;
  }
  const frame = lines.slice(end, from);
  let above: Line[] = [];
  let as: string[] = [];
  let last = end - 1;
  while (last >= 0 && !SAID.test(text[last]) && !TIP.test(text[last]) && !RECAP.test(text[last])) last--;
  // Without it the note may have begun further up.
  if (last >= 0) {
    if (TIP.test(text[last])) above.push(lines[last]);
    const start = text.findIndex((t, i) => i > last && i < end && /^\S/.test(t));
    if (start >= 0 && end - start <= MOST) {
      const note = lines.slice(start, end).filter((l) => textOf(l).trim() && !EFFORT.test(textOf(l)));
      as = note.map(textOf);
      above = above.concat(note);
    }
  }
  const choices = as.flatMap(choicesOf);
  // The same digit twice: nobody knows what it does.
  const sure = new Set(choices.map((c) => c.digit)).size === choices.length;

  above = above.concat(frame);
  as = as.concat(frame.map(textOf));

  const below: Line[] = [];
  let foot = "";
  for (let i = to + 1; i < lines.length; i++) {
    if (LIST.test(text[i])) break;
    foot += text[i] + "\n";
    const l = shorter(lines[i], text[i].replace(EFFORT, "").trimEnd().length);
    const parts = textOf(l).trim().split(" · ");
    if (!textOf(l).trim() || parts.every(known)) continue;
    below.push(parts.some(known) ? [{ ...PLAIN, text: "  " + parts.filter((p) => !known(p)).join(" · ") }] : l);
  }
  return { above, below, foot, choices: sure ? choices : [], as: as.join("\n") };
}

const PLAIN: Span = { text: "", fg: "", bg: "", bold: false, dim: false, italic: false, under: false };
const HUES = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];

type Rgb = [number, number, number];
/** The colours behind the first sixteen are the same for all. */
function numbered(n: number): Rgb {
  if (n >= 232) return [8 + (n - 232) * 10, 8 + (n - 232) * 10, 8 + (n - 232) * 10];
  const step = (v: number) => (v ? 55 + v * 40 : 0);
  return [step(Math.floor((n - 16) / 36)), step(Math.floor((n - 16) / 6) % 6), step((n - 16) % 6)];
}
export function rgbOf(css: string): Rgb | null {
  const m = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(css.trim());
  return m && [parseInt(m[1], 16), parseInt(m[2], 16), parseInt(m[3], 16)];
}
const light = (c: Rgb): number => {
  const [r, g, b] = c.map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
/** Claude picks some colours for a dark ground. One that cannot be read on this one gives way to the usual. */
function readable(c: Rgb, ground: Rgb | null): boolean {
  if (!ground) return false;
  const [a, b] = [light(c), light(ground)].sort((x, y) => y - x);
  return (a + 0.05) / (b + 0.05) >= 3;
}
const css = (c: Rgb): string => `rgb(${c.join(", ")})`;

function look(c: IBufferCell, ground: Rgb | null): Omit<Span, "text"> {
  const of = (rgb: boolean, palette: boolean, n: number): Rgb | string | null =>
    rgb ? [(n >> 16) & 255, (n >> 8) & 255, n & 255] : palette ? (n < 16 ? `var(--t-${n > 7 ? "bright-" : ""}${HUES[n % 8]})` : numbered(n)) : null;
  const fg = of(c.isFgRGB(), c.isFgPalette(), c.getFgColor());
  // Its grounds are left out but for one that was turned round, which marks something.
  const turned = !!c.isInverse();
  return {
    fg: turned || !fg ? "" : typeof fg === "string" ? fg : readable(fg, ground) ? css(fg) : "",
    bg: turned ? "turned" : "", bold: !!c.isBold(), dim: !!c.isDim(), italic: !!c.isItalic(), under: !!c.isUnderline(),
  };
}

/** The rows of the screen as they are now, wherever the person has scrolled to. `ground`: its background. */
export function screenOf(buf: IBuffer, rows: number, ground: string): Line[] {
  const g = rgbOf(ground);
  const out: Line[] = [];
  let cell: IBufferCell | undefined;
  for (let y = buf.baseY; y < buf.baseY + rows; y++) {
    const row = buf.getLine(y);
    const line: Line = [];
    let was = "";
    const end = row?.translateToString(true).length ?? 0;
    for (let x = 0; row && x < row.length; x++) {
      cell = row.getCell(x, cell);
      if (!cell || !cell.getWidth()) continue;
      if (x >= end && !cell.getChars()) continue;
      const is = look(cell, g);
      const key = JSON.stringify(is);
      const text = cell.isInvisible() ? " " : cell.getChars() || " ";
      if (key === was) line[line.length - 1].text += text;
      else line.push({ text, ...is });
      was = key;
    }
    // Spaces at the end say nothing.
    while (line.length && !line[line.length - 1].text.trim()) line.pop();
    if (line.length) line[line.length - 1].text = line[line.length - 1].text.trimEnd();
    out.push(line.map((s) => ({ ...s, text: visible(s.text) })));
  }
  return out;
}
