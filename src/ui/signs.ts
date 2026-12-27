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

/** What Tether itself has found out of a session, from all who say something about it: `State` in Rust, the words of the page. */
export interface Doing { state: string; background: boolean }
const DOING: Record<string, string> = { answers: "working", asks: "blocked", failed: "error", prompt: "idle" };

type Live = { status: string; statusAt?: number } | null;

/** All who say something of the session in a tab. */
export interface Heard {
  /** Its page, while that is in front. */
  page?: Doing | null;
  /** Its terminal. On Windows Claude says nothing there, and "working" may be about the background only. */
  own?: string | null;
  /** The backend, which looks every second where the terminal does not tell. Nobody does for one that runs on another machine. */
  doing?: Doing | null;
  /** The registry, read every few seconds. */
  live?: Live;
}

/** What it does now, in the words of the terminal; null: nobody knows. The tab, the top bar and the list all take it from here. */
export function nowOf({ page, own, doing, live = null }: Heard): { state: string | null; beside: boolean } {
  const is = (state: string | null, beside = false) => ({ state, beside: beside && (state === "idle" || state === "done") });
  const without = () => {
    if (own === "blocked" || own === "error") return is(own);
    // At rest by its terminal, but the registry says that it waits: better once too often than never.
    if (own && own !== "working") return live?.status === "waiting" ? is("blocked") : is(own, besideOf(live));
    if (doing && DOING[doing.state]) return is(DOING[doing.state], doing.background);
    if (besideOf(live)) return is("idle", true);
    if (own) return is(own);
    const { asks, working, runs } = statusFacts(live?.status);
    return is(asks ? "blocked" : working ? "working" : runs ? "idle" : null);
  };
  const rest = without();
  return page && DOING[page.state] ? is(DOING[page.state], page.background || rest.beside) : rest;
}

/**
 * What a change makes of "finished", where the terminal says nothing of itself: true: a turn has ended, false: that is
 * no news any more, null: it stays as it is. A terminal that speaks says "done", and nobody else does then.
 */
export function finishedBy(own: string | null | undefined, was: { state: string | null; beside: boolean }, now: { state: string | null; beside: boolean }): boolean | null {
  if (own) return null;
  if (now.state !== "idle") return now.state === null ? null : false;
  // While something of it runs beside the prompt it may go on by itself, as on a Mac.
  return (was.state === "working" || was.beside) && !now.beside ? true : null;
}

/** A session in the list: as its tab here says, if it has one, else by the registry. */
export function sessionSays(live: Live, tab: { state: string | null; since: number; news: boolean; beside?: boolean } | null, limited = false): { sign: Sign; since: number; beside?: true } {
  const { state, beside } = tab && tab.state !== null ? { state: tab.state, beside: !!tab.beside } : nowOf({ live });
  const sign = signOf({ ...programFacts(state), runs: !!live || !!tab, finished: tab?.news, limited });
  return { ...(beside ? { beside } : {}), sign, since: sinceOf(state, tab?.since ?? 0, live) };
}

/** When this state began: `at`, where that was seen here, else by the registry, if that says the same. */
export function sinceOf(state: string | null, at: number, live: Live | undefined): number {
  return at || (signOf(programFacts(nowOf({ live }).state)) === signOf(programFacts(state)) && live?.statusAt) || 0;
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
