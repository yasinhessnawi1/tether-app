import "./docs.css";
import { api, type DirEntry } from "../api";
import type { AppCtx, Workspace } from "../ctx";
import { basename, h } from "../dom";
import { APPS, entryName, entrySite, githubPage, parseApps } from "../apps/pure";
import { LS_APPS } from "../apps";
import { LS_DEV, mountDev, siteOf } from "./dev";
import { parseServers } from "./dev-pure";
import { openForm } from "./form";
import { webAddress } from "../remote/pure";
import { mine, onOwn, putOwn } from "../own";
import { NAME_MAX, edited, inRoots, localButtons, localRoots, mountOf, mountsIn, shifted, shownFor, twins, withoutKeys, type Button } from "./buttons";
import { DASHBOARD_FILE, DOCS, DOCS_TOOL, ONLINE_FILE, PAGE_FILE, artifactUrl, behind, changedSince, mainCheckout, statusFile, updateTask, upwards, type Behind } from "./pure";
import { HERE } from "../platform";

const LS_SEEN = "tether.docs.seen";
const DAY_MS = 86_400_000;

type Menu = (x: number, y: number, items: { label: string; action: () => void; disabled?: boolean }[]) => void;

interface Found {
  machine: string;
  /** The project's main folder: a worktree and a subfolder have its buttons too. */
  root: string;
  /** Empty when the project has no `.docs`. */
  dir: string;
  status: DirEntry | null;
  dashboard: string | null;
  files: DirEntry[];
  github?: string | null;
  behind?: Behind | null;
}

function seenTimes(): Record<string, number> {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(LS_SEEN) ?? "{}");
    return v && typeof v === "object" ? (v as Record<string, number>) : {};
  } catch {
    return {};
  }
}

/** The `.docs` of the project a folder belongs to. Only ever read. A worktree leads to its main checkout, which has all of it. */
export async function findProject(ws: Workspace): Promise<Found> {
  const { machine } = ws;
  // every look on another machine is a round trip: there only the folder itself is tried
  const dirs = machine === "local" ? upwards(ws.root, await api.fsHome(machine)) : [ws.root];
  let project: string | null = null;
  for (const root of dirs) {
    const git = await api.fsReadText(machine, root + "/.git", 4096).then((t) => mainCheckout(t.text), () => null);
    if (project === null) {
      const top = git !== null || (await api.fsList(machine, root + "/.git").then(() => true, () => false));
      if (top) project = git ?? root;
    }
    for (const base of git ? [git, root] : [root]) {
      const dir = base + "/" + DOCS;
      const files = await api.fsList(machine, dir).catch(() => null);
      if (!files) continue;
      const dashboard = await api.fsReadText(machine, dir + "/" + DASHBOARD_FILE, 4096).then((t) => artifactUrl(t.text), () => null);
      return { machine, root: project ?? base, dir, status: statusFile(files), dashboard, files };
    }
  }
  return { machine, root: project ?? ws.root, dir: "", status: null, dashboard: null, files: [] };
}

/** Whether the dashboard is behind the notes. Only on this computer: elsewhere each file is a round trip. */
async function freshness(f: Found): Promise<Behind | null> {
  if (f.machine !== "local" || !f.dashboard || !f.files.some((x) => x.name === DOCS_TOOL)) return null;
  const page = await api.fsReadText(f.machine, f.dir + "/" + PAGE_FILE, 4 * 1024 * 1024);
  if (page.truncated || page.lossy) return null;
  const sum = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(page.text));
  return behind({
    files: f.files,
    specs: await api.fsList(f.machine, f.dir + "/specs").catch(() => []),
    built: page.mtimeMs,
    hash: [...new Uint8Array(sum)].map((b) => b.toString(16).padStart(2, "0")).join(""),
    online: await api.fsReadText(f.machine, f.dir + "/" + ONLINE_FILE, 4096).then((t) => t.text, () => null),
  });
}

/** The buttons that belong to folders of this computer alone. Not known whether it shares them: it does. */
const ownButtons = async (): Promise<Button[]> => localButtons(mine().buttons, await api.ownAbout().then((a) => a.on, () => true));

/** The folders with buttons on this computer that are gone. One that cannot be looked at, or whose disk is away, is not. */
async function goneRoots(): Promise<string[]> {
  const missing = (path: string) => api.fsStat("local", path).then((s) => !s.exists, () => false);
  const mounts = await api.fsReadText("local", "/etc/fstab", 65_536).then((t) => mountsIn(t.text), () => []); // only Linux has it
  const gone = async (root: string) => {
    if (!(await missing(root))) return false;
    const disk = mountOf(root, mounts);
    // Without its disk the place for it is gone, or an empty folder.
    return disk === null || (await api.fsList("local", disk, 1).then((all) => all.length > 0, () => false));
  };
  const roots = localRoots(await ownButtons(), parseServers(localStorage.getItem(LS_DEV)));
  const is = await Promise.all(roots.map(gone));
  return roots.filter((_, i) => is[i]);
}

