// The words of tabs that are gone: what was written and not sent, until its session is opened again.
import type { Waiting, Written } from "./queue";

/** Whose words they are. Without a session nothing was said yet, and they belong to the folder. */
export interface Who { machine: string; session: string | null; folder: string }
export interface Left extends Who {
  at: number;
  draft: string;
  aside: string | null;
  waiting: { text: string; foreign?: boolean }[];
  pasted: Record<string, string>;
  /** So many pictures were with them. They are not kept. */
  pictures: number;
}

const MOST = 50;
const DAYS_MS = 30 * 24 * 3600 * 1000;
/** All texts together. The newest one stays whatever its size. */
const MOST_LETTERS = 1_000_000;

const same = (a: Who, b: Who): boolean => a.machine === b.machine && (a.session || b.session ? a.session === b.session : a.folder === b.folder);
export const whoIs = (w: Who): string => JSON.stringify([w.machine, w.session ?? "", w.session ? "" : w.folder]);

function bounded(all: readonly Left[], now: number): Left[] {
  let letters = 0;
  return [...all]
    .filter((l) => now - l.at < DAYS_MS)
    .sort((a, b) => b.at - a.at)
    .slice(0, MOST)
    .filter((l, i) => (letters += JSON.stringify(l).length) <= MOST_LETTERS || i === 0);
}

/** From the file. What is broken in it is left out. */
export function leftOf(raw: unknown, now: number): Left[] {
  const text = (v: unknown): v is string => typeof v === "string";
  const all = Array.isArray(raw) ? raw : [];
  return bounded(all.filter((l): l is Left =>
    !!l && text(l.machine) && text(l.folder) && (l.session === null || text(l.session)) && typeof l.at === "number" && text(l.draft) && (l.aside === null || text(l.aside)) && typeof l.pictures === "number" &&
    Array.isArray(l.waiting) && l.waiting.every((w: { text?: unknown } | null) => text(w?.text)) && !!l.pasted && typeof l.pasted === "object" && Object.values(l.pasted).every(text)), now);
}

/** What a tab leaves behind; null when nothing is written there. `pictures`: those in its box. */
export function leaves(who: Who, w: Written, pictures: number, now: number): Left | null {
  const waiting = w.waiting.filter((x) => x.text.trim()).map((x: Waiting) => ({ text: x.text, ...(x.foreign ? { foreign: true } : {}) }));
  const lost = pictures + w.waiting.reduce((n, x) => n + (x.pictures?.length ?? 0), 0);
  if (!w.draft.trim() && !w.aside?.trim() && !waiting.length && !lost) return null;
  return { machine: who.machine, session: who.session, folder: who.folder, at: now, draft: w.draft, aside: w.aside ?? null, waiting, pasted: { ...w.pasted }, pictures: lost };
}

export const added = (all: readonly Left[], one: Left): Left[] => bounded([one, ...all], one.at);

/** What waits for this session, and all that is left then. */
export function taken(all: readonly Left[], who: Who, now: number): { mine: Left[]; rest: Left[] } {
  const some = bounded(all, now);
  return { mine: some.filter((l) => same(l, who)), rest: some.filter((l) => !same(l, who)) };
}

export const without = (pictures: number): string => (!pictures ? "" : pictures === 1 ? "The picture that was with it is gone. Add it again." : `The ${pictures} pictures that were with it are gone. Add them again.`);
