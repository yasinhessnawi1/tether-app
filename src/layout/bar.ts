// What the top bar says, and what a session may press in it. No page in here, so that it can be tested as a table.
import type { Tier } from "../drive/pure";
import { awayHost } from "../remote/pure";
import type { Sign } from "../ui/icons";
import { wordOf } from "../ui/signs";

/** What stands at the top. A new control gets a line here first. */
export const LEVELS = {
  sidebar: "free",
  /** It lists every session of every account. */
  go: "never",
  panel: "free",
  /** What can be changed in there has levels of its own. */
  settings: "free",
  room: "free",
  back: "ask",
  "needs-you": "ask",
  finished: "ask",
  remote: "each",
  /** Who has the address can find the session on claude.ai. */
  "remote-copy": "never",
  /** It puts a path on the clipboard of the person. */
  folder: "each",
} as const satisfies Record<string, Tier>;
export type Control = keyof typeof LEVELS;

/** The two fixed places. The persona has a name of its own, which stays on its tab. */
export const PLACES = { persona: "All projects", agents: "Agents" } as const;

const hostOf = (url: string): string => {
  try {
    return new URL(url).host.replace(/\.$/, "");
  } catch {
    return "";
  }
};
const bare = (host: string) => host.replace(/^www\./, "");

/**
 * Where a web page is, by its address and never by what it calls itself. `opened`: the address its tab was opened
 * for. `more`: that it is not there any more.
 */
export function pageSays(p: { url: string; site?: string }, opened: string): { host: string; more: string } {
  const host = hostOf(p.url);
  if (!host) return { host: "", more: "no address" };
  if (!p.site) return { host, more: awayHost(p.url) ? "outside claude.ai" : "" };
  const first = hostOf(opened);
  return { host, more: first && bare(first) !== bare(host) ? "opened as " + first : "" };
}

/** The state in words. Beside the title there is always one, also where the list has only the time. */
export function stateWord(sign: Sign, said: { since: number; beside?: boolean; now?: number }): string {
  return wordOf(sign, said) || (sign === "ready" ? "ready" : "");
}

/** The one after `at`, round and round; the first when `at` is none of them. */
export function nextOf<T>(all: readonly T[], at: T | null): T | null {
  return all.length ? all[(at === null ? 0 : all.indexOf(at) + 1) % all.length] : null;
}

/** What is in front, as "Needs you" may know it: by its terminal, or by a key of its own. */
export interface Here { pty: string | null; key: string | null }
export const isHere = (w: { key: string; tab: string | null }, here: Here): boolean => (w.tab !== null && w.tab === here.pty) || w.key === here.key;

/** The oldest first. What rests comes after all that stands still, and one of which nobody knows the time has only just come. */
export function byAge<T extends { at: number; kind: string }>(all: readonly T[]): T[] {
  const rank = (w: T) => [Number(w.kind === "written"), w.at || Infinity];
  return [...all].sort((a, b) => {
    const [[r, t], [s, u]] = [rank(a), rank(b)];
    return r - s || (t === u ? 0 : t - u);
  });
}

/** Who comes next. `went`: where the last press led, for one that did not come to the front. */
export function nextNeed<T extends { key: string; tab: string | null }>(all: readonly T[], here: Here, went: string | null): T | null {
  return nextOf(all, all.find((w) => isHere(w, here)) ?? all.find((w) => w.key === went) ?? null);
}

export const needText = (n: number): string => n + (n === 1 ? " needs you" : " need you");
/** `finished` of them have stopped; the others rang, or have news. */
export const newsText = (n: number, finished: number): string => n + (n === finished ? " finished" : " new");
