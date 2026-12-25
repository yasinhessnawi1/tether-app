// Path rules of the file tree. Import-free so they can be table-tested.

/** `p` relative to `root`: "." for the root itself, null when `p` is not inside it. */
export function relativeTo(root: string, p: string): string | null {
  const r = root.length > 1 ? root.replace(/\/+$/, "") : root;
  if (!r) return null;
  if (p === r) return ".";
  const base = r.endsWith("/") ? r : r + "/";
  return p.startsWith(base) && p.length > base.length ? p.slice(base.length) : null;
}

/** Control characters typed into a terminal act as keystrokes (Enter, Ctrl+C), not as part of a name. */
export function hasControlChars(s: string): boolean {
  return /[\x00-\x1f\x7f-\x9f]/.test(s);
}

/** A name as shown in the tree: control characters are made visible. */
export function displayName(name: string): string {
  return name.replace(/[\x00-\x1f\x7f-\x9f]/g, "�");
}

/**
 * The path Claude should get for a file: relative to the folder the Claude tab runs in,
 * absolute when the file is outside that folder, on another machine, or no tab is known.
 */
export function mentionPath(
  file: { machine: string; path: string },
  claude: { machine: string; cwd: string } | null,
): string {
  if (!claude || claude.machine !== file.machine || !claude.cwd) return file.path;
  const rel = relativeTo(claude.cwd, file.path);
  return rel === null || rel === "." ? file.path : rel;
}

/** Key of a workspace in the tree's per-folder memory. */
export function workspaceKey(machine: string, root: string): string {
  return machine + "|" + root;
}

interface Folder {
  entry: { path: string; isDir: boolean };
  children: Folder[] | null;
  loading: boolean;
  error: string | null;
}

/** Folders of a tree that stand open and have nothing in them, nothing to wait for and no reason why. */
export function unlisted<T extends Folder>(nodes: readonly T[], open: ReadonlySet<string>): T[] {
  return nodes
    .filter((n) => n.entry.isDir && open.has(n.entry.path))
    .flatMap((n) => (n.children ? unlisted(n.children as T[], open) : n.loading || n.error !== null ? [] : [n]));
}

/** The paths of `all` that lie below `dir` (not `dir` itself). */
export function pathsBelow(all: Iterable<string>, dir: string): Set<string> {
  const base = dir.endsWith("/") ? dir : dir + "/";
  const out = new Set<string>();
  for (const p of all) if (p.startsWith(base)) out.add(p);
  return out;
}

/** `.docs` first of all: it is what the project is followed by. Then folders, then by name without regard to case, digits by value. */
export function sortEntries<T extends { name: string; isDir: boolean }>(list: readonly T[]): T[] {
  const coll = new Intl.Collator(undefined, { sensitivity: "base", numeric: true });
  return [...list].sort((a, b) => Number(b.isDir && b.name === ".docs") - Number(a.isDir && a.name === ".docs") || (a.isDir !== b.isDir ? (a.isDir ? -1 : 1) : coll.compare(a.name, b.name)));
}

/** A listing cut to `limit` entries, and whether the backend had more (it returns one extra as the sign). */
export function capEntries<T>(list: readonly T[], limit: number): { entries: T[]; more: boolean } {
  return list.length > limit ? { entries: list.slice(0, limit), more: true } : { entries: [...list], more: false };
}
