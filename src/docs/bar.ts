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
import { askInFront, pageState, type PageState } from "./page";
import { DOCS, board, changedSince, mainCheckout, setUpTask, setUpText, statusFile, updateTask, upwards } from "./pure";
import { HERE } from "../platform";
import { lineOf, type At, type Entry } from "../ui/fit";
import { icon } from "../ui/icons";
import { openMenu, type MenuLine } from "../ui/menu";

const LS_SEEN = "tether.docs.seen";
const DAY_MS = 86_400_000;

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
export function openOnGithub(ctx: AppCtx, url: string, e: At): void {
  const all = parseApps(localStorage.getItem(LS_APPS)).filter((a) => a.app === "github");
  const go = (a: (typeof all)[number]) => ctx.emit("page-open", { configDir: "", name: entryName(a), url, site: entrySite(a)! });
  if (all.length < 2) return go(all[0] ?? { app: "github", account: "" });
  openMenu(e.clientX, e.clientY, all.map((a) => ({ label: entryName(a), action: () => go(a) })));
}

/**
 * Two lines about the project in front. `el`, above the file list, is for work on its files: the dev server, its
 * dashboard, what is new in `.docs`, where it stands. `links` are its pages on the web: the repository and the
 * person's own. Those stand at the foot of the sidebar with the apps, because that is the one place that is on
 * screen whatever the rest of the sidebar shows, and all that leads to the web is then in one place. They keep
 * a line of their own with the project's name: with the apps in one line, the apps would move at every other
 * project, and nobody would see which "GitHub" is meant.
 */
