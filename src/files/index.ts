import { machineName } from "../names";
import "./files.css";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { api, FS_LIST_LIMIT } from "../api";
import type { DirEntry } from "../api";
import type { AppCtx, FileNotice, Workspace } from "../ctx";
import { h, clear, basename } from "../dom";
import { mountDocsBar } from "../docs/bar";
import { DOCS } from "../docs/pure";
import { capEntries, displayName, hasControlChars, mentionPath, relativeTo, sortEntries, unlisted, workspaceKey } from "./paths";
import { HERE } from "../platform";

interface TreeNode {
  entry: DirEntry;
  depth: number;
  children: TreeNode[] | null;
  /** the folder holds more entries than were listed */
  more: boolean;
  loading: boolean;
  error: string | null;
}

/** What the tree remembers about one workspace while another one is shown. */
interface TreeMemory {
  /** Expanded folders. A collapsed folder keeps its expanded subfolders here, so they come back with it. */
  expanded: Set<string>;
  scrollTop: number;
  selected: string | null;
}

/** The folder a Claude tab runs in; mentions are written relative to it. */
export interface ClaudeTarget {
  machine: string;
  cwd: string;
}

export type MenuItem = { label: string; action: () => void } | "sep";

const DIM_NAMES = new Set(["node_modules", "target", ".git", "dist"]);
const INDENT = 12;
/** A window that gets focus again refreshes the tree, but not more often than this. */
const FOCUS_REFRESH_GAP_MS = 3000;
const TREE_PATH_TYPE = "application/x-tether-path";

function errLine(e: unknown): string {
  const s = e instanceof Error ? e.message : typeof e === "string" ? e : JSON.stringify(e);
  return (s || "unknown error").trim();
}

let openMenu: HTMLElement | null = null;
function closeMenu(): void {
  if (openMenu) {
    openMenu.remove();
    openMenu = null;
  }
}

export function showMenu(x: number, y: number, items: MenuItem[]): void {
  closeMenu();
  const menu = h("div", { class: "ctxmenu" });
  for (const it of items) {
    if (it === "sep") {
      menu.appendChild(h("div", { class: "ctxmenu-sep" }));
      continue;
    }
    const b = h("button", { class: "ctxmenu-item", type: "button" }, it.label);
    b.addEventListener("click", () => {
      closeMenu();
      try {
        it.action();
      } catch {
        /* menu actions report their own errors */
      }
    });
    menu.appendChild(b);
  }
  menu.addEventListener("contextmenu", (e) => e.preventDefault());
  document.body.appendChild(menu);
  const r = menu.getBoundingClientRect();
  menu.style.left = Math.max(4, Math.min(x, window.innerWidth - r.width - 4)) + "px";
  menu.style.top = Math.max(4, Math.min(y, window.innerHeight - r.height - 4)) + "px";
  openMenu = menu;
}

let menuListeners = false;
function ensureMenuListeners(): void {
  if (menuListeners) return;
  menuListeners = true;
  window.addEventListener(
    "pointerdown",
    (e) => {
      if (openMenu && !(e.target instanceof Node && openMenu.contains(e.target))) closeMenu();
    },
    true,
  );
  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape") closeMenu();
  });
  window.addEventListener("blur", closeMenu);
  window.addEventListener("resize", closeMenu);
}

