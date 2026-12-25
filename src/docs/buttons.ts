// The owner's own buttons of a project. Import-free, so the rules can be table-tested.

export interface PageButton { id: string; name: string; url: string; }
export type AllButtons = Record<string, PageButton[]>;

/** A button with its project: `place` is the machine and the folder, "local|/work/shop". */
export interface Button extends PageButton {
  place: string;
  /** its place in the row */
  pos: number;
  /** the project's page on GitHub, once it is known: another checkout of it has the button too */
  repo: string | null;
}

export const NAME_MAX = 40;

/** Buttons by project, as versions up to 0.16 stored them; anything that is not one is dropped. */
export function parseButtons(raw: string | null): AllButtons {
  const out: AllButtons = {};
  try {
    const v: unknown = JSON.parse(raw ?? "{}");
    if (!v || typeof v !== "object" || Array.isArray(v)) return out;
    for (const [key, list] of Object.entries(v)) {
      if (!Array.isArray(list)) continue;
      const ok = list.filter((b: Partial<PageButton> | null): b is PageButton => !!b && [b.id, b.name, b.url].every((x) => typeof x === "string" && x !== ""));
      if (ok.length) out[key] = ok.map(({ id, name, url }) => ({ id, name, url }));
    }
  } catch {
    /* none */
  }
  return out;
}

const inOrder = (a: Button, b: Button) => a.pos - b.pos || (a.id < b.id ? -1 : 1);
const machineOf = (place: string) => place.slice(0, place.indexOf("|"));
/** Only between computers with Tether: what an ssh machine has is its own. */
const hasTether = (machine: string) => machine === "local" || machine.startsWith("peer:");

/**
 * The buttons that belong to a project: its own first, then those of the same repository on
 * another computer. Two checkouts on one computer stay apart.
 */
function belonging(all: readonly Button[], place: string, repo: string | null): Button[] {
  const machine = machineOf(place);
  const same = (b: Button) => {
    const there = machineOf(b.place);
    return !!repo && b.repo?.toLowerCase() === repo.toLowerCase() && there !== machine && hasTether(machine) && hasTether(there);
  };
  return [...all.filter((b) => b.place === place).sort(inOrder), ...all.filter((b) => b.place !== place && same(b)).sort(inOrder)];
}

const alike = (a: Button, b: Button) => a.name === b.name && a.url === b.url;

/** What a project's row shows, in order. The same button made twice, as on two computers, is one. */
export function shownFor(all: readonly Button[], place: string, repo: string | null): Button[] {
  const out: Button[] = [];
  for (const b of belonging(all, place, repo)) if (!out.some((x) => alike(x, b))) out.push(b);
  return out.sort(inOrder);
}

/** A shown button and those hidden behind it: they are changed together, or one would take the other's place. */
export function twins(all: readonly Button[], place: string, repo: string | null, b: Button): Button[] {
  return belonging(all, place, repo).filter((x) => x.id === b.id || alike(x, b));
}

/** The buttons an edit changes. One that was removed elsewhere meanwhile comes back: what the person saves now is newer. */
export function edited(all: readonly Button[], place: string, repo: string | null, had: Button, to: { name: string; url: string }): Button[] {
  const some = twins(all, place, repo, had);
  return (some.length ? some : [had]).map((b) => ({ ...b, ...to }));
}

/** The buttons that change when one of the row moves, with those hidden behind them. */
export function shifted(all: readonly Button[], place: string, repo: string | null, id: string, by: -1 | 1): Button[] {
  return moved(shownFor(all, place, repo), id, by).flatMap((b) => twins(all, place, repo, b).map((x) => ({ ...x, pos: b.pos })));
}

/** A button of the row moved a place to the left (-1) or right (1): the buttons that change by it, none at the edge. */
export function moved(row: readonly Button[], id: string, by: -1 | 1): Button[] {
  const at = row.findIndex((b) => b.id === id);
  const to = at + by;
  if (at < 0 || to < 0 || to >= row.length) return [];
  const out = row.slice();
  [out[at], out[to]] = [out[to], out[at]];
  return out.flatMap((b, pos) => (b.pos === pos ? [] : [{ ...b, pos }]));
}

const HERE = "local|";

/** The buttons of folders on this computer. Those of a repository may be in use on another one, when they are shared. */
export const localButtons = (all: readonly Button[], shared: boolean): Button[] => all.filter((b) => b.place.startsWith(HERE) && !(shared && b.repo));

/** The buttons of these folders on this computer. */
export const inRoots = (all: readonly Button[], roots: readonly string[]): Button[] => all.filter((b) => roots.some((r) => b.place === HERE + r));

/** The folders on this computer that have something stored: buttons, or a dev server (`folder`). */
export function localRoots(all: readonly Button[], dev: Record<string, unknown>): string[] {
  const own = all.filter((b) => b.place.startsWith(HERE)).map((b) => b.place.slice(HERE.length));
  return [...new Set([...own, ...Object.keys(dev)])].sort();
}

/** The folders where /etc/fstab puts a disk, without the root itself. */
export function mountsIn(fstab: string): string[] {
  const at = fstab.split("\n").map((l) => l.trim()).filter((l) => l && !l.startsWith("#")).map((l) => l.split(/\s+/)[1] ?? "");
  return at.map((p) => p.replace(/\\([0-7]{3})/g, (_, n: string) => String.fromCharCode(parseInt(n, 8))).replace(/\/+$/, "")).filter((p) => p.startsWith("/"));
}

/** The disk a folder lies on, when that disk can be away; null on the computer's own. `mounts`: more places for disks. */
export function mountOf(root: string, mounts: readonly string[] = []): string | null {
  const path = root.replace(/\\/g, "/");
  const listed = mounts.filter((p) => path === p || path.startsWith(p + "/")).sort((a, b) => b.length - a.length)[0];
  if (listed) return listed;
  const m = /^(\/(?:Volumes|mnt|media)\/[^/]+|\/run\/media\/[^/]+\/[^/]+|\/\/[^/]+\/[^/]+)(?:\/|$)/.exec(path);
  if (m) return m[1];
  return /^[A-Za-z]:(\/|$)/.test(path) ? path.slice(0, 2) + "/" : null;
}

/** A copy without these keys. */
export function withoutKeys<T>(all: Record<string, T>, keys: readonly string[]): Record<string, T> {
  return Object.fromEntries(Object.entries(all).filter(([k]) => !keys.includes(k)));
}
