import type { SessionInfo } from "../api";
import { isSubcommand } from "../launch";
import { startsOwnSession } from "./util";

// The line to a session over ssh broke. It is waited for until it is there again, however long that takes, and the old
// Claude over there is only waited for: a second one beside it would disturb it.

/** What ssh ends with when its own line broke. */
export const LINE_BROKE = 255;
export const overSsh = (machine: string): boolean => machine !== "local" && !machine.startsWith("peer:");

/** How the machine over there looks: no line, the old Claude still runs there, or nothing does. */
export type There = "away" | "runs" | "free";

export interface Line {
  look(): Promise<There>;
  /** The tab is there and nothing runs in it. */
  waits(): boolean;
  /** Once: the old Claude does not end by itself. */
  stuck(): void;
  sleep(ms: number): Promise<void>;
  now(): number;
}

const S = 1000;
/** Ever more slowly; the last one holds from then on. */
const PAUSES = [3 * S, 5 * S, 10 * S, 20 * S, 40 * S, 60 * S, 120 * S, 300 * S];
/** The other computer notices a dead line on its own within about a quarter of an hour, and ends Claude then. */
export const ENDS_MS = 20 * 60 * S;

export const pauseOf = (n: number): number => PAUSES[Math.min(n, PAUSES.length - 1)];

/** True once the session may start again. False: the person closed the tab or started it. `n`: so often it was tried before. */
export async function untilFree(line: Line, n = 0): Promise<boolean> {
  let since = 0;
  let said = false;
  for (; ; n++) {
    await line.sleep(pauseOf(n));
    if (!line.waits()) return false;
    const there = await line.look();
    if (!line.waits()) return false;
    if (there === "free") return true;
    if (there === "away") continue;
    since ||= line.now();
    if (!said && line.now() - since >= ENDS_MS) {
      said = true;
      line.stuck();
    }
  }
}

/** The id that these arguments name. */
export function startedId(args: readonly string[] | null | undefined): string | null {
  if (!args || args.includes("--fork-session")) return null;
  const at = args.findIndex((a) => a === "--resume" || a === "-r" || a === "--session-id");
  const id = at < 0 ? "" : (args[at + 1] ?? "");
  return id && !id.startsWith("-") ? id : null;
}

/** They begin a new conversation, which can be given an id. */
export const startsNew = (args: readonly string[] | null | undefined): boolean =>
  !isSubcommand(args) && startsOwnSession(args) && !args?.some((a) => a.startsWith("--fork-session") || a.startsWith("--teleport"));

/** What the list says of the session in a tab over ssh. Its process is known once it was seen; until then its id is. */
export function farRow(all: readonly SessionInfo[], machine: string, far: { id: string; pid?: number }): SessionInfo | undefined {
  const there = all.filter((s) => s.machine === machine && s.live);
  return there.find((s) => s.live!.pid === far.pid) ?? there.find((s) => s.sessionId === far.id);
}
