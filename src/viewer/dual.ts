import { h, clear } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { createTextPane, type LoadInfo, type TextPane } from "./code";
import { errText, message, segmented } from "./ui";

export type DualMode = "Preview" | "Source";

export interface DualOpts {
  host: ViewerHost;
  previewClass: string;
  /** Fill `el` from the current text. May be async. */
  render(text: string, el: HTMLElement): void | Promise<void>;
  rerenderOnTheme?: boolean;
  /** Toolbar items placed after the Preview | Source toggle. */
  actions?: HTMLElement[];
  first?: DualMode;
  /** After the first load and after every reload from disk. */
  onLoaded?(info: LoadInfo): void;
  /** The file was saved or read again: anything derived from the old content is stale. */
  onChanged?(): void;
  /** One line shown above the preview and the source, or an element that is put there as it is. */
  note?: string | HTMLElement;
  /** Read this much of the file; 2 MB when left out. */
  maxBytes?: number;
}

export interface Dual extends Viewer {
  pane: TextPane;
  previewEl: HTMLElement;
  mode(): DualMode;
  rerender(): void;
  /** Show the file as it is on disk now; with unsaved edits, render those again. */
  reload(): void;
}

/** Shared shape of every "Preview | Source" viewer (markdown, html, csv, svg, json, notebook). */
export function createDual(o: DualOpts): Dual {
  const { host } = o;
  let mode: DualMode = o.first ?? "Preview";
  let loaded = false;
  let disposed = false;
  const previewEl = h("div", { class: "ed-preview " + o.previewClass });
  // Banners sit above both modes: in Preview the editor, and anything inside it, is hidden.
  const banners = h("div", { class: "ed-banners" });
  if (o.note) banners.append(typeof o.note === "string" ? h("div", { class: "ed-banner ed-banner-note" }, o.note) : o.note);

  const rerender = (): void => {
    if (disposed || !loaded) return;
    try {
      const r = o.render(pane.getText(), previewEl);
      if (r && typeof (r as Promise<void>).catch === "function") {
        (r as Promise<void>).catch((e) => showErr(e));
      }
    } catch (e) {
      showErr(e);
    }
  };
  const showErr = (e: unknown): void => {
    if (disposed) return;
    clear(previewEl);
    previewEl.append(message("Preview failed", errText(e)));
  };

  const apply = (): void => {
    previewEl.style.display = mode === "Preview" ? "" : "none";
    pane.el.style.display = mode === "Source" ? "" : "none";
    if (mode === "Source") {
      pane.measure();
      pane.focus();
    } else rerender();
  };

  const seg = segmented<DualMode>(["Preview", "Source"], mode, (v) => {
    mode = v;
    apply();
  });

  const pane = createTextPane(host, {
    banners,
    maxBytes: o.maxBytes,
    onLoaded: (_text, info) => {
      if (loaded) o.onChanged?.();
      loaded = true;
      o.onLoaded?.(info);
      if (mode === "Preview") rerender();
    },
    onSaved: () => {
      o.onChanged?.();
      if (mode === "Preview") rerender();
    },
    onError: () => {
      mode = "Source";
      seg.set(mode);
      previewEl.style.display = "none";
      pane.el.style.display = "";
    },
  });

  previewEl.append(h("div", { class: "ed-loading" }, "Loading…"));
  host.body.append(h("div", { class: "ed-dual" }, banners, h("div", { class: "ed-stack" }, previewEl, pane.el)));
  host.toolbar.append(seg.el, ...(o.actions ?? []));
  previewEl.style.display = mode === "Preview" ? "" : "none";
  pane.el.style.display = mode === "Source" ? "" : "none";

  const offTheme = o.rerenderOnTheme
    ? host.ctx.on("theme", () => {
        if (mode === "Preview") rerender();
      })
    : () => {};

  return {
    pane,
    previewEl,
    mode: () => mode,
    rerender,
    reload() {
      if (pane.isDirty()) rerender();
      else void pane.reload();
    },
    refresh: () => void pane.checkDisk(),
    save: () => void pane.save(),
    dispose() {
      disposed = true;
      offTheme();
      pane.dispose();
    },
    gotoLine(line) {
      mode = "Source";
      seg.set(mode);
      apply();
      pane.gotoLine(line);
    },
    shown() {
      if (mode === "Source") pane.measure();
    },
  };
}
