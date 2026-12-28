// The settings of another device, as it says them itself. It may be older or newer: only what it sends is shown.
import type { SettingOf } from "../api";
import { PARTS } from "./pure";

/** The parts that have something, in the order of the window; one that only a newer Tether knows goes last. */
export function partsOf(all: readonly SettingOf[]): [id: string, name: string][] {
  const there = new Set(all.map((s) => s.part));
  const known = (Object.entries(PARTS) as [string, string][]).filter(([id]) => there.has(id));
  return [...known, ...[...there].filter((id) => !Object.hasOwn(PARTS, id)).map((id): [string, string] => [id, id])];
}

/** A tick for on and off, buttons beside each other for a few short ones, a list for more. */
export function controlOf(s: SettingOf): "text" | "tick" | "pick" | "list" {
  if (!s.to.length) return "text";
  const words = s.to.map(([w]) => w);
  if (words.length === 2 && words.includes("on") && words.includes("off")) return "tick";
  return words.length <= 5 && s.to.reduce((n, [, text]) => n + text.length, 0) <= 40 ? "pick" : "list";
}

/** What stands under the name. */
export function hintOf(s: SettingOf): string {
  if (!s.to.length) return s.where && (s.where.startsWith("on that device") ? "Only changed on that device itself." : `Only shown here. Where it is done, on that device: ${s.where}.`);
  const said = s.to.find(([w]) => w === s.value)?.[1];
  return said === s.now ? "" : `Now: ${s.now}`;
}

/** Whether the same controls can stay and only show something else. */
export const shapeOf = (all: readonly SettingOf[]): string => JSON.stringify(all.map((s) => [s.word, s.name, s.part, s.to, s.where]));
