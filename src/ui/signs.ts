// Which sign and which word a state has, the same in the list, on the tabs and in the other panes.
import { relTime } from "../dom";
import type { Sign } from "./icons";

/** What is known of a session or a tab. */
export interface Facts {
  /** It waits for the person. */
  asks?: boolean;
  broken?: boolean;
  /** It stopped, or rang, and nobody has looked since. Only known of what has a tab here. */
  finished?: boolean;
  working?: boolean;
  /** It stands at a limit of its account. */
  limited?: boolean;
  /** Its program runs. */
  runs?: boolean;
  /** A tab whose program is gone. */
  ended?: boolean;
  page?: boolean;
}

/** The first that fits. One at its limit runs, but is not ready. */
export function signOf(f: Facts): Sign {
  if (f.asks) return "needs";
  if (f.broken) return "error";
  if (f.finished) return "done";
  if (f.working) return "work";
  if (f.limited) return "limit";
  if (f.runs) return "ready";
  if (f.ended) return "ended";
  return f.page ? "page" : "closed";
}

/** What the registry of Claude Code says of a session that runs. */
export const statusFacts = (status: string | null | undefined): Facts => (status ? { runs: true, asks: status === "waiting", working: status === "busy" } : {});

/** At its prompt while agents or commands of it still run. The registry says "shell" for a command, and Tether for all of them. */
export const besideOf = (live: { status: string } | null | undefined): boolean => live?.status === "shell";

/** It takes what is typed. */
export const atPrompt = (live: { status: string } | null | undefined): boolean => live?.status === "idle" || besideOf(live);

/** What a program in a tab says of itself, as far as it is about now: "done" is news, and the tab knows whether it was seen. */
export const programFacts = (state: string | null | undefined): Facts => ({ asks: state === "blocked", broken: state === "error", working: state === "working" });

/** A session in the list, by the registry and by its tab here, if it has one. The tab hears of a change at once, the registry is read every few seconds. */
export function sessionSays(live: { status: string; statusAt?: number } | null, tab: { state: string | null; since: number; news: boolean } | null, limited = false): { sign: Sign; since: number; beside?: true } {
  const byList = statusFacts(live?.status);
  const byTab = programFacts(tab?.state);
  // A tab says "working" also while only something in the background works.
  const beside = besideOf(live) && (!tab?.state || !!byTab.working || signOf(byTab) === "closed");
  const knows = !!tab?.state && signOf(byTab) !== "closed" && !beside;
  // Quiet in its tab, but the registry says that it waits: better once too often than never.
  const facts = knows ? byTab : { asks: byList.asks, working: byList.working && !tab?.state };
  const more = beside ? { beside } as const : {};
  const sign = signOf({ ...facts, runs: !!live || !!tab, finished: tab?.news, limited });
  return { ...more, sign, since: knows ? (tab?.since || (signOf(byList) === sign && live?.statusAt) || 0) : (live?.statusAt ?? 0) };
}

export interface Said {
  /** When this state began, in ms; 0 or none when nobody knows. */
  since?: number;
  /** When something was last written there. */
  used?: number;
  now?: number;
  /** Something of it runs in the background. */
  beside?: boolean;
}

/** The word beside the sign. It has a time only where the time is known: a sign that stands still must not look stuck. */
export function wordOf(sign: Sign, { since = 0, used = 0, now = Date.now(), beside = false }: Said): string {
  const minutes = since > 0 && now - since >= 60_000 ? relTime(since, now) : "";
  switch (sign) {
    case "needs":
    case "later":
      return minutes ? "asks, " + minutes : "asks";
    case "error":
      return minutes ? "error, " + minutes : "error";
    case "done":
      return "finished";
    case "work":
      return minutes ? "working " + minutes : "working";
    case "limit":
      return "limit";
    case "ended":
      return "ended";
    case "page":
      return "";
    default:
      if (beside) return "ready, more in the background";
      return used > 0 ? relTime(used, now) : "";
  }
}
