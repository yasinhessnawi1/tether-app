// A project's own page: where it is, whether it is behind the notes, and who may bring it up to date.
import { api, type DirEntry } from "../api";
import type { AppCtx } from "../ctx";
import { hasControlChars } from "../files/paths";
import { DASHBOARD_FILE, DOCS_TOOL, ONLINE_FILE, PAGE_FILE, artifactUrl, behind, type Behind } from "./pure";

/** A bigger page is not read only to compare it. */
const PAGE_MAX = 4 * 1024 * 1024;

export interface PageState {
  /** The built page; null when there is none. */
  page: { path: string; mtime: number } | null;
  /** Where it is published. */
  url: string | null;
  /** The project has `docs.py`. */
  tool: boolean;
  behind: Behind | null;
}

const text = (machine: string, path: string): Promise<string | null> => api.fsReadText(machine, path, 4096).then((t) => t.text, () => null);

/** The page of a `.docs`, whose list the caller has. Only reads. Rejects when its folder cannot be looked at. */
export async function pageState(machine: string, docs: string, files: readonly DirEntry[]): Promise<PageState> {
  const tool = files.some((f) => f.name === DOCS_TOOL);
  const built = files.some((f) => f.name === "dashboard") ? await api.fsList(machine, docs + "/dashboard") : [];
  const has = (file: string) => built.find((f) => !f.isDir && "dashboard/" + f.name === file);
  const at = has(PAGE_FILE);
  const url = has(DASHBOARD_FILE) ? await text(machine, docs + "/" + DASHBOARD_FILE).then((t) => (t === null ? null : artifactUrl(t))) : null;
  if (!at) return { page: null, url, tool, behind: null };
  const page = { path: docs + "/" + PAGE_FILE, mtime: at.mtime };
  // Elsewhere each look is a round trip: there the notes beside the page have to do.
  const local = machine === "local";
  const specs = local && files.some((f) => f.name === "specs") ? await api.fsList(machine, docs + "/specs").catch(() => []) : [];
  const online = local && tool && url && has(ONLINE_FILE) ? await text(machine, docs + "/" + ONLINE_FILE) : null;
  const hash = online === null ? null : await sum(machine, page.path).catch(() => null);
  return { page, url, tool, behind: behind({ files, specs, built: page.mtime, hash: hash ?? "", online: hash === null ? null : online }) };
}

/** What docs.py notes of a page it publishes; null when the page cannot be read whole. */
async function sum(machine: string, path: string): Promise<string | null> {
  const page = await api.fsReadText(machine, path, PAGE_MAX);
  if (page.truncated || page.lossy) return null;
  const bytes = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(page.text));
  return [...new Uint8Array(bytes)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

/** Types a task into the session in front; the person presses Enter. */
export function askInFront(ctx: AppCtx, task: string): void {
  // a line break in a folder's name would press it for them
  if (hasControlChars(task)) return ctx.toast("Not sent: the folder name contains control characters", "error");
  ctx.sendToClaude(task);
}