const folders = (n: number) => n + (n === 1 ? " folder that is gone" : " folders that are gone");

/** A page on GitHub, signed in as one of the GitHub accounts at the sidebar's foot. */
export function openOnGithub(ctx: AppCtx, showMenu: Menu, url: string, e: MouseEvent): void {
  const all = parseApps(localStorage.getItem(LS_APPS)).filter((a) => a.app === "github");
  const go = (a: (typeof all)[number]) => ctx.emit("page-open", { configDir: "", name: entryName(a), url, site: entrySite(a)! });
  if (all.length < 2) return go(all[0] ?? { app: "github", account: "" });
  showMenu(e.clientX, e.clientY, all.map((a) => ({ label: entryName(a), action: () => go(a) })));
}

/** One line above the file list: where the project stands, its dashboard, and what is new in `.docs`. */
export function mountDocsBar(ctx: AppCtx, showMenu: Menu): { el: HTMLElement; update(ws: Workspace | null): void } {
  const el = h("div", { class: "docs-bar" });
  el.style.display = "none";
  const dev = mountDev(ctx, showMenu);
  let turn = 0;
  let folder = "";
  let lookedFor = "";

  const button = (label: string, title: string, run: (e: MouseEvent) => void) => {
    const b = h("button", { class: "ses-btn ses-small", type: "button", title }, label);
    b.addEventListener("click", run);
    return b;
  };

  const place = (f: Found) => f.machine + "|" + f.root;
  const row = (f: Found) => shownFor(mine().buttons, place(f), f.github ?? null);
  const behindIt = (f: Found, b: Button) => twins(mine().buttons, place(f), f.github ?? null, b);
  const put = (list: Button[], quiet = false) => putOwn(list.map(({ id, ...value }) => ({ kind: "button", key: id, value, quiet })));
  const save = (f: Found, list: Button[]) => {
    put(list);
    if (now === f) draw(f);
  };

  const move = (f: Found, b: Button, by: -1 | 1) => save(f, shifted(mine().buttons, place(f), f.github ?? null, b.id, by));

  const edit = (f: Found, had: Button | null) =>
    openForm({
      title: had ? "Edit button" : "New button for " + basename(f.root),
      fields: [
        { label: "Name", value: had?.name ?? "", placeholder: "Prod", max: NAME_MAX },
        { label: "Address", value: had?.url ?? "", placeholder: "example.com or localhost:3000", mono: true },
      ],
      hint: "It opens as a tab. This project's pages share their sign-ins with each other, not with other projects or your Claude accounts.",
      ok: had ? "Save" : "Add",
      submit: ([name, address]) => {
        const url = webAddress(address);
        if (!name) return "Give the button a name.";
        if (!url) return "Use an https address, or a page on " + HERE + " such as localhost:3000.";
        if (had) save(f, edited(mine().buttons, place(f), f.github ?? null, had, { name, url }));
        else save(f, [{ id: crypto.randomUUID(), name, url, place: place(f), pos: Math.max(-1, ...row(f).map((b) => b.pos)) + 1, repo: f.github ?? null }]);
        return null;
      },
    });

  const pageButton = (f: Found, b: Button) => {
    const el = button(b.name, b.url, () => ctx.emit("page-open", { configDir: "", name: b.name, url: b.url, site: siteOf(f.root, f.machine) }));
    el.classList.add("docs-page");
    el.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      const list = row(f);
      const at = list.findIndex((x) => x.id === b.id);
      showMenu(e.clientX, e.clientY, [
        { label: "Edit...", action: () => edit(f, b) },
        { label: "Move left", disabled: at <= 0, action: () => move(f, b, -1) },
        { label: "Move right", disabled: at >= list.length - 1, action: () => move(f, b, 1) },
        {
          label: "Remove",
          action: () => {
            putOwn(behindIt(f, b).map((x) => ({ kind: "button", key: x.id, value: null })));
            if (now === f) draw(f);
          },
        },
      ]);
    });
    return el;
  };

  const dashboardButton = (f: Found, url: string) => {
    const open = () => ctx.emit("artifact-open", { url });
    if (!f.behind) return button("Dashboard", "Open this project's dashboard under the account it belongs to", open);
    const why = f.behind === "notes" ? "The notes changed after this page was built." : "A newer page is built, and the one online is older.";
    const b = button("Dashboard (old)", why, (e) => {
      const at = (e.currentTarget as HTMLElement).getBoundingClientRect();
      showMenu(at.left, at.bottom + 2, [
        { label: "Open it as it is", action: open },
        { label: "Ask the session in front to update it", action: () => ctx.sendToClaude(updateTask(f.dir)) },
      ]);
    });
    b.classList.add("docs-old");
    return b;
  };

  let old: string[] = [];
  /** Asked again at the click: a folder that came back keeps its buttons. */
  const removeOld = async () => {
    // Taken at once, and the button with it: a second click has nothing to do.
    const asked = old;
    old = [];
    if (!asked.length) return;
    redraw();
    const gone = (await goneRoots()).filter((r) => asked.includes(r));
    try {
      putOwn(inRoots(await ownButtons(), gone).map((b) => ({ kind: "button", key: b.id, value: null })));
      localStorage.setItem(LS_DEV, JSON.stringify(withoutKeys(parseServers(localStorage.getItem(LS_DEV)), gone)));
      ctx.toast(gone.length ? "Removed the buttons of " + folders(gone.length) + "." : "The folders are there again. Nothing was removed.");
    } catch (e) {
      ctx.toast("The buttons could not be removed: " + String(e), "error");
      old = gone;
    }
    redraw();
  };

  let now: Found | null = null;
  let drawn = "";
  /** What stands there, if anything does: between two projects it is hidden. */
  const redraw = () => {
    if (now && el.style.display !== "none") draw(now);
  };
  const draw = (f: Found) => {
    now = f;
    // Which repository these belong to: the same project on another computer then has them too.
    const { github } = f;
    if (github) put(mine().buttons.filter((b) => b.place === place(f) && b.repo !== github).map((b) => ({ ...b, repo: github })), true);
    const buttons = row(f);
    drawn = JSON.stringify(buttons);
    const key = f.machine + "|" + f.dir;
    const since = seenTimes()[key] ?? Date.now() - DAY_MS;
    const news = changedSince(f.files, since);
    const { status, dashboard } = f;
    el.replaceChildren(
      ...(status ? [button("Status", "Open " + status.path, () => ctx.openFile(f.machine, status.path))] : []),
      ...(dashboard ? [dashboardButton(f, dashboard)] : []),
      ...(news.length
        ? [
            button(news.length + " changed", "Pages in .docs that changed since you last opened this list", (e) => {
              const at = (e.currentTarget as HTMLElement).getBoundingClientRect();
              showMenu(at.left, at.bottom + 2, news.slice(0, 20).map((n) => ({ label: n.name, action: () => ctx.openFile(f.machine, n.path) })));
              try {
                localStorage.setItem(LS_SEEN, JSON.stringify({ ...seenTimes(), [key]: Date.now() }));
              } catch {
                /* shown again next time */
              }
            }),
          ]
        : []),
      ...(f.github ? [button(APPS.github.name, f.github, (e) => openOnGithub(ctx, showMenu, f.github!, e))] : []),
      ...(f.machine === "local" ? [dev.button(f.root)] : []),
      ...buttons.map((b) => pageButton(f, b)),
      button("+", "Add a button for a web page of this project", () => edit(f, null)),
      ...(old.length && f.machine === "local" ? [button("Remove " + old.length + " old", "The buttons of " + folders(old.length) + ":\n" + old.join("\n"), () => void removeOld())] : []),
    );
    el.style.display = "";
  };

  // a button is not replaced under the pointer for nothing
  onOwn(() => {
    if (now && JSON.stringify(row(now)) !== drawn) draw(now);
  });

  return {
    el,
    update(ws) {
      const asked = ++turn;
      const key = ws ? ws.machine + "|" + ws.root : "";
      if (key !== folder) {
        el.style.display = "none"; // never another project's buttons
        now = null;
      }
      folder = key;
      dev.stop();
      if (!ws) return;
      const all = async (): Promise<Found> => {
        const f = await findProject(ws);
        const github = await api.fsReadText(f.machine, f.root + "/.git/config", 65_536).then((t) => githubPage(t.text), () => null);
        return { ...f, github, behind: await freshness(f).catch(() => null) };
      };
      all().then(
        async (f) => {
          if (asked !== turn) return;
          draw(f);
          // once for each project that comes in front, not at every change of a file
          if (key === lookedFor || f.machine !== "local") return;
          lookedFor = key;
          const had = old.join();
          old = await goneRoots();
          if (old.join() !== had) redraw();
        },
        () => undefined, // without it the file list is what it was
      );
    },
  };
}
