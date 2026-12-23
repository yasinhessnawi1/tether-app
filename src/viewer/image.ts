import { api, type FileStat } from "../api";
import { h, clear } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { createDual } from "./dual";
import { errText, extOf, message } from "./ui";
import { reloadOnChange, statOf, versionQuery } from "./disk";

/** Show the file on disk. Resolves with the state of the file that is shown. */
async function renderImage(host: ViewerHost, el: HTMLElement): Promise<FileStat | null> {
  const [local, st] = await Promise.all([api.fsLocalPath(host.machine, host.path), statOf(host)]);
  const img = h("img", { class: "ed-img", alt: host.name });
  img.draggable = false;
  const info = h("div", { class: "ed-img-info" });
  const stage = h("div", { class: "ed-img-stage" }, img);
  img.addEventListener("load", () => {
    info.textContent = img.naturalWidth + " × " + img.naturalHeight;
  });
  img.addEventListener("error", () => {
    clear(el);
    el.append(message("Could not display " + host.name, "The image failed to load."));
  });
  img.addEventListener("click", () => {
    const on = stage.classList.toggle("is-zoom");
    img.title = on ? "Click to fit" : "Click for 100%";
  });
  img.title = "Click for 100%";
  img.src = api.fileUrl(local) + versionQuery(st);
  clear(el);
  el.append(stage, info);
  return st;
}

export function createImageViewer(host: ViewerHost): Viewer {
  if (extOf(host.name) === "svg") {
    // The preview shows the saved file; the editor's reload and save re-render it.
    return createDual({
      host,
      previewClass: "ed-imgpane",
      render: async (_text, el) => {
        await renderImage(host, el);
      },
    });
  }
  const el = h("div", { class: "ed-preview ed-imgpane" }, h("div", { class: "ed-loading" }, "Loading…"));
  host.body.append(el);
  const shown = renderImage(host, el).catch((e) => {
    clear(el);
    el.append(message("Could not open " + host.name, errText(e)));
    return null;
  });
  return { dispose() {}, refresh: reloadOnChange(host, shown) };
}