export function mountFileTree(
  el: HTMLElement,
  ctx: AppCtx,
): {
  setRoot(ws: Workspace): void;
  refresh(): void;
  /** The active Claude tab changed; null when there is none. */
  setClaudeTarget(target: ClaudeTarget | null): void;
  /** A message in place of the tree (the Remote tab's session is on no known machine); null takes it away. */
  setNotice(notice: FileNotice | null): void;
} {
  let ws: Workspace | null = null;
  let roots: TreeNode[] | null = null;
  let rootMore = false;
  let rootLoading = false;
  let rootError: string | null = null;
  let generation = 0;
  let lastLoadAt = 0;
  let claudeTarget: ClaudeTarget | null = null;
  /** A row is held down. A row that leaves the page between the press and the release gets no click. */
  let pressed = false;
  let renderPending = false;

  const memory = new Map<string, TreeMemory>();
  let mem: TreeMemory = { expanded: new Set(), scrollTop: 0, selected: null };
  /** Rows on screen by path, so a selection change touches two rows and not the whole list. */
  const rowEls = new Map<string, HTMLElement>();

  const headName = h("span", { class: "ft-head-name" });
  const headMachine = h("span", { class: "ft-head-machine" });
  const btnRefresh = h("button", { class: "icon-btn", type: "button", title: "Refresh" }, "↻");
  const btnTerm = h("button", { class: "icon-btn", type: "button", title: "Terminal here" }, ">_");
  const head = h("div", { class: "ft-head" }, headName, headMachine, btnRefresh, btnTerm);
  const list = h("div", { class: "ft-list", tabIndex: 0 });
  const empty = h("div", { class: "ft-empty" }, "Open a session to see its files");
  const noticeEl = h("div", { class: "ft-empty ft-notice" });
  noticeEl.style.display = "none";
  let notice: FileNotice | null = null;
  const docsBar = mountDocsBar(ctx, showMenu);
  const docsWrap = h("div", { class: "ft-docs" }, docsBar.el);
  const root = h("div", { class: "ft-root" }, head, docsWrap, list, empty, noticeEl);

  const isExpanded = (n: TreeNode): boolean => n.entry.isDir && mem.expanded.has(n.entry.path);

  const relPath = (p: string): string => (ws ? relativeTo(ws.root, p) ?? p : p);

  const copy = (text: string) => {
    navigator.clipboard.writeText(text).then(
      () => ctx.toast("Copied"),
      (e) => ctx.toast("Copy failed: " + errLine(e), "error"),
    );
  };

  const visible = (): TreeNode[] => {
    const out: TreeNode[] = [];
    const walk = (nodes: TreeNode[]) => {
      for (const n of nodes) {
        out.push(n);
        if (isExpanded(n) && n.children) walk(n.children);
      }
    };
    if (roots) walk(roots);
    return out;
  };

  const note = (depth: number, text: string, isError: boolean) =>
    h(
      "div",
      { class: "ft-note" + (isError ? " ft-error" : ""), style: { paddingLeft: 8 + depth * INDENT + 16 + "px" } },
      text,
    );

  const moreNote = (depth: number) =>
    note(depth, "More entries not shown (the first " + FS_LIST_LIMIT.toLocaleString("en-US") + " are listed)", false);

  const select = (path: string | null) => {
    if (mem.selected === path) return;
    if (mem.selected !== null) rowEls.get(mem.selected)?.classList.remove("is-selected");
    mem.selected = path;
    if (path !== null) rowEls.get(path)?.classList.add("is-selected");
  };

  const renderRow = (n: TreeNode): HTMLElement => {
    const e = n.entry;
    const docs = e.isDir && e.name === DOCS;
    const dim = !docs && (e.name.startsWith(".") || DIM_NAMES.has(e.name));
    const row = h(
      "div",
      {
        class:
          "ft-row" +
          (e.isDir ? " is-dir" : "") +
          (dim ? " is-dim" : "") +
          (docs ? " is-docs" : "") +
          (mem.selected === e.path ? " is-selected" : ""),
        style: { paddingLeft: 8 + n.depth * INDENT + "px" },
        title: displayName(e.path),
        "data-agent": "free",
      },
      h("span", { class: "ft-twist" }, e.isDir ? (isExpanded(n) ? "▾" : "▸") : ""),
      h("span", { class: "ft-name" }, displayName(e.name)),
    );
    row.draggable = true;
    row.dataset.path = e.path;
    row.addEventListener("dragstart", (ev) => {
      if (ev.dataTransfer) {
        ev.dataTransfer.setData("text/plain", e.path);
        // tells the terminal that this is a path of ours and not arbitrary dropped text
        ev.dataTransfer.setData(TREE_PATH_TYPE, e.path);
        ev.dataTransfer.effectAllowed = "copy";
      }
    });
    row.addEventListener("click", () => {
      select(e.path);
      activate(n);
    });
    row.addEventListener("contextmenu", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      select(e.path);
      showMenu(ev.clientX, ev.clientY, menuFor(n));
    });
    return row;
  };

  /** Rebuild the list. The scroll position is kept. */
  const render = () => {
    renderPending = pressed;
    if (pressed) return;
    noticeEl.style.display = notice ? "" : "none";
    docsWrap.style.display = notice || !ws ? "none" : "";
    if (notice) {
      head.style.display = "none";
      list.style.display = "none";
      empty.style.display = "none";
      return;
    }
    if (!ws) {
      head.style.display = "none";
      list.style.display = "none";
      empty.style.display = "";
      return;
    }
    head.style.display = "";
    list.style.display = "";
    empty.style.display = "none";
    headName.textContent = basename(ws.root) || ws.root;
    headName.title = ws.root;
    headMachine.textContent = machineName(ws.machine);
    headMachine.style.display = ws.machine === "local" ? "none" : "";

    const top = list.scrollTop;
    const frag = document.createDocumentFragment();
    rowEls.clear();
    if (rootError) frag.appendChild(note(0, rootError, true));
    if (rootLoading && !roots) frag.appendChild(note(0, "Loading…", false));
    if (roots) {
      if (roots.length === 0 && !rootError) frag.appendChild(note(0, "Empty folder", false));
      const walk = (nodes: TreeNode[]) => {
        for (const n of nodes) {
          const row = renderRow(n);
          rowEls.set(n.entry.path, row);
          frag.appendChild(row);
          if (!isExpanded(n)) continue;
          if (n.error) frag.appendChild(note(n.depth + 1, n.error, true));
          else if (n.loading && !n.children) frag.appendChild(note(n.depth + 1, "Loading…", false));
          else if (n.children && n.children.length === 0) frag.appendChild(note(n.depth + 1, "Empty", false));
          if (n.children) {
            walk(n.children);
            if (n.more) frag.appendChild(moreNote(n.depth + 1));
          }
        }
      };
      walk(roots);
      if (rootMore) frag.appendChild(moreNote(0));
    }
    clear(list);
    list.appendChild(frag);
    list.scrollTop = top;
  };

  /**
   * List one folder and, below it, every folder that is expanded. Touches nothing on
   * screen, so a refresh can swap the finished tree in with one render.
   * A subfolder that fails keeps its row and carries the error; only `path` itself rejects.
   */
  const buildLevel = async (
    machine: string,
    path: string,
    depth: number,
    expanded: ReadonlySet<string>,
  ): Promise<{ nodes: TreeNode[]; more: boolean }> => {
    const { entries, more } = capEntries(await api.fsList(machine, path, FS_LIST_LIMIT), FS_LIST_LIMIT);
    const nodes: TreeNode[] = sortEntries(entries).map((entry) => ({
      entry,
      depth,
      children: null,
      more: false,
      loading: false,
      error: null,
    }));
    await Promise.all(
      nodes
        .filter((n) => n.entry.isDir && expanded.has(n.entry.path))
        .map(async (n) => {
          try {
            const sub = await buildLevel(machine, n.entry.path, depth + 1, expanded);
            n.children = sub.nodes;
            n.more = sub.more;
          } catch (e) {
            n.error = errLine(e);
          }
        }),
    );
    return { nodes, more };
  };

  /** Load the workspace. `keep` leaves the tree that is on screen in place until the new one is complete. */
  const loadRoot = async (keep: boolean): Promise<void> => {
    if (!ws) {
      render();
      return;
    }
    const gen = ++generation;
    const { machine, root: path } = ws;
    const expanded = mem.expanded;
    lastLoadAt = Date.now();
    docsBar.update(ws);
    rootLoading = true;
    if (!keep) {
      roots = null;
      rootMore = false;
      rootError = null;
      render();
    }
    try {
      const built = await buildLevel(machine, path, 0, expanded);
      if (gen !== generation) return;
      roots = built.nodes;
      rootMore = built.more;
      rootError = null;
      rootLoading = false;
      render();
      if (!keep) list.scrollTop = mem.scrollTop;
      loadUnlisted();
    } catch (e) {
      if (gen !== generation) return;
      rootLoading = false;
      roots = null;
      rootMore = false;
      rootError = errLine(e);
      render();
    }
  };

  /** List one folder again. Its old rows stay until the answer is there, and its expanded subfolders stay open. */
  const loadNode = async (n: TreeNode): Promise<void> => {
    if (!ws) return;
    const gen = generation;
    n.loading = true;
    n.error = null;
    render();
    try {
      const built = await buildLevel(ws.machine, n.entry.path, n.depth + 1, mem.expanded);
      if (gen !== generation) return;
      n.children = built.nodes;
      n.more = built.more;
      n.loading = false;
    } catch (e) {
      if (gen !== generation) return;
      n.loading = false;
      n.children = null;
      n.more = false;
      n.error = errLine(e);
    }
    render();
    loadUnlisted();
  };

  /** A folder that was opened while the tree above it was read is not in what came. */
  const loadUnlisted = () => {
    for (const n of unlisted(roots ?? [], mem.expanded)) void loadNode(n);
  };

  const toggle = (n: TreeNode) => {
    if (!n.entry.isDir) return;
    if (mem.expanded.has(n.entry.path)) {
      mem.expanded.delete(n.entry.path);
      render();
      return;
    }
    mem.expanded.add(n.entry.path);
    // always from disk: what was listed before the folder was collapsed may be out of date
    if (!n.loading) void loadNode(n);
    else render();
  };

  const activate = (n: TreeNode) => {
    if (!ws) return;
    if (n.entry.isDir) toggle(n);
    else ctx.openFile(ws.machine, n.entry.path);
  };

  const refresh = () => {
    if (!ws) {
      render();
      return;
    }
    void loadRoot(roots !== null).catch(() => {});
  };

  const mention = (path: string) => {
    if (!ws) return;
    const p = mentionPath({ machine: ws.machine, path }, claudeTarget);
    // typed into the terminal as keystrokes: an Enter or Ctrl+C inside a name would act as one
    if (hasControlChars(p)) {
      ctx.toast("Not sent: the file name contains control characters", "error");
      return;
    }
    ctx.sendToClaude("@" + p + " ");
  };

  const download = async (machine: string, path: string): Promise<void> => {
    const name = basename(path).replace(/[\x00-\x1f\x7f-\x9f]/g, "_") || "download";
    try {
      const dest = await ctx.pickPath("save", { title: "Download " + name + " to " + HERE, defaultPath: name });
      if (!dest) return;
      ctx.toast("Downloading " + name + "…");
      await api.fsDownload(machine, path, dest);
      ctx.toast("Downloaded to " + dest);
    } catch (e) {
      ctx.toast("Download of " + name + " failed: " + errLine(e), "error");
    }
  };

  const menuFor = (n: TreeNode): MenuItem[] => {
    const cur = ws;
    if (!cur) return [];
    const e = n.entry;
    const items: MenuItem[] = [
      { label: e.isDir ? (isExpanded(n) ? "Collapse" : "Open") : "Open", action: () => activate(n) },
      { label: "Mention in Claude", action: () => mention(e.path) },
      "sep",
      { label: "Copy path", action: () => copy(e.path) },
      { label: "Copy relative path", action: () => copy(relPath(e.path)) },
    ];
    if (cur.machine === "local") {
      items.push({
        label: "Reveal in Finder",
        action: () => {
          revealItemInDir(e.path).catch((err) => ctx.toast("Reveal failed: " + errLine(err), "error"));
        },
      });
    } else if (!e.isDir) {
      items.push({ label: "Download to…", action: () => void download(cur.machine, e.path) });
    }
    items.push("sep");
    if (e.isDir) items.push({ label: "Open terminal here", action: () => ctx.openShell(cur.machine, e.path) });
    items.push({ label: "Refresh", action: refresh });
    return items;
  };

  const scrollToSelected = () => {
    if (mem.selected !== null) rowEls.get(mem.selected)?.scrollIntoView({ block: "nearest" });
  };

  try {
    ensureMenuListeners();
    btnRefresh.addEventListener("click", refresh);
    btnTerm.addEventListener("click", () => {
      if (ws) ctx.openShell(ws.machine, ws.root);
    });
    list.addEventListener("contextmenu", (ev) => {
      ev.preventDefault();
      const cur = ws;
      if (!cur) return;
      showMenu(ev.clientX, ev.clientY, [
        { label: "Open terminal here", action: () => ctx.openShell(cur.machine, cur.root) },
        { label: "Copy path", action: () => copy(cur.root) },
        "sep",
        { label: "Refresh", action: refresh },
      ]);
    });
    list.addEventListener("keydown", (ev) => {
      const rows = visible();
      if (rows.length === 0) return;
      const i = rows.findIndex((n) => n.entry.path === mem.selected);
      const cur = i >= 0 ? rows[i] : null;
      let handled = true;
      if (ev.key === "ArrowDown") select(rows[Math.min(rows.length - 1, i + 1)].entry.path);
      else if (ev.key === "ArrowUp") select(rows[Math.max(0, i - 1)].entry.path);
      else if (ev.key === "Enter" && cur) activate(cur);
      else if (ev.key === "ArrowRight" && cur && cur.entry.isDir && !isExpanded(cur)) toggle(cur);
      else if (ev.key === "ArrowLeft" && cur && cur.entry.isDir && isExpanded(cur)) toggle(cur);
      else handled = false;
      if (!handled) return;
      ev.preventDefault();
      scrollToSelected();
    });
    // As in the list of sessions: a press on the list itself is its scrollbar, which may never report the release.
    list.addEventListener("pointerdown", (ev) => {
      if (ev.target !== list) pressed = true;
    });
    const release = () => {
      pressed = false;
      if (renderPending) window.setTimeout(render, 40); // after the click
    };
    window.addEventListener("pointerup", release, true);
    window.addEventListener("pointercancel", release, true);
    window.addEventListener("blur", release);
    // A list that is not shown has no place: it says 0, and forgets where it was.
    const isShown = () => list.offsetParent !== null;
    list.addEventListener("scroll", () => {
      if (roots && isShown()) mem.scrollTop = list.scrollTop;
    });
    let was = false;
    new ResizeObserver(() => {
      if (isShown() && !was) list.scrollTop = mem.scrollTop;
      was = isShown();
    }).observe(list);
    // Claude creates and deletes files while the user is elsewhere. Local only: over ssh
    // every expanded folder is one remote command, so a remote tree is refreshed by hand.
    window.addEventListener("focus", () => {
      if (!ws || ws.machine !== "local" || rootLoading || document.hidden) return;
      if (Date.now() - lastLoadAt < FOCUS_REFRESH_GAP_MS) return;
      refresh();
    });
    clear(el);
    el.appendChild(root);
    render();
  } catch (e) {
    void api.log("error", "file tree mount: " + errLine(e)).catch(() => {});
  }

  return {
    setRoot(next: Workspace) {
      try {
        ws = { machine: next.machine, root: next.root };
        const key = workspaceKey(ws.machine, ws.root);
        let m = memory.get(key);
        if (!m) {
          m = { expanded: new Set(), scrollTop: 0, selected: null };
          memory.set(key, m);
        }
        mem = m;
        void loadRoot(false).catch(() => {});
      } catch (e) {
        rootError = errLine(e);
        render();
      }
    },
    refresh,
    setClaudeTarget(target) {
      claudeTarget = target ? { machine: target.machine, cwd: target.cwd } : null;
    },
    setNotice(next) {
      notice = next;
      clear(noticeEl);
      if (next) {
        const box = h("div", { class: "ft-notice-box" }, h("div", { class: "ft-notice-text" }, next.text));
        if (next.actions.length) {
          const row = h("div", { class: "ft-notice-actions" });
          for (const a of next.actions) {
            const b = h("button", { class: "ses-btn ses-small", type: "button" }, a.label);
            b.setAttribute("data-action", a.id);
            b.addEventListener("click", () => {
              try {
                a.run();
              } catch (e) {
                ctx.toast(errLine(e), "error");
              }
            });
            row.appendChild(b);
          }
          box.appendChild(row);
        }
        noticeEl.appendChild(box);
      }
      render();
    },
  };
}
