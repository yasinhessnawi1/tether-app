// What "Go to anything" shows, and in which order. No page in here, so that it can be tested as a table.
import { plain } from "../ui/menu-pure";

/** The groups, as they stand below each other when nothing is typed. */
export const GROUPS = {
  needs: "Needs you",
  done: "Finished",
  before: "Before this",
  open: "Open",
  files: "Files",
  sessions: "Sessions",
  projects: "Projects",
  do: "Do",
  settings: "Settings",
} as const;
export type Group = keyof typeof GROUPS;
const ORDER = Object.keys(GROUPS) as Group[];

export interface Thing {
  group: Group;
  /** What it leads to. Of two that lead to the same only the first is shown, by the order of the groups. */
  id: string;
  title: string;
  /** What stands beside the title. It is found by this too. */
  more: string;
  /** It is also found by these words, which do not show. */
  also?: string;
  /** Not there until something is typed. */
  hidden?: boolean;
  /** When it was used last; of two that fit alike the later one comes first. */
  at?: number;
}

/** A thing, ready to be compared. Made once, when the window opens. */
export interface Ready<T extends Thing> { t: T; group: number; title: string; rest: string }

/** So many of each group at most, while something is typed. */
const MOST: Record<Group, number> = { needs: 9, done: 6, before: 1, open: 9, files: 9, sessions: 20, projects: 6, do: 12, settings: 9 };

export function ready<T extends Thing>(all: readonly T[]): Ready<T>[] {
  const first = new Map<string, Ready<T>>();
  for (const t of all) {
    const group = ORDER.indexOf(t.group);
    const had = first.get(t.id);
    if (had && had.group <= group) {
      // The row that stays is found by the words of both.
      had.rest += "\n" + plain(t.title + "\n" + t.more + "\n" + (t.also ?? ""));
      continue;
    }
    first.set(t.id, { t, group, title: plain(t.title), rest: plain(t.more + "\n" + (t.also ?? "")) + (had ? "\n" + had.title + "\n" + had.rest : "") });
  }
  return [...first.values()];
}

const LETTER = /[\p{L}\p{N}]/u;
/** 1: the title begins with it. 2: a word of the title does. 3: it is in the title. 4: it is beside it. 9: nowhere. */
function place(r: Ready<Thing>, word: string): number {
  const at = r.title.indexOf(word);
  if (at === 0) return 1;
  for (let i = at; i > 0; i = r.title.indexOf(word, i + 1)) if (!LETTER.test(r.title[i - 1])) return 2;
  if (at > 0) return 3;
  return r.rest.includes(word) ? 4 : 9;
}

export interface Found<T extends Thing> { group: Group; things: T[]; /** so many more would fit */ more: number }

/**
 * Nothing typed: what is most urgent comes first, each group as it was given. With letters every word has to
 * fit; the best fit decides within a group, and which group stands first.
 */
export function find<T extends Thing>(all: readonly Ready<T>[], typed: string): Found<T>[] {
  const whole = plain(typed).trim().replace(/\s+/g, " ");
  const words = whole ? whole.split(" ") : [];
  const fits: { r: Ready<T>; rank: number; i: number }[] = [];
  all.forEach((r, i) => {
    if (!words.length) return void (r.t.hidden || fits.push({ r, rank: 0, i }));
    let rank = 0;
    for (const w of words) {
      rank = Math.max(rank, place(r, w));
      if (rank === 9) return;
    }
    if (words.length > 1 && r.title.startsWith(whole)) rank = 1;
    fits.push({ r, rank: r.title === whole ? 0 : rank, i });
  });
  fits.sort((a, b) => a.rank - b.rank || (words.length ? (b.r.t.at ?? 0) - (a.r.t.at ?? 0) : 0) || a.i - b.i);
  const groups = new Map<number, { best: number; things: T[] }>();
  for (const { r, rank } of fits) {
    const g = groups.get(r.group);
    if (g) g.things.push(r.t);
    else groups.set(r.group, { best: rank, things: [r.t] });
  }
  return [...groups]
    .sort(([a, x], [b, y]) => x.best - y.best || a - b)
    .map(([at, { things }]) => {
      const most = words.length ? MOST[ORDER[at]] : Infinity;
      return { group: ORDER[at], things: things.slice(0, most), more: Math.max(0, things.length - most) };
    });
}
