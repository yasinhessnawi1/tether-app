// Which sessions belong to one project, whatever computer they are on. No runtime imports of the app, so
// that the rules can be table-tested.
import type { SessionInfo } from "../api";

/** What the person has changed by hand. joined: of a project, the one it belongs to. apart: folders that stand for themselves. */
export interface ByHand { joined: Record<string, string>; apart: string[] }

export interface Place { machine: string; folder: string; sessions: SessionInfo[] }
export interface ProjectGroup {
  key: string;
  name: string;
  /** Where it lies, the one used last first. */
  places: Place[];
  /** the newest first */
  sessions: SessionInfo[];
  /** Projects that the person joined to this one: key and name. */
  joined: { key: string; name: string }[];
}

const tidy = (p: string): string => p.replace(/\\/g, "/").replace(/(.)\/+$/, "$1");
const nameOf = (p: string): string => p.split("/").pop() || p;
export const placeKey = (machine: string, folder: string): string => machine + "\n" + folder;
/** The name that the folder has in a key. */
const keyName = (key: string): string => nameOf(key.slice(2).split("\n").pop()!);

export function readByHand(raw: string | null): ByHand {
  try {
    const v = JSON.parse(raw ?? "null") as Partial<ByHand> | null;
    const joined = v?.joined && typeof v.joined === "object" ? Object.fromEntries(Object.entries(v.joined).filter(([, to]) => typeof to === "string")) : {};
    return { joined, apart: Array.isArray(v?.apart) ? v.apart.filter((p) => typeof p === "string") : [] };
  } catch {
    return { joined: {}, apart: [] };
  }
}

/**
 * One group for each project. The address of its repository tells it on every computer. A folder without one belongs to
 * those with the same name, also to the one project with an address whose folder is called so. What the person joined or
 * took apart counts before that.
 */
export function projectGroups(sessions: readonly SessionInfo[], homeOf: (machine: string) => string | null, hand: ByHand): ProjectGroup[] {
  const places = new Map<string, Place & { key: string }>();
  for (const s of sessions) {
    const folder = tidy(s.project ?? s.cwd);
    const id = placeKey(s.machine, folder);
    let p = places.get(id);
    if (!p) {
      const home = homeOf(s.machine);
      const key = hand.apart.includes(id) ? "a:" + id : s.repo ? "r:" + s.repo : !folder ? "-:" : home && folder === tidy(home) ? "h:" : "n:" + nameOf(folder).toLowerCase();
      places.set(id, (p = { machine: s.machine, folder, sessions: [], key }));
    }
    p.sessions.push(s);
  }
  const called = new Map<string, Set<string>>();
  for (const p of places.values()) {
    if (!p.key.startsWith("r:")) continue;
    const name = nameOf(p.folder).toLowerCase();
    called.set(name, (called.get(name) ?? new Set()).add(p.key));
  }
  const groups = new Map<string, ProjectGroup>();
  for (const { key: own, ...p } of places.values()) {
    const same = own.startsWith("n:") ? called.get(own.slice(2)) : undefined;
    const first = same?.size === 1 ? [...same][0] : own;
    const been = [first];
    for (let to = hand.joined[first]; to && !been.includes(to); to = hand.joined[to]) been.push(to);
    const key = been[been.length - 1];
    let g = groups.get(key);
    if (!g) groups.set(key, (g = { key, name: "", places: [], sessions: [], joined: [] }));
    g.places.push(p);
    g.sessions.push(...p.sessions);
    for (const k of been.slice(0, -1)) if (!g.joined.some((j) => j.key === k)) g.joined.push({ key: k, name: k === first ? nameOf(p.folder) : keyName(k) });
  }
  const newest = (ss: SessionInfo[]) => ss.reduce((n, s) => Math.max(n, s.updatedAt), 0);
  for (const g of groups.values()) {
    g.sessions.sort((a, b) => b.updatedAt - a.updatedAt);
    g.places.sort((a, b) => newest(b.sessions) - newest(a.sessions));
    g.name = g.key === "h:" ? "Home folder" : nameOf(g.places[0].folder) || "(no folder)";
  }
  return [...groups.values()].sort((a, b) => b.sessions[0].updatedAt - a.sessions[0].updatedAt);
}

/** Joins one to another. What was joined the other way round gives way, or neither would be there. */
export function join(hand: ByHand, key: string, to: string): ByHand {
  const joined = { ...hand.joined };
  delete joined[to];
  return { ...hand, joined: { ...joined, [key]: to } };
}

export function unjoin(hand: ByHand, key: string): ByHand {
  const joined = { ...hand.joined };
  delete joined[key];
  return { ...hand, joined };
}

export const setApart = (hand: ByHand, p: { machine: string; folder: string }, on: boolean): ByHand => {
  const id = placeKey(p.machine, p.folder);
  return { ...hand, apart: [...hand.apart.filter((x) => x !== id), ...(on ? [id] : [])] };
};
