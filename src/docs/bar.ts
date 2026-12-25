import "./docs.css";
import { api, type DirEntry } from "../api";
import type { AppCtx, Workspace } from "../ctx";
import { basename, h } from "../dom";
import { APPS, entryName, entrySite, githubPage, parseApps } from "../apps/pure";
import { LS_APPS } from "../apps";
import { mountDev, siteOf } from "./dev";
import { openForm } from "./form";
import { webAddress } from "../remote/pure";
import { NAME_MAX, moveButton, parseButtons, putButton, type PageButton } from "./buttons";
import { askInFront, pageState, type PageState } from "./page";
import { DOCS, board, changedSince, mainCheckout, setUpTask, statusFile, updateTask, upwards } from "./pure";
import { HERE } from "../platform";

const LS_SEEN = "tether.docs.seen";
const LS_BUTTONS = "tether.project.pages";
const DAY_MS = 86_400_000;

type Menu = (x: number, y: number, items: { label: string; action: () => void; disabled?: boolean }[]) => void;

interface Found {
  machine: string;
  /** The project's main folder: a worktree and a subfolder have its buttons too. */
  root: string;
  /** Empty when the project has no `.docs`. */
  dir: string;
  status: DirEntry | null;
  files: DirEntry[];
  /** It is a repository: only there a missing `.docs` is worth a word. */
  repo: boolean;
  github?: string | null;
  /** Null when it could not be looked at. */
  page?: PageState | null;
  /** The project has no `.docs`, for certain. */
  none?: boolean;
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
      return { machine, root: project ?? base, dir, status: statusFile(files), files, repo: project !== null };
    }
  }
  return { machine, root: project ?? ws.root, dir: "", status: null, files: [], repo: project !== null };
}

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
  let shownFor = "";

  const button = (label: string, title: string, run: (e: MouseEvent) => void) => {
    const b = h("button", { class: "ses-btn ses-small", type: "button", title }, label);
    b.addEventListener("click", run);
    return b;
  };

  const all = () => parseButtons(localStorage.getItem(LS_BUTTONS));
  const save = (f: Found, change: (now: PageButton[]) => PageButton[]) => {
    const key = f.machine + "|" + f.root;
    const { [key]: had, ...rest } = all();
    const list = change(had ?? []);
    try {
      localStorage.setItem(LS_BUTTONS, JSON.stringify(list.length ? { ...rest, [key]: list } : rest));
    } catch (e) {
      ctx.toast("The button could not be saved: " + String(e), "error");
    }
    if (now === f) draw(f);
  };

  const edit = (f: Found, had: PageButton | null) =>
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
        save(f, (list) => putButton(list, { id: had?.id ?? crypto.randomUUID(), name, url }));
        return null;
      },
    });

  const pageButton = (f: Found, b: PageButton) => {
    const el = button(b.name, b.url, () => ctx.emit("page-open", { configDir: "", name: b.name, url: b.url, site: siteOf(f.root, f.machine) }));
    el.classList.add("docs-page");
    el.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      const list = all()[f.machine + "|" + f.root] ?? [];
      const at = list.findIndex((x) => x.id === b.id);
      showMenu(e.clientX, e.clientY, [
        { label: "Edit...", action: () => edit(f, b) },
        { label: "Move left", disabled: at <= 0, action: () => save(f, (l) => moveButton(l, b.id, -1)) },
        { label: "Move right", disabled: at >= list.length - 1, action: () => save(f, (l) => moveButton(l, b.id, 1)) },
        { label: "Remove", action: () => save(f, (l) => l.filter((x) => x.id !== b.id)) },
      ]);
    });
    return el;
  };

  /** The session in front can make what is missing, when the person says so. */
  const offer = async (title: string, text: string, task: () => Promise<string>) => {
    const pick = await ctx.choose(text + "\n\nThe session in front can make it. The request is typed into its prompt, and you press Enter.", {
      title,
      choices: [{ id: "ask", label: "Ask the session in front", primary: true }],
    });
    if (pick !== "ask") return;
    try {
      askInFront(ctx, await task());
    } catch (e) {
      ctx.toast("Could not ask for it: " + String(e), "error");
    }
  };
  /** As a new idea does it: the guide goes into Tether's own folder, and nothing in the project is touched. */
  const setUp = async (f: Found) => setUpTask(f.root, (await api.ideaPlace(f.root)).guide);

  const missing = (label: string, title: string, run: () => void) => {
    const b = button(label, title, run);
    b.classList.add("docs-none");
    return b;
  };

  /** The project's own page, from its file. The published one only where there is no other. */
  const dashboardButton = (f: Found): HTMLElement | null => {
    const { page = null, url = null, tool = false, behind = null } = f.page ?? {};
    // a folder that could not be looked at is not a page that is missing
    if (f.dir && !f.page) return null;
    switch (board({ dir: f.dir, page: page !== null, url: url !== null, none: f.none === true })) {
      case "page": {
        const old = behind === "notes";
        const b = button(old ? "Dashboard (old)" : "Dashboard", old ? "The notes changed after this page was built." : "Open this project's page", () => ctx.openFile(f.machine, page!.path));
        if (old) b.classList.add("docs-old");
        return b;
      }
      case "online":
        return button("Dashboard", "Open the published page, under the account it belongs to", () => ctx.emit("artifact-open", { url: url! }));
      case "unbuilt":
        return missing("Dashboard", "The page of this project is not built yet", () => {
          if (f.machine !== "local") return ctx.toast("The page of this project is not built yet.");
          void offer("No page yet", "This project has .docs, but its page is not built yet.", () => (tool ? Promise.resolve(updateTask(f.dir, { tool, url: false })) : setUp(f)));
        });
      case "none":
        return missing("No .docs", "This project has no notes in .docs yet, so it has no page", () => {
          if (f.machine !== "local") return ctx.toast("This project has no .docs. Tether can ask for one only on " + HERE + ".");
          void offer(
            "No .docs in " + basename(f.root),
            "This project has no .docs, so there is no page to show.\n\n.docs is a folder of short notes in the project: its goal, where it stands, what comes next and what was decided. Tether shows them as one page.",
            () => setUp(f),
          );
        });
      default:
        return null;
    }
  };

  let now: Found | null = null;
  const draw = (f: Found) => {
    now = f;
    const key = f.machine + "|" + f.dir;
    const since = seenTimes()[key] ?? Date.now() - DAY_MS;
    const news = changedSince(f.files, since);
    const { status } = f;
    const dashboard = dashboardButton(f);
    el.replaceChildren(
      ...(status ? [button("Status", "Open " + status.path, () => ctx.openFile(f.machine, status.path))] : []),
      ...(dashboard ? [dashboard] : []),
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
      ...(all()[f.machine + "|" + f.root] ?? []).map((b) => pageButton(f, b)),
      button("+", "Add a button for a web page of this project", () => edit(f, null)),
    );
    el.style.display = "";
  };

  return {
    el,
    update(ws) {
      const mine = ++turn;
      const key = ws ? ws.machine + "|" + ws.root : "";
      if (key !== shownFor) el.style.display = "none"; // never another project's buttons
      shownFor = key;
      dev.stop();
      if (!ws) return;
      const all = async (): Promise<Found> => {
        const f = await findProject(ws);
        const github = await api.fsReadText(f.machine, f.root + "/.git/config", 65_536).then((t) => githubPage(t.text), () => null);
        const page = f.dir ? await pageState(f.machine, f.dir, f.files).catch(() => null) : null;
        // "could not look" is an error here, never "there is none"
        const none = !f.dir && f.repo && (await api.fsStat(f.machine, f.root + "/" + DOCS).then((s) => !s.exists, () => false));
        return { ...f, github, page, none };
      };
      all().then(
        (f) => {
          if (mine === turn) draw(f);
        },
        () => undefined, // without it the file list is what it was
      );
    },
  };
}
