import type { Shelved } from "../api";

/** A question and the machine it lies on. */
export interface Item extends Shelved { machine: string }

export const keyOf = (q: Item): string => q.machine + "|" + q.uid;

export const waits = (q: Shelved): boolean => !q.answer && q.withdrawn === null;

/** Does it belong to the project that is open in the window? */
export function isHere(q: Item, ws: { machine: string; root: string } | null): boolean {
  if (!ws || q.machine !== ws.machine) return false;
  const inside = (dir: string) => dir !== "" && (ws.root === dir || ws.root.startsWith(dir + "/"));
  return inside(q.project) || q.by.cwd === ws.root;
}

/** What waits: this project first, and in each part the one that has waited longest. */
export function queue(all: readonly Item[], ws: { machine: string; root: string } | null): Item[] {
  const rank = (q: Item) => (isHere(q, ws) ? 0 : 1);
  return all.filter(waits).sort((a, b) => rank(a) - rank(b) || a.at - b.at);
}

/** Answered, and the session has not read it. The last one first. */
export function unread(all: readonly Item[]): Item[] {
  return all.filter((q) => q.answer && !q.heard).sort((a, b) => b.answer!.at - a.answer!.at);
}

const SOON_MS = 5 * 60_000;

/** Is its session about to hear it? Only then it is worth looking every few seconds: a session that
 * has ended may read its answer in a week, or never. */
export const soonHeard = (q: Shelved, now: number): boolean => !!q.answer && !q.heard && (q.tab !== null || now - q.answer.at < SOON_MS);

/** One at a time. What is wanted while one runs is done once more after it: that one may have read what was there before. */
export function inTurn(run: () => Promise<void>): () => Promise<void> {
  let now: Promise<void> | null = null;
  let more = false;
  return () => {
    if (now) {
      more = true;
      return now;
    }
    now = (async () => {
      try {
        do {
          more = false;
          await run();
        } while (more);
      } finally {
        now = null;
      }
    })();
    return now;
  };
}

const closedAt = (q: Item): number => q.answer?.at ?? q.at;

export interface Past { project: string; machine: string; items: Item[] }

/** What is closed, for each project. This project first, then the one with the newest entry. */
export function history(all: readonly Item[], ws: { machine: string; root: string } | null, find = ""): Past[] {
  const want = find.trim().toLowerCase();
  const fits = (q: Item) => !want || [q.id, q.ask, q.by.title, q.project, q.answer?.choice, q.answer?.comment].some((t) => t?.toLowerCase().includes(want));
  const groups = new Map<string, Past>();
  for (const q of all.filter((q) => !waits(q) && fits(q)).sort((a, b) => closedAt(b) - closedAt(a))) {
    const key = q.machine + "|" + q.project;
    const g = groups.get(key) ?? { project: q.project, machine: q.machine, items: [] };
    g.items.push(q);
    groups.set(key, g);
  }
  const here = (g: Past) => (g.items.some((q) => isHere(q, ws)) ? 0 : 1);
  return [...groups.values()].sort((a, b) => here(a) - here(b));
}

export function answerText(q: Shelved): string {
  const a = q.answer;
  // it stopped its session, and was not answered through Tether
  if (!a && q.id.startsWith("S")) return q.withdrawn ?? "";
  if (!a) return q.withdrawn !== null ? "Withdrawn" + (q.withdrawn ? ": " + q.withdrawn : "") : "";
  const what = a.dropped ? "Not answered" : (a.choice ?? (a.done ? "Done" : ""));
  return [what, a.comment].filter(Boolean).join(": ");
}

/** Where an answer is on its way to the session. */
export function onItsWay(q: Shelved, now: number, undoMs: number): string {
  if (!q.answer) return "";
  if (now - q.answer.at < undoMs) return "Sent in a moment";
  if (!q.tab) return "Its session is closed. It reads this when you open it again.";
  if (q.held === "typed") return "Something may stand at its prompt, so it was not told.";
  if (q.held === "asks") return "It waits for another answer of yours first.";
  if (q.held === "works") return "It works now, and hears this at its next step or when its turn ends.";
  return "It was told.";
}

export type Part = { title: string; text?: string; list?: string[]; ordered?: boolean };

/** What stands behind "More", without the empty parts. */
export function parts(m: Shelved["more"]): Part[] {
  const all: Part[] = [
    { title: "The problem", text: m.problem },
    { title: "The fix", text: m.fix },
    { title: "What happens", text: m.effect },
    { title: "For", list: m.pros },
    { title: "Against", list: m.cons },
    { title: "Other ways", list: m.alternatives },
  ];
  return all.filter((p) => p.text || p.list?.length);
}
