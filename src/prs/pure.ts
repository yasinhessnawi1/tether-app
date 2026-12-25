// Rules of the pull request tab: which are shown, and what may be done with one.
// Import-free (types only), so they can be table-tested.

export interface Pr {
  id: string;
  /** owner/name */
  repo: string;
  number: number;
  title: string;
  url: string;
  author: string;
  branch: string;
  base: string;
  /** Its last commit when the list was fetched. */
  head: string;
  draft: boolean;
  created: string;
  updated: string;
  added: number;
  removed: number;
  comments: number;
  state: string;
  checks: string;
  review: string;
  asked: string[];
  method: string;
  /** The account that may merge it; empty when none may. */
  account: string;
}

export type View = "all" | "mine" | "review" | "ready";
export interface Filter { view: View; repo: string; author: string; text: string; }
export const NO_FILTER: Filter = { view: "all", repo: "", author: "", text: "" };
export const VIEWS: [View, string][] = [["all", "All"], ["mine", "Mine"], ["review", "To review"], ["ready", "Ready"]];

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
const has = (list: readonly string[], name: string) => list.some((x) => same(x, name));

/** Whether a click can merge it, as far as GitHub said. */
export const canMerge = (p: Pr): boolean => p.account !== "" && !p.draft && ["CLEAN", "HAS_HOOKS", "UNSTABLE"].includes(p.state);
/** The same, with every check passed. */
export const isReady = (p: Pr): boolean => canMerge(p) && p.state !== "UNSTABLE";

/** What stands in the way; empty when nothing does, or when it is not this person's to merge. */
export function obstacle(p: Pr): string {
  if (p.draft) return "Draft";
  if (p.state === "DIRTY") return "Conflicts";
  if (p.review === "CHANGES_REQUESTED") return "Changes asked for";
  if (p.state === "BLOCKED") {
    if (p.review === "REVIEW_REQUIRED") return "Needs a review";
    if (p.checks === "FAILURE" || p.checks === "ERROR") return "Checks failed";
    if (p.checks === "PENDING" || p.checks === "EXPECTED") return "Checks running";
    return "Blocked";
  }
  if (p.state === "BEHIND") return "Behind " + p.base;
  if (p.state === "UNKNOWN" || !p.state) return "GitHub is looking";
  return "";
}

export function checksWords(checks: string): { kind: "ok" | "bad" | "wait" | "none"; text: string } {
  if (checks === "SUCCESS") return { kind: "ok", text: "Every check passed" };
  if (checks === "FAILURE" || checks === "ERROR") return { kind: "bad", text: "A check failed" };
  if (checks === "PENDING" || checks === "EXPECTED") return { kind: "wait", text: "Checks are running" };
  return { kind: "none", text: "No checks" };
}

export const methodWords = (method: string): string =>
  method === "SQUASH" ? "as one commit (squash)" : method === "REBASE" ? "by rebasing" : "with a merge commit";

function inView(p: Pr, view: View, me: readonly string[]): boolean {
  if (view === "mine") return has(me, p.author);
  if (view === "review") return !p.draft && !has(me, p.author) && p.asked.some((a) => has(me, a));
  return view === "all" || isReady(p);
}

export function shown(prs: readonly Pr[], f: Filter, me: readonly string[]): Pr[] {
  const words = f.text.toLowerCase().split(/\s+/).filter(Boolean);
  return prs.filter((p) => {
    const all = `${p.title} ${p.repo}#${p.number} ${p.author} ${p.branch}`.toLowerCase();
    return inView(p, f.view, me) && (!f.repo || same(p.repo, f.repo)) && (!f.author || same(p.author, f.author)) && words.every((w) => all.includes(w));
  });
}

/** Names with how often they come, the most frequent first. */
export function counted(names: readonly string[]): [string, number][] {
  const n = new Map<string, number>();
  for (const x of names) n.set(x, (n.get(x) ?? 0) + 1);
  return [...n].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
}

/** "owner/name" from what a person types or pastes; null when it is none. */
export function repoName(text: string): string | null {
  const m = /^(?:(?:https:\/\/)?github\.com\/)?([A-Za-z0-9][\w-]*)\/([\w.-]+?)(?:\.git)?(?:\/.*)?$/.exec(text.trim());
  return m && !/^\.+$/.test(m[2]) ? m[1] + "/" + m[2] : null;
}

export const withRepo = (list: readonly string[], repo: string): string[] => (has(list, repo) ? [...list] : [...list, repo]);
export const withoutRepo = (list: readonly string[], repo: string): string[] => list.filter((r) => !same(r, repo));

/** What was stored for each project; anything odd in it is left out. */
export function parseRepos(raw: string | null): Record<string, string[]> {
  const out: Record<string, string[]> = {};
  try {
    const v: unknown = JSON.parse(raw ?? "{}");
    if (!v || typeof v !== "object" || Array.isArray(v)) return out;
    for (const [k, list] of Object.entries(v)) {
      if (!Array.isArray(list)) continue;
      const good = list.filter((r): r is string => typeof r === "string" && repoName(r) === r);
      if (good.length) out[k] = good;
    }
  } catch {
    /* nothing was stored */
  }
  return out;
}

/** Merges that were not finished when Tether closed, as "owner/name#1". */
export interface Unfinished {
  /** Still in the seconds for Undo: GitHub was never asked. */
  waiting: string[];
  /** On their way to GitHub, and no answer had come. */
  asked: string[];
}

export function parseUnfinished(raw: string | null): Unfinished {
  const names = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string" && /^[\w.-]+\/[\w.-]+#\d+$/.test(x)) : []);
  try {
    const v = JSON.parse(raw ?? "{}") as Partial<Record<keyof Unfinished, unknown>> | null;
    return { waiting: names(v?.waiting), asked: names(v?.asked) };
  } catch {
    return { waiting: [], asked: [] };
  }
}

/** What the next start says about them; empty when there are none. */
export const unfinishedWords = (u: Unfinished): string =>
  [
    u.waiting.length ? `Not merged, because Tether closed first: ${u.waiting.join(", ")}.` : "",
    u.asked.length ? `Whether it was merged is not known, because Tether closed meanwhile: ${u.asked.join(", ")}. Look at it on GitHub.` : "",
  ]
    .filter(Boolean)
    .join("\n");

/** What to say to a session about one. */
export const reviewTask = (p: Pr): string =>
  `Review pull request ${p.url} (${p.branch} into ${p.base}). Read the whole change, and tell me what is wrong or risky, with file and line. Do not merge, comment or push anything.`;
