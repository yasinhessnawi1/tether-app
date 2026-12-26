import type { NewsCard } from "../api";
import { basename } from "../dom";

/** A card and the machine it lies on. */
export interface Item extends NewsCard { machine: string }

export const keyOf = (c: Item): string => c.machine + "|" + c.uid + "|" + c.at;
export const projectOf = (c: Pick<Item, "project">): string => basename(c.project) || c.project;
export const waiting = (all: readonly Item[]): number => all.filter((c) => !c.seen && !c.done).length;

export type By = "" | "session" | "project";
export interface Pile { title: string; cards: Item[] }

/** The cards as they are shown, newest first: those that are there, and those that were put away. `project`: only of this one. */
export function piles(all: readonly Item[], by: By, project: string): { now: Pile[]; earlier: Item[] } {
  const fits = all.filter((c) => !project || projectOf(c) === project).sort((a, b) => b.at - a.at || b.uid - a.uid);
  const now = new Map<string, Pile>();
  for (const c of fits) {
    if (c.done) continue;
    // Two sessions may have one title.
    const key = by === "session" ? c.machine + "|" + (c.by.session ?? c.by.pid) : by === "project" ? projectOf(c) : "";
    const pile = now.get(key) ?? { title: by === "session" ? c.by.title : by === "project" ? projectOf(c) : "", cards: [] };
    pile.cards.push(c);
    now.set(key, pile);
  }
  return { now: [...now.values()], earlier: fits.filter((c) => c.done) };
}

export const projects = (all: readonly Item[]): string[] => [...new Set(all.map(projectOf))].sort((a, b) => a.localeCompare(b));

/** Whether a link leads to the web. Everything else is the path of a file. */
export const isWeb = (link: string): boolean => /^https?:\/\//i.test(link);

export const KINDS = { finished: ["done", "Finished"], result: ["page", "Result"], milestone: ["ready", "Milestone"], trouble: ["error", "Trouble"] } as const;
