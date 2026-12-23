// Rules of the `.docs` bar: which project a folder belongs to, where its status and its
// dashboard are. Import-free (types only), so they can be table-tested.

export const DOCS = ".docs";
export const DASHBOARD_FILE = "dashboard/artifact-url.txt";

interface Entry { name: string; path: string; isDir: boolean; mtime: number; }

/** The main checkout a worktree's `.git` file points to; null when it is no worktree. */
export function mainCheckout(gitFile: string): string | null {
  const m = /^gitdir: ((?:[A-Za-z]:)?\/.+)\/\.git\/worktrees\/[^/\n]+\s*$/.exec(gitFile);
  return m ? m[1] : null;
}

/** `dir` and the folders above it, nearest first, stopping before `home`, the top and anything outside home. */
export function upwards(dir: string, home: string): string[] {
  const out: string[] = [];
  let d = dir.replace(/\/+$/, "");
  const h = home.replace(/\/+$/, "");
  while (d.startsWith(h + "/") && out.length < 8) {
    out.push(d);
    d = d.slice(0, d.lastIndexOf("/"));
  }
  return out.length ? out : [dir];
}

/** The page that says where the project stands, by the names in use. */
export function statusFile<T extends Entry>(entries: readonly T[]): T | null {
  const files = entries.filter((e) => !e.isDir);
  for (const rule of [/^STATE\.md$/i, /^CONTINUATION\.md$/i, /STATUS\.md$/i, /^README\.md$/i]) {
    const hit = files.find((e) => rule.test(e.name));
    if (hit) return hit;
  }
  return null;
}

/** The address of a Claude artifact in a one-line file; null for anything else. */
export function artifactUrl(text: string): string | null {
  const line = text.trim().split(/\s/)[0];
  try {
    const u = new URL(line);
    const ok = u.protocol === "https:" && u.hostname === "claude.ai" && !u.port && !u.username && /^\/(public\/)?artifacts?\/[A-Za-z0-9-]+\/?$/.test(u.pathname);
    return ok ? u.origin + u.pathname : null;
  } catch {
    return null;
  }
}

/** Files directly in `.docs` that changed after `since` (ms), newest first. */
export function changedSince<T extends Entry>(entries: readonly T[], since: number): T[] {
  return entries.filter((e) => !e.isDir && !e.name.startsWith(".") && e.mtime > since).sort((a, b) => b.mtime - a.mtime);
}