export function mountDocsBar(ctx: AppCtx): { el: HTMLElement; links: HTMLElement; update(ws: Workspace | null): void; /** The buttons of the project in front that the person made, and its server; null while there is none. */ project(): { name: string; all: Entry[]; more(): MenuLine[] } | null } {
  const files = lineOf("docs-bar", "More project buttons", () => []);
  const el = files.el;
  el.style.display = "none";
  const lead = h("span", { class: "docs-lead" }, "No project");
  const links = lineOf("docs-links", "More links of this project", () => (now ? linksMore(now) : []));
  links.set(lead, []);
  const dev = mountDev(ctx);
  let turn = 0;
  let folder = "";
  let lookedFor = "";

  const button = (label: string, title: string, open: (at: At) => void, cls = ""): Entry => ({
    el: h("button", { class: "ses-btn ses-small " + cls, type: "button", title }, label),
    label,
    open,
  });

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

  const pageButton = (f: Found, b: Button): Entry => ({
    ...button(b.name, b.url, () => ctx.emit("page-open", { configDir: "", name: b.name, url: b.url, site: siteOf(f.root, f.machine) }), "docs-page"),
    menu: () => {
      const list = row(f);
      const at = list.findIndex((x) => x.id === b.id);
      return [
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
      ];
    },
  });
  const addLink = (f: Found): Entry => {
    const el = h("button", { class: "ses-btn ses-small docs-add", type: "button", title: "Add a button for a web page of this project" }, icon("plus"), "Link");
    return { el, label: "Add a link...", open: () => edit(f, null) };
  };
  const linksMore = (f: Found, add = row(f).length > 0): MenuLine[] => [
    ...(add ? [{ label: "Add a link...", action: () => edit(f, null) }] : []),
    ...(old.length && f.machine === "local" ? [{ facts: [{ name: "Gone", text: old.join("\n") }] }, { label: "Remove the buttons of " + folders(old.length), action: () => void removeOld() }] : []),
  ];

  /** The session in front can make what is missing, when the person says so. */
  const offer = async (title: string, text: string, task: () => Promise<string>) => {
    const pick = await ctx.choose(text + "\n\nThe session in front can do it. The request is typed into its prompt, and you press Enter.", {
      title,
      choices: [{ id: "ask", label: "Ask the session in front", primary: true }],
    });
    if (pick !== "ask") return;
    try {
      await askInFront(ctx, await task());
    } catch (e) {
      ctx.toast("Could not ask for it: " + String(e), "error");
    }
  };
  /** As a new idea does it: the guide goes into Tether's own folder, and nothing in the project is touched. */
  const setUp = async (f: Found) => setUpTask(f.root, await api.ideaGuide());

  const missing = (label: string, title: string, run: () => void) => button(label, title, run, "docs-none");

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

  /** The project's own page, from its file. The published one only where there is no other. */
  const dashboardButton = (f: Found): Entry | null => {
    const { page = null, url = null, tool = false, behind = null } = f.page ?? {};
    // a folder that could not be looked at is not a page that is missing
    if (f.dir && !f.page) return null;
    switch (board({ dir: f.dir, page: page !== null, url: url !== null, none: f.none === true })) {
      case "page": {
        const old = behind === "notes";
        return button(old ? "Dashboard (old)" : "Dashboard", old ? "The notes changed after this page was built." : "Open this project's page", () => ctx.openFile(f.machine, page!.path), old ? "docs-old" : "");
      }
      case "online":
        return button("Dashboard", "Open the published page, under the account it belongs to", () => ctx.emit("artifact-open", { url: url! }));
      case "unbuilt":
        return missing("Dashboard", "The page of this project is not built yet", () => {
          if (f.machine !== "local") return ctx.toast("The page of this project is not built yet.", "hint");
          if (tool) void offer("No page yet", "This project has .docs, but its page is not built yet.", async () => updateTask(f.dir, { tool, url: false }));
          else void offer("No page yet", setUpText(true), () => setUp(f));
        });
      case "none":
        return missing("No .docs", "This project has no notes in .docs yet, so it has no page", () => {
          if (f.machine !== "local") return ctx.toast("This project has no .docs. Tether can ask for one only on " + HERE + ".", "hint");
          void offer("No .docs in " + basename(f.root), setUpText(false), () => setUp(f));
        });
      default:
        return null;
    }
  };

  let now: Found | null = null;
  let drawn = "";
  const name = (text: string, title = "") => {
    lead.textContent = text;
    lead.title = title;
  };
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
    const { status } = f;
    const dashboard = dashboardButton(f);
    el.style.display = ""; // first, so that it can be measured
    // Those that are used most come first: a narrow sidebar has the others under "⋯".
    files.set(null, [
      ...(f.machine === "local" ? [dev.button(f.root)] : []),
      ...(dashboard ? [dashboard] : []),
      ...(news.length
        ? [
            button(news.length + " changed", "Pages in .docs that changed since you last opened this list", (at) => {
              openMenu(at.clientX, at.clientY, news.slice(0, 20).map((n) => ({ label: n.name, action: () => ctx.openFile(f.machine, n.path) })));
              try {
                localStorage.setItem(LS_SEEN, JSON.stringify({ ...seenTimes(), [key]: Date.now() }));
              } catch {
                /* shown again next time */
              }
            }),
          ]
        : []),
      ...(status ? [button("Status", "Open " + status.path, () => ctx.openFile(f.machine, status.path))] : []),
    ]);
    name(basename(f.root), f.root);
    links.set(lead, [
      // Not "GitHub": that is the app in the line below, which starts at the person's own page.
      ...(f.github ? [button("Repo", "This project on " + APPS.github.name + ": " + f.github, (at) => openOnGithub(ctx, f.github!, at))] : []),
      ...buttons.map((b) => pageButton(f, b)),
      ...(buttons.length ? [] : [addLink(f)]),
    ]);
    ctx.emit("choices-moved", undefined);
  };

  // a button is not replaced under the pointer for nothing
  onOwn(() => {
    if (now && JSON.stringify(row(now)) !== drawn) draw(now);
  });

  return {
    el,
    links: links.el,
    project() {
      const f = now;
      if (!f) return null;
      return { name: basename(f.root), all: [...(f.machine === "local" ? [dev.entry(f.root)] : []), ...row(f).map((b) => pageButton(f, b))], more: () => linksMore(f, true) };
    },
    update(ws) {
      const asked = ++turn;
      const key = ws ? ws.machine + "|" + ws.root : "";
      if (key !== folder) {
        el.style.display = "none"; // never another project's buttons
        now = null;
        ctx.emit("choices-moved", undefined);
        links.set(lead, []);
        name(ws ? basename(ws.root) || ws.root : "No project", ws?.root);
      }
      folder = key;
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
