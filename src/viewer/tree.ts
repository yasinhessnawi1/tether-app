// What the JSON tree shows. No imports beside other pure files, so it can be tested without a DOM.
import { stripBom } from "./pure";

/** A number that JavaScript would change, kept as the file writes it. */
export class Exact {
  constructor(readonly text: string) {}
}

export type Parsed = { value: unknown } | { error: string };

/** Only a file with a long number, or one with an exponent, is worth the slower reading. */
const LONG_NUMBER = /\d{16}|\d[eE]/;

function read(text: string): unknown {
  if (!LONG_NUMBER.test(text)) return JSON.parse(text);
  // A web view without `source` gives the number as JavaScript has it.
  return JSON.parse(text, ((_key: string, v: unknown, ctx?: { source?: string }) =>
    typeof v === "number" && ctx?.source && String(v) !== ctx.source ? new Exact(ctx.source) : v) as (k: string, v: unknown) => unknown);
}

/** `truncated`: only the beginning of the file is here. */
export function parseTree(raw: string, ext: string, truncated: boolean): Parsed {
  const text = stripBom(raw);
  if (ext === "jsonl" || ext === "ndjson") {
    const lines = text.split("\n");
    // The last line of a part is most likely broken off.
    if (truncated) lines.pop();
    const value: unknown[] = [];
    for (const l of lines) {
      if (!l.trim()) continue;
      try {
        value.push(read(l));
      } catch {
        value.push(l);
      }
    }
    return { value };
  }
  try {
    return { value: read(text) };
  } catch (e) {
    return { error: e instanceof Error ? e.message : String(e) };
  }
}

/** Does it open in the tree? */
export function isBranch(v: unknown): v is object {
  return typeof v === "object" && v !== null && !(v instanceof Exact);
}

/** How many entries a list or an object has. */
export function countOf(v: object): number {
  return Array.isArray(v) ? v.length : Object.keys(v).length;
}

/** `{3}` or `[120]` for what opens, else the value as JSON writes it. */
export function summary(v: unknown): string {
  if (v instanceof Exact) return v.text;
  if (!isBranch(v)) return JSON.stringify(v) ?? String(v);
  return Array.isArray(v) ? "[" + v.length + "]" : "{" + countOf(v) + "}";
}

/** Some of the entries, with their keys. */
export function entries(v: object, from: number, count: number): [string, unknown][] {
  if (Array.isArray(v)) return v.slice(from, from + count).map((x, i) => [String(from + i), x]);
  return Object.keys(v)
    .slice(from, from + count)
    .map((k) => [k, (v as Record<string, unknown>)[k]]);
}
