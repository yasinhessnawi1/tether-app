import { openPath } from "@tauri-apps/plugin-opener";
import { api, type FileStat } from "../api";
import { h, clear } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { button, errText, message } from "./ui";
import { reloadOnChange, statOf } from "./disk";
import { docxText, fitBlocks, type Block } from "./docxtext";

/** Most of a large document is pictures, which are not shown; still, the file is read whole. */
const MAX_BYTES = 20 * 1024 * 1024;

function drawn(b: Block): HTMLElement {
  switch (b.kind) {
    case "heading":
      return h(("h" + b.level) as "h1", { class: "ed-docx-text" }, b.text);
    case "item": {
      const p = h("p", { class: "ed-docx-text ed-docx-list" }, b.text);
      p.style.setProperty("--level", String(b.level));
      return p;
    }
    case "table": {
      const rows = b.rows.map((r) => h("tr", null, r.map((c) => h("td", { class: "ed-docx-text" }, c))));
      return h("div", { class: "ed-table-wrap" }, h("table", null, h("tbody", null, rows)));
    }
    default:
      return h("p", { class: "ed-docx-text" }, b.text);
  }
}

/** A Word document as plain text. What cannot be read as one gets the card. */
export function createDocxViewer(host: ViewerHost): Viewer {
  const el = h("div", { class: "ed-preview ed-md-scroll" }, h("div", { class: "ed-loading" }, "Loading…"));
  host.body.append(el);
  let disposed = false;
  const shown = (async (): Promise<FileStat | null> => {
    const st = await statOf(host);
    let local: string;
    try {
      if (st?.exists && st.size > MAX_BYTES) throw new Error("the document is too large");
      local = await api.fsLocalPath(host.machine, host.path, MAX_BYTES);
    } catch (e) {
      if (disposed) return st;
      if (st?.exists) host.showBinary();
      else {
        clear(el);
        el.append(message("Could not open " + host.name, errText(e)));
      }
      return st;
    }
    try {
      const res = await fetch(api.fileUrl(local));
      if (!res.ok) throw new Error("status " + res.status);
      const { blocks, cut } = fitBlocks(await docxText(new Uint8Array(await res.arrayBuffer())));
      if (disposed) return st;
      const open = button("Open with default app", () => {
        openPath(local).catch((e) => host.ctx.toast("Could not open: " + errText(e), "error"));
      });
      clear(el);
      el.append(
        h(
          "div",
          { class: "ed-banner ed-banner-note ed-docx-note" },
          h("span", { class: "ed-banner-text" }, "Only the text. Layout, pictures, numbering and comments are not shown."),
          open,
        ),
        blocks.length
          ? h("article", { class: "ed-md" }, blocks.map(drawn))
          : h("div", { class: "ed-loading" }, "There is no text in this document."),
      );
      if (cut) el.append(h("div", { class: "ed-csv-foot" }, "This document is too large to be shown whole: parts of its tables or its end are missing here."));
    } catch (e) {
      console.warn("docx", host.name, errText(e));
      if (!disposed) host.showBinary();
    }
    return st;
  })();
  return {
    dispose() {
      disposed = true;
    },
    refresh: reloadOnChange(host, shown),
  };
}
