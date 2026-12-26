import { openSearchPanel } from "@codemirror/search";
import { EditorView } from "@codemirror/view";
import { stepped } from "../commands";
import { machineName } from "../names";
import "./viewer.css";
import { icon } from "../ui/icons";
import type { AppCtx } from "../ctx";
import { h, clear, basename } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { createCodeViewer } from "./code";
import { createMarkdownViewer, createMermaidViewer } from "./markdown";
import { createImageViewer } from "./image";
import { createPdfViewer } from "./pdfview";
import { createHtmlViewer } from "./html";
import { createCsvViewer } from "./csv";
import { createJsonViewer } from "./json";
import { createNotebookViewer } from "./notebook";
import { createMediaViewer } from "./media";
import { createDocxViewer } from "./docx";
import { createBinaryViewer } from "./binary";
import { errText, message } from "./ui";
import { kindOf, type Kind } from "./pure";
import { mainKey } from "../platform";
import { projectPage } from "../docs/pure";

function makeViewer(kind: Kind, host: ViewerHost): Viewer {
  switch (kind) {
    case "markdown":
      return createMarkdownViewer(host);
    case "image":
      return createImageViewer(host);
    case "pdf":
      return createPdfViewer(host);
    case "html":
      return createHtmlViewer(host);
    case "csv":
      return createCsvViewer(host);
    case "mermaid":
      return createMermaidViewer(host);
    case "json":
      return createJsonViewer(host);
    case "notebook":
      return createNotebookViewer(host);
    case "audio":
    case "video":
      return createMediaViewer(host, kind);
    case "docx":
      return createDocxViewer(host);
    case "binary":
      return createBinaryViewer(host);
    default:
      return createCodeViewer(host);
  }
}

interface Tab {
  key: string;
  machine: string;
  path: string;
  name: string;
  root?: string;
  dirty: boolean;
  tabEl: HTMLElement;
  body: HTMLElement;
  toolbar: HTMLElement;
  viewer: Viewer | null;
}

export interface EditorArea {
  open(machine: string, path: string, opts?: { line?: number; root?: string }): Promise<void>;
  count(): number;
  /** Tabs with unsaved edits; the quit question names them. */
  dirtyCount(): number;
  /** The open files in their order, and which one is in front. */
  files(): { files: { machine: string; path: string; root?: string }[]; active: number };
  /** Close the active tab, asking first when it has unsaved edits. Resolves true when a tab was closed. */
  closeActive(): Promise<boolean>;
  /** The next file, or the one before, round and round. */
  step(by: 1 | -1): void;
  /** Finds in the text of the file in front; null when it shows none. */
  find(): (() => void) | null;
  /** Saves the file in front as a PDF; null when it cannot be. */
  pdf(): (() => void) | null;
  /** The keyboard goes to the file in front. */
  focus(): void;
}

let submitGuard = false;

