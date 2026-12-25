import type { Profile, SessionInfo } from "../api";

/** Which accounts a session may switch between by itself, as the person has put them together: for each machine sets of config folders. */
export type Combos = Record<string, string[][]>;

export function parseCombos(raw: string | null): Combos {
  const out: Combos = {};
  try {
    const v: unknown = JSON.parse(raw ?? "{}");
    if (v && typeof v === "object" && !Array.isArray(v)) {
      for (const [m, sets] of Object.entries(v)) {
        if (Array.isArray(sets)) out[m] = sets.filter(Array.isArray).map((s) => [...new Set(s.filter((d): d is string => typeof d === "string"))]);
      }
    }
  } catch {
    /* none */
  }
  return out;
}

/** The accounts a session under this one may go to, in the order they stand in. Empty without a combination. */
export function mates(combos: Combos, machine: string, configDir: string): string[] {
  const all = (combos[machine] ?? []).filter((s) => s.includes(configDir)).flat();
  return [...new Set(all)].filter((d) => d !== configDir);
}

/** The first of them that is signed in and not at a limit itself. */
export function nextAccount(combos: Combos, s: Pick<SessionInfo, "machine" | "configDir">, profiles: readonly Profile[], limited: (configDir: string) => boolean): Profile | null {
  for (const dir of mates(combos, s.machine, s.configDir)) {
    const p = profiles.find((x) => x.configDir === dir);
    if (p?.loggedIn && !limited(dir)) return p;
  }
  return null;
}

/** For a limit that does not say when it ends. */
const UNKNOWN_MS = 5 * 3600_000;
/** After a reset the session is told where it stands; only one that cannot hear it is opened again. */
export const STUCK_MS = 3 * 60_000;

/**
 * What to do about a session that a limit has stopped: nothing, go to another account, or start again
 * under its own because the limit is over. Remembers what it has seen, so that nothing happens
 * twice for one limit, and nothing at all for one that was over before Tether looked.
 */
export class Stops {
  /** session id: when it met the limit, which ended or ends then */
  private seen = new Map<string, { hitAt: number; endsAt: number }>();
  private done = new Set<string>();
  /** account and kind of limit: until when; a model's own limit is not one of the account */
  private full = new Map<string, number>();

  isFull(machine: string, configDir: string, now: number): boolean {
    for (const [k, until] of this.full) if (k.startsWith(machine + "|" + configDir + "|") && now < until) return true;
    return false;
  }

  look(s: SessionInfo, now: number): "switch" | "again" | null {
    const l = s.limit;
    if (!l) {
      this.seen.delete(s.sessionId);
      return null;
    }
    // whose limit it is has to be certain, or a session that has just moved would move on
    if (l.configDir !== s.configDir) return null;
    const endsAt = l.resetsAt ?? l.hitAt + UNKNOWN_MS;
    const key = s.sessionId + "|" + l.hitAt;
    if (now < endsAt) {
      this.seen.set(s.sessionId, { hitAt: l.hitAt, endsAt });
      this.full.set(s.machine + "|" + s.configDir + "|" + l.label, endsAt);
      return this.done.has(key) ? null : "switch";
    }
    const met = this.seen.get(s.sessionId);
    return met?.hitAt === l.hitAt && l.resetsAt !== null && now >= endsAt + STUCK_MS && !this.done.has(key + "|again") ? "again" : null;
  }

  /** It has gone on, or could not: not again for this limit. */
  settled(s: SessionInfo, how: "switch" | "again"): void {
    if (s.limit) this.done.add(s.sessionId + "|" + s.limit.hitAt + (how === "again" ? "|again" : ""));
  }
}
