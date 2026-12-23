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

/** The program in `.docs` that builds the dashboard from the notes, and what it leaves behind. */
export const DOCS_TOOL = "docs.py";
export const PAGE_FILE = "dashboard/index.html";
export const ONLINE_FILE = "dashboard/published.txt";
const NOTES = /^(STATE|ROADMAP|DECISIONS)\.md$/;
/** A copy or a checkout writes the files of one moment in any order. */
const TOGETHER_MS = 5000;

export type Behind = "notes" | "online";

/**
 * How the dashboard is behind, or null. "notes": a note changed after the page was built.
 * "online": the page was built and has not been put online since. `hash` is the page's, `online` what
 * was noted of the one online; null when nothing was noted.
 */
export function behind(o: { files: readonly Entry[]; specs: readonly Entry[]; built: number; hash: string; online: string | null }): Behind | null {
  const notes = [...o.files.filter((f) => NOTES.test(f.name)), ...o.specs.filter((f) => f.name.endsWith(".md"))];
  if (notes.some((f) => !f.isDir && f.mtime > o.built + TOGETHER_MS)) return "notes";
  return o.online !== null && o.online.trim() !== o.hash ? "online" : null;
}

/** Typed into a session; the person presses Enter. */
export function updateTask(dir: string): string {
  return `Update this project's dashboard. Run "python3 docs.py" in ${dir}, fix what it says, and update the artifact named in dashboard/artifact-url.txt with dashboard/index.html. Then run "python3 docs.py published" there.`;
}

/** Files directly in `.docs` that changed after `since` (ms), newest first. */
export function changedSince<T extends Entry>(entries: readonly T[], since: number): T[] {
  return entries.filter((e) => !e.isDir && !e.name.startsWith(".") && e.mtime > since).sort((a, b) => b.mtime - a.mtime);
}