export function mountEditorArea(el: HTMLElement, ctx: AppCtx): EditorArea {
  const tabs: Tab[] = [];
  let active: Tab | null = null;

  // The app has no forms. A form that gets past the Markdown sanitizer must not navigate the window.
  if (!submitGuard) {
    submitGuard = true;
    document.addEventListener("submit", (ev) => ev.preventDefault(), true);
  }

  const strip = h("div", { class: "ed-tabs", role: "tablist", "data-part": "editor", "data-agent": "free" });
  const tools = h("div", { class: "ed-tools" });
  const bar = h("div", { class: "ed-bar" }, strip, tools);
  const content = h("div", { class: "ed-content" });
  const empty = h("div", { class: "ed-empty" }, "No file open");
  const root = h("div", { class: "ed-root" }, bar, content);

  try {
    content.append(empty);
    clear(el);
    el.append(root);
    strip.addEventListener(
      "wheel",
      (ev) => {
        if (Math.abs(ev.deltaY) > Math.abs(ev.deltaX)) {
          strip.scrollLeft += ev.deltaY;
          ev.preventDefault();
        }
      },
      { passive: false },
    );
  } catch (e) {
    console.error("editor area mount failed", e);
  }

  const keyOf = (machine: string, path: string) => machine + "\u0000" + path;

  const emitCount = (): void => {
    try {
      ctx.emit("editor-tabs", tabs.length);
    } catch (e) {
      console.error(e);
    }
  };

  /** `look`: also check whether the tab's file changed on disk (one stat). */
  const activate = (tab: Tab | null, look = true): void => {
    active = tab;
    for (const t of tabs) {
      const on = t === tab;
      t.tabEl.classList.toggle("is-active", on);
      t.tabEl.setAttribute("aria-selected", on ? "true" : "false");
      t.body.style.display = on ? "" : "none";
      t.toolbar.style.display = on ? "" : "none";
    }
    empty.style.display = tabs.length ? "none" : "";
    bar.style.display = tabs.length ? "" : "none";
    ctx.emit("menu-moved", undefined);
    if (tab) {
      try {
        tab.tabEl.scrollIntoView({ block: "nearest", inline: "nearest" });
        tab.viewer?.shown?.();
        if (look) tab.viewer?.refresh?.();
      } catch (e) {
        console.warn(e);
      }
    }
  };

  const disposeViewer = (tab: Tab): void => {
    try {
      tab.viewer?.dispose();
    } catch (e) {
      console.warn("viewer dispose", e);
    }
    tab.viewer = null;
  };

  const setDirty = (tab: Tab, dirty: boolean): void => {
    if (tab.dirty === dirty) return;
    tab.dirty = dirty;
    tab.tabEl.classList.toggle("is-dirty", dirty);
  };

  const build = (tab: Tab, kind: Kind): void => {
    disposeViewer(tab);
    clear(tab.body);
    clear(tab.toolbar);
    setDirty(tab, false);
    const host: ViewerHost = {
      ctx,
      machine: tab.machine,
      path: tab.path,
      name: tab.name,
      root: tab.root,
      body: tab.body,
      toolbar: tab.toolbar,
      setDirty: (d) => setDirty(tab, d),
      showBinary: () => {
        if (tabs.includes(tab)) build(tab, "binary");
      },
      reload: () => {
        if (tabs.includes(tab)) build(tab, kindOf(tab.name));
      },
    };
    try {
      tab.viewer = makeViewer(kind, host);
    } catch (e) {
      console.error("viewer failed", e);
      clear(tab.body);
      tab.body.append(message("Could not open " + tab.name, errText(e)));
    }
  };

  const confirmClose = async (tab: Tab): Promise<boolean> => {
    if (!tab.dirty) return true;
    return ctx.confirm(tab.name + " has unsaved changes. Close it and lose them?", {
      title: "Unsaved changes",
      kind: "warning",
      okLabel: "Discard",
      cancelLabel: "Cancel",
    });
  };

  const close = async (tab: Tab): Promise<boolean> => {
    if (!(await confirmClose(tab))) return false;
    const i = tabs.indexOf(tab);
    if (i < 0) return false;
    tabs.splice(i, 1);
    disposeViewer(tab);
    tab.tabEl.remove();
    tab.body.remove();
    tab.toolbar.remove();
    if (active === tab) activate(tabs[Math.min(i, tabs.length - 1)] ?? null);
    else activate(active, false);
    emitCount();
    return true;
  };

  const create = (machine: string, path: string, root?: string): Tab => {
    const name = basename(path) || path;
    // every project's page has the same file name
    const project = projectPage(path);
    const closeBtn = h("button", { class: "ed-tab-close", type: "button", title: "Close", "aria-label": "Close", "data-agent": "each" }, icon("x"));
    const tabEl = h(
      "div",
      { class: "ed-tab", role: "tab", tabIndex: -1, title: machine === "local" ? path : machineName(machine) + ":" + path },
      h("span", { class: "ed-tab-name" }, project ? basename(project.root) + " dashboard" : name),
      h("span", { class: "ed-tab-dot", title: "Unsaved changes" }),
      closeBtn,
    );
    const tab: Tab = {
      key: keyOf(machine, path),
      machine,
      path,
      name,
      root,
      dirty: false,
      tabEl,
      body: h("div", { class: "ed-body" }),
      toolbar: h("div", { class: "ed-toolbar" }),
      viewer: null,
    };
    tabEl.addEventListener("click", () => activate(tab));
    tabEl.addEventListener("mousedown", (ev) => {
      if (ev.button === 1) ev.preventDefault();
    });
    tabEl.addEventListener("auxclick", (ev) => {
      if (ev.button === 1) {
        ev.preventDefault();
        void close(tab);
      }
    });
    closeBtn.addEventListener("click", (ev) => {
      ev.stopPropagation();
      void close(tab);
    });
    tabs.push(tab);
    strip.append(tabEl);
    content.append(tab.body);
    tools.append(tab.toolbar);
    return tab;
  };

  activate(null);

  // Cmd+S for the active tab when the editor itself does not have the focus (Preview mode). The
  // editor's own binding handles the key first and marks the event; keys typed in a terminal or
  // in another panel's field are not ours.
  window.addEventListener("keydown", (ev) => {
    if (ev.defaultPrevented || !mainKey(ev) || (ev.ctrlKey && ev.metaKey) || ev.altKey || ev.shiftKey || ev.key.toLowerCase() !== "s") return;
    const t = ev.target;
    const ours = t === document.body || t === document.documentElement || (t instanceof Node && root.contains(t));
    if (!ours || !active?.viewer?.save) return;
    ev.preventDefault();
    try {
      active.viewer.save();
    } catch (e) {
      console.error(e);
    }
  });

  // Claude may have rewritten the file while the window was in the background.
  window.addEventListener("focus", () => {
    try {
      active?.viewer?.refresh?.();
    } catch (e) {
      console.warn(e);
    }
  });

  const focus = (): void => {
    const text = active?.body.querySelector<HTMLElement>(".cm-content");
    // A picture or a read page takes no keys: its tab has them.
    (text?.offsetParent ? text : active?.tabEl)?.focus();
  };

  return {
    focus,
    find() {
      const text = active?.body.querySelector<HTMLElement>(".cm-editor");
      const view = text?.offsetParent ? EditorView.findFromDOM(text) : null;
      return view && (() => void openSearchPanel(view));
    },
    pdf: () => active?.viewer?.pdf?.() ?? null,
    step(by) {
      const next = tabs[stepped(tabs.length, active ? tabs.indexOf(active) : -1, by)];
      if (!next || next === active) return;
      activate(next);
      focus();
    },
    async open(machine, path, opts) {
      try {
        let tab = tabs.find((t) => t.key === keyOf(machine, path));
        if (!tab) {
          tab = create(machine, path, opts?.root);
          activate(tab);
          emitCount();
          build(tab, kindOf(tab.name));
        } else {
          activate(tab);
          // it was opened by itself, and now as a part of a bigger page
          if (opts?.root && tab.root !== opts.root && !tab.dirty) {
            tab.root = opts.root;
            build(tab, kindOf(tab.name));
          }
        }
        if (opts?.line != null && opts.line > 0) tab.viewer?.gotoLine?.(opts.line);
      } catch (e) {
        console.error("open failed", e);
        try {
          ctx.toast("Could not open " + path + ": " + errText(e), "error");
        } catch {
          /* ignore */
        }
      }
    },
    count: () => tabs.length,
    dirtyCount: () => tabs.filter((t) => t.dirty).length,
    files: () => ({ files: tabs.map(({ machine, path, root }) => ({ machine, path, root })), active: active ? tabs.indexOf(active) : -1 }),
    closeActive: async () => (active ? close(active) : false),
  };
}
