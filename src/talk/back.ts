// Going back to an earlier message: what Tether says of it, read with care, and in words.
import { visible } from "../notch/pure";
import type { Row } from "./pure";

export type BackAct = { do: "look"; to: string } | { do: "go"; to: string; mark: string | null; talk: boolean } | { do: "last" } | { do: "undo"; id: string };
export interface Change { path: string; how: "changed" | "deleted" | "back" }
export interface Left { path: string; why: string }
/** `mark` stands for all of it as it was looked at. */
export interface Look { files: Change[]; inserted: number; deleted: number; mark: string }
export interface Went { done: Change[]; left: Left[]; undo: string | null; why: string | null; talk: boolean; talkWhy: string | null }
/** The talk ends here since the person went back, until they say something new. */
export interface Cut { /** the message that it went back to */ said: string; went: Went; undone: boolean; /** the messages of the person that the page had */ knew: string[] }
export interface Last { undo: string; at: number; files: string[] }

type Loose = Record<string, unknown> | null | undefined;
const text = (v: unknown): string | null => (typeof v === "string" && v ? v : null);
const all = <T>(v: unknown, one: (o: Loose) => T | null): T[] | null => {
  if (!Array.isArray(v)) return null;
  const out = v.map((o) => one(o as Loose));
  return out.includes(null) ? null : (out as T[]);
};
const change = (o: Loose): Change | null => (text(o?.path) && ["changed", "deleted", "back"].includes(o?.how as string) ? { path: o!.path as string, how: o!.how as Change["how"] } : null);

/** Nothing is left out: what cannot be read whole is no look, and nobody can say yes to it. */
export function lookOf(v: unknown): Look | { why: string } {
  const o = v as Loose;
  const files = all(o?.files, change);
  if (files && text(o?.mark)) return { files, inserted: Number(o!.inserted) || 0, deleted: Number(o!.deleted) || 0, mark: o!.mark as string };
  return { why: text(o?.why) ?? "Tether could not read what would change. Go back in the terminal." };
}

export function wentOf(v: unknown): Went | null {
  const o = v as Loose;
  const done = all(o?.done, change);
  const left = all(o?.left, (l) => (text(l?.path) ? { path: l!.path as string, why: text(l!.why) ?? "" } : null));
  return done && left ? { done, left, undo: text(o!.undo), why: text(o!.why), talk: o!.talk === true, talkWhy: text(o!.talkWhy) } : null;
}

export function lastOf(v: unknown): Last | null {
  const o = v as Loose;
  const files = all(o?.files, (f) => text(f));
  return files?.length && text(o?.undo) ? { undo: o!.undo as string, at: Number(o!.at) || 0, files } : null;
}

/** The person has said something new since, so the talk goes on. */
export const goesOn = (cut: Cut, rows: readonly Row[]): boolean => {
  const last = [...rows].reverse().find((r) => r.kind === "person");
  return !!last && !cut.knew.includes(last.id);
};

export const files = (n: number): string => (n === 1 ? "1 file" : n + " files");

/** What will happen to a file, and what has happened. */
export const HOW: Record<Change["how"], [string, string]> = {
  changed: ["goes back to how it was", "is as it was"],
  deleted: ["is deleted: it was not there then", "is deleted"],
  back: ["comes back: it is not there now", "is there again"],
};

/** The messages of the person that Claude can go back to, the last one first. */
export const placesOf = (rows: readonly Row[]): Row[] => rows.filter(isPlace).reverse();
export const isPlace = (r: Row): boolean => r.kind === "person" && /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i.test(r.id);

/** Its first line that says something. */
export const firstLine = (r: Row): string => visible((r.text ?? "").split("\n").find((l) => l.trim())?.trim().slice(0, 200) ?? "") || (r.pictures ? "A picture" : "A message");
