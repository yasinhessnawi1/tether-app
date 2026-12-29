// What was changed, worked out without a page: from git, or from what Claude says it has edited. And the
// person's own words on lines of it, as one message.
import { visible } from "../unseen";
import { blocks, changed, patchOf, type Row } from "./pure";

export type From = "turn" | "session" | "git";
export interface Part { /** its first line before the change, and after it */ old: number; new: number; lines: string[] }
export interface File { path: string; how: "changed" | "new" | "deleted" | "conflict"; plus: number; minus: number; parts: Part[]; /** why there are no lines, or not all of them */ why: string }
export interface Changes { git: boolean; files: File[]; /** so many files are not named */ more: number }

type Loose = Record<string, unknown>;
const obj = (v: unknown): Loose => (v && typeof v === "object" && !Array.isArray(v) ? (v as Loose) : {});
const all = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const num = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) && v > 0 ? Math.floor(v) : 0);
const str = (v: unknown): string => (typeof v === "string" ? v : "");
const HOWS = ["changed", "new", "deleted", "conflict"] as const;

/** What git says. Null: it cannot be read, and that is not the same as no change. */
export function gitOf(v: unknown): Changes | null {
  const o = obj(v);
  if (o.git === false) return { git: false, files: [], more: 0 };
  if (o.git !== true || !Array.isArray(o.files)) return null;
  const files = o.files.map(obj).filter((f) => str(f.path)).map((f): File => ({
    path: str(f.path),
    how: HOWS.find((h) => h === f.how) ?? "changed",
    plus: num(f.plus),
    minus: num(f.minus),
    parts: all(f.parts).map(obj).map((p) => ({ old: num(p.old), new: num(p.new), lines: all(p.lines).filter((l): l is string => typeof l === "string") })),
    why: str(f.why),
  }));
  return { git: true, files, more: num(o.more) };
}

/** What Claude's own edits have changed, each after the other. `cwd`: a path in it is said from there. */
export function editsOf(rows: readonly Row[], turn: boolean, cwd: string | null): File[] {
  const from = turn ? rows.map((r) => r.kind).lastIndexOf("person") + 1 : 0;
  const out = new Map<string, File>();
  const top = cwd ? cwd.replace(/\/+$/, "") + "/" : "";
  for (const b of blocks(rows.slice(from))) {
    if (b.kind !== "work") continue;
    for (const s of b.steps) {
      const c = changed(s);
      if (!c?.file) continue;
      const path = top && c.file.startsWith(top) ? c.file.slice(top.length) : c.file;
      const f = out.get(path) ?? { path, how: "changed", plus: 0, minus: 0, parts: [], why: "" };
      const raw = all(s.result?.more?.structuredPatch).map(obj);
      const parts: Part[] = patchOf(s.result).map((p, i) => ({ old: num(raw[i]?.oldStart), new: p.from, lines: p.lines }));
      const content = str(s.row.more?.content);
      if (!parts.length && content) {
        if (!out.has(path)) f.how = "new";
        parts.push({ old: 0, new: 1, lines: content.replace(/\n$/, "").split("\n").map((l) => "+" + l) });
      }
      if (s.result?.more?.patchCut === true || s.row.whole) f.why = "Not all of it is here. The file has it.";
      else if (!parts.length && !f.parts.length) f.why = "Claude does not say which lines.";
      f.parts.push(...parts);
      f.plus += c.plus;
      f.minus += c.minus;
      out.set(path, f);
    }
  }
  return [...out.values()];
}

/** The same as long as nothing in the file is another. */
export const markOf = (f: File): string => JSON.stringify([f.how, f.plus, f.minus, f.why, f.parts]);

export interface Line { text: string; sign: "+" | "-" | " " | "\\"; /** its number, before the change for one that is gone */ at: number }

export function linesOf(p: Part): Line[] {
  let [before, after] = [p.old, p.new];
  return p.lines.map((l) => {
    const sign = l[0] === "+" || l[0] === "-" || l[0] === "\\" ? l[0] : " ";
    const at = sign === "\\" ? 0 : sign === "-" ? before : after;
    if (sign === "-" || sign === " ") before++;
    if (sign === "+" || sign === " ") after++;
    return { text: l.slice(1), sign, at };
  });
}

export interface Note { path: string; at: number; sign: Line["sign"]; line: string; text: string }

/** A line has one comment. Empty words take it away. */
export function noted(notes: readonly Note[], n: Note): Note[] {
  const rest = notes.filter((o) => !sameLine(o, n));
  return n.text.trim() ? [...rest, { ...n, text: n.text.trim() }] : rest;
}
export const sameLine = (a: Omit<Note, "text">, b: Omit<Note, "text">): boolean => a.path === b.path && a.at === b.at && a.sign === b.sign && a.line === b.line;

/** All of them as one message, by file and line. The line itself goes along: the numbers may have moved until it is read. */
export function asMessage(notes: readonly Note[]): string {
  const one = (n: Note): string => {
    const line = visible(n.line.trim());
    const where = `${visible(n.path)}:${n.at}${n.sign === "-" ? " (a line that is gone, by its old number)" : ""}`;
    return where + "\n" + (line ? "> " + (line.length > 200 ? line.slice(0, 200) + "…" : line) + "\n" : "") + n.text;
  };
  const sorted = [...notes].sort((a, b) => a.path.localeCompare(b.path) || a.at - b.at);
  return (notes.length === 1 ? "A comment on a change:" : "Comments on the changes:") + "\n\n" + sorted.map(one).join("\n\n");
}
