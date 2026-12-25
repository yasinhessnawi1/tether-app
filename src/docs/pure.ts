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
/** What docs.py builds the page from, beside the specs. */
const NOTES = /^(README|STATE|ROADMAP|DECISIONS|MAINTENANCE)\.md$/;
/** Without it nobody says what the page is built from: also what `statusFile` takes for the status. */
const OTHER_NOTES = /^((README|STATE|ROADMAP|DECISIONS|MAINTENANCE|CONTINUATION)|.*STATUS)\.md$/i;
/** A copy or a checkout writes the files of one moment in any order. */
const TOGETHER_MS = 5000;

export type Behind = "notes" | "online";

/** The project a page belongs to, by its path; null for any other file. */
export function projectPage(path: string): { root: string; docs: string } | null {
  const m = /^(.+)\/\.docs\/dashboard\/index\.html$/.exec(path);
  return m ? { root: m[1], docs: m[1] + "/" + DOCS } : null;
}

export type Board = "page" | "online" | "unbuilt" | "none";

/**
 * What the Dashboard button stands for: the project's own page, else the published one, else that
 * none is built yet, or that there is no `.docs`. Null: no button.
 */
export function board(o: { dir: string; page: boolean; url: boolean; none: boolean }): Board | null {
  if (o.dir) return o.page ? "page" : o.url ? "online" : "unbuilt";
  return o.none ? "none" : null;
}

/**
 * How the dashboard is behind, or null. "notes": a note changed after the page was built.
 * "online": the page was built and has not been put online since. `hash` is the page's, `online` what
 * was noted of the one online; null when nothing was noted. `tool`: the project has `docs.py`.
 */
export function behind(o: { files: readonly Entry[]; specs: readonly Entry[]; tool: boolean; built: number; hash: string; online: string | null }): Behind | null {
  const names = o.tool ? NOTES : OTHER_NOTES;
  const notes = [...o.files.filter((f) => names.test(f.name)), ...o.specs.filter((f) => f.name.endsWith(".md"))];
  if (notes.some((f) => !f.isDir && f.mtime > o.built + TOGETHER_MS)) return "notes";
  return o.online !== null && o.online.trim() !== o.hash ? "online" : null;
}

/**
 * Typed into a session; the person presses Enter. `tool`: the project has `docs.py`. `url`: its page
 * is also published. Nothing is published that was not before.
 */
export function updateTask(dir: string, has: { tool: boolean; url: boolean }): string {
  if (!has.tool) return `Update this project's dashboard: ${dir}/${PAGE_FILE} is older than the notes in ${dir}. Bring it up to date the way this project builds it.`;
  if (!has.url) return `Update this project's dashboard. Run "python3 docs.py" in ${dir} and fix what it says. Do not publish it.`;
  return `Update this project's dashboard. Run "python3 docs.py" in ${dir}, fix what it says, and update the artifact named in dashboard/artifact-url.txt with dashboard/index.html. Then run "python3 docs.py published" there.`;
}

/** Asks a session for a `.docs`, or for the page of one that has none. `guide` is the file Tether wrote. */
export function setUpTask(root: string, guide: string): string {
  return `Set up .docs for the project in ${root}: read ${guide} and follow it. Stop and ask me where it says so. Do not publish the page: Tether shows it from the file.`;
}

/** What the person agrees to before `setUpTask` is typed. `docs`: the project has a `.docs` already, in a shape of its own. */
export function setUpText(docs: boolean): string {
  return docs
    ? "This project has .docs, but neither a page nor the program that builds one from the notes.\n\nSetting that up changes the notes: they are written anew as five short files, and the old guides, logs and finished specs move to an archive folder in .docs. What was there is kept in a git history first. A project without a CLAUDE.md gets one that names the notes."
    : "This project has no .docs, so there is no page to show.\n\n.docs is a folder of short notes in the project: its goal, where it stands, what comes next and what was decided. Tether shows them as one page. A project without a CLAUDE.md gets one that names the notes.";
}

/** Files directly in `.docs` that changed after `since` (ms), newest first. */
export function changedSince<T extends Entry>(entries: readonly T[], since: number): T[] {
  return entries.filter((e) => !e.isDir && !e.name.startsWith(".") && e.mtime > since).sort((a, b) => b.mtime - a.mtime);
}
