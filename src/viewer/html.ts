import { openPath, openUrl } from "@tauri-apps/plugin-opener";
import { api } from "../api";
import { h, clear, dirname } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { createDual } from "./dual";
import { button, errText } from "./ui";
import { OPEN_MESSAGE_KEY, isWebLink, wrapHtml } from "./pure";

/** A page that posts links by script must not open one browser tab after another. */
const OPEN_INTERVAL_MS = 1000;

/** A directory URL that relative references can resolve against (asset protocol, one segment per folder). */
function dirUrl(localDir: string): string {
  try {
    const root = api.fileUrl("/").replace(/%2F$/i, "/");
    const segs = localDir.split("/").map((s) => encodeURIComponent(s));
    return root + segs.join("/") + "/";
  } catch {
    return "file://" + encodeURI(localDir) + "/";
  }
}

export function createHtmlViewer(host: ViewerHost): Viewer {
  let localDir: Promise<string> | null = null;
  const getDir = (): Promise<string> =>
    (localDir ??= api
      .fsLocalPath(host.machine, host.path)
      .then((p) => dirname(p))
      .catch(() => dirname(host.path)));

  const openExternal = (): void => {
    api
      .fsLocalPath(host.machine, host.path)
      .then((p) => openPath(p))
      .catch((e) => host.ctx.toast("Could not open in browser: " + errText(e), "error"));
  };

  // Web links clicked in the preview, as its link script reports them.
  let frame: HTMLIFrameElement | null = null;
  let lastOpen = 0;
  const onMessage = (e: MessageEvent): void => {
    if (!frame || e.source !== frame.contentWindow) return;
    const url: unknown = (e.data as Record<string, unknown> | null)?.[OPEN_MESSAGE_KEY];
    if (!isWebLink(url)) return;
    const now = Date.now();
    if (now - lastOpen < OPEN_INTERVAL_MS) return;
    lastOpen = now;
    openUrl(url).catch((err) => host.ctx.toast("Could not open link: " + errText(err), "error"));
  };
  window.addEventListener("message", onMessage);

  const dual = createDual({
    host,
    previewClass: "ed-html",
    // No re-render on a theme change: it would reload the page and lose its state.
    // Only the page itself is fetched from a remote machine, not the files beside it.
    note: host.machine === "local" ? undefined : "Linked files are not loaded here. Use Open in browser for the whole page.",
    actions: [
      button("Reload", () => dual.reload(), "Read the file again and render it"),
      button("Open in browser", openExternal, "Open with the default browser"),
    ],
    async render(text, el) {
      const dir = await getDir();
      const f = h("iframe", { class: "ed-frame", title: host.name });
      // Scripts run, but never with the app's origin.
      f.setAttribute("sandbox", "allow-scripts allow-popups allow-forms allow-modals");
      f.setAttribute("referrerpolicy", "no-referrer");
      f.srcdoc = wrapHtml(text, host.ctx.theme(), dirUrl(dir));
      clear(el);
      el.append(f);
      frame = f;
    },
  });
  const disposeDual = dual.dispose.bind(dual);
  dual.dispose = () => {
    window.removeEventListener("message", onMessage);
    frame = null;
    disposeDual();
  };
  return dual;
}
