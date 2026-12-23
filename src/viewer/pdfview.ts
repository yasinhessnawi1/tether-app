import { openPath } from "@tauri-apps/plugin-opener";
import { api, type FileStat } from "../api";
import { h, clear } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { button, errText, message } from "./ui";
import { isPdfMagic } from "./pure";
import { reloadOnChange, statOf, versionQuery } from "./disk";

/**
 * True when the local file starts with the PDF magic. The name alone must not decide: a file
 * named x.pdf that holds HTML would be served as text/html and run as a page in the frame.
 */
async function isPdf(localPath: string): Promise<boolean> {
  try {
    return isPdfMagic((await api.fsReadText("local", localPath, 5)).text);
  } catch (e) {
    // BINARY: a NUL in the first bytes, so not "%PDF-".
    if (errText(e) === "BINARY") return false;
    throw e;
  }
}

export function createPdfViewer(host: ViewerHost): Viewer {
  const el = h("div", { class: "ed-preview ed-pdf" }, h("div", { class: "ed-loading" }, "Loading…"));
  host.body.append(el);
  let local: string | null = null;
  let disposed = false;
  host.toolbar.append(
    button("Open with default app", () => {
      if (local) openPath(local).catch((e) => host.ctx.toast("Could not open: " + errText(e), "error"));
    }),
  );
  const shown = (async (): Promise<FileStat | null> => {
    const [p, st] = await Promise.all([api.fsLocalPath(host.machine, host.path), statOf(host)]);
    const pdf = await isPdf(p);
    if (disposed) return st;
    if (!pdf) {
      // No frame is ever created for it.
      host.showBinary();
      return st;
    }
    local = p;
    clear(el);
    el.append(h("iframe", { class: "ed-frame", title: host.name, src: api.fileUrl(p) + versionQuery(st) }));
    return st;
  })().catch((e) => {
    if (!disposed) {
      clear(el);
      el.append(message("Could not open " + host.name, errText(e)));
    }
    return null;
  });
  return {
    dispose() {
      disposed = true;
    },
    refresh: reloadOnChange(host, shown),
  };
}
