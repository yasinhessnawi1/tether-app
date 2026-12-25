// The owner's own buttons of a project. Import-free, so the rules can be table-tested.

export interface PageButton { id: string; name: string; url: string; }
export type AllButtons = Record<string, PageButton[]>;

export const NAME_MAX = 40;

/** Stored buttons by project; anything that is not one is dropped. */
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

/** The list with one button put in, or changed when its id is there. */
export function putButton(list: readonly PageButton[], b: PageButton): PageButton[] {
  return list.some((x) => x.id === b.id) ? list.map((x) => (x.id === b.id ? b : x)) : [...list, b];
}

/** The list with one button moved a place to the left (-1) or right (1); the same list at the edge. */
export function moveButton(list: readonly PageButton[], id: string, by: -1 | 1): PageButton[] {
  const at = list.findIndex((b) => b.id === id);
  const to = at + by;
  const out = list.slice();
  if (at < 0 || to < 0 || to >= out.length) return out;
  [out[at], out[to]] = [out[to], out[at]];
  return out;
}

const HERE = "local|";

/** The folders on this computer that have something stored: page buttons (`machine|folder`) or a dev server (`folder`). */
export function localRoots(pages: AllButtons, dev: Record<string, unknown>): string[] {
  const own = Object.keys(pages).filter((k) => k.startsWith(HERE)).map((k) => k.slice(HERE.length));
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

/** The stored buttons and dev servers without those of these folders on this computer. */
export function withoutRoots<D>(pages: AllButtons, dev: Record<string, D>, roots: readonly string[]): { pages: AllButtons; dev: Record<string, D> } {
  return { pages: withoutKeys(pages, roots.map((r) => HERE + r)), dev: withoutKeys(dev, roots) };
}
