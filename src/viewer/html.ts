import DOMPurify from "dompurify";
import { openPath, openUrl } from "@tauri-apps/plugin-opener";
import { api } from "../api";
import { h, clear, dirname } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { createDual } from "./dual";
import { button, errText, isExternalUrl, resolveRef } from "./ui";
import { FILE_MESSAGE_KEY, OPEN_MESSAGE_KEY, STILL_KEY, STILL_LOADED, calmStyles, doctypeOf, isHtmlDocument, isWebLink, wantsToRun, wrapHtml } from "./pure";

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

/**
 * The page without its scripts, handlers, frames and jumps to other pages. The policy of the frame
 * stops them as well; this also takes away what a policy says nothing about, such as a refresh.
 */
function still(text: string): string {
  const root = DOMPurify.sanitize(calmStyles(text), {
    WHOLE_DOCUMENT: true,
    RETURN_DOM: true,
    // The page is alone in its frame: its names cannot get in the way of ours.
    SANITIZE_DOM: false,
    ADD_TAGS: ["link", "use", "foreignobject"],
    ADD_ATTR: ["target"],
    FORBID_TAGS: ["base", "template"],
    HTML_INTEGRATION_POINTS: { foreignobject: true, "annotation-xml": true },
  }) as unknown as HTMLElement;
  root.querySelectorAll("link").forEach((l) => {
    if ((l.getAttribute("rel") || "").trim().toLowerCase() !== "stylesheet") l.remove();
  });
  if (isHtmlDocument(text)) return doctypeOf(text) + root.outerHTML;
  return (root.querySelector("head")?.innerHTML ?? "") + (root.querySelector("body")?.innerHTML ?? "");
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

  /** The person said "Run this page", in this tab. Nothing in the file can say it. */
  let running = false;
  // Links clicked in the preview, as its link script reports them.
  let frame: HTMLIFrameElement | null = null;
  /** The key of the still page in the frame; null while a page runs. */
  let key: string | null = null;
  /** The still page has loaded. */
  let settled = false;
  let lastOpen = 0;
  const onMessage = (e: MessageEvent): void => {
    if (!frame || e.source !== frame.contentWindow) return;
    const said = e.data as Record<string, unknown> | null;
    // Another page in the same frame does not know the key.
    if (key !== null && said?.[STILL_KEY] !== key) return;
    if (key !== null && said?.[STILL_LOADED]) {
      settled = true;
      return;
    }
    const url: unknown = said?.[OPEN_MESSAGE_KEY];
    // Only our own script runs in a still page, so there this was a click.
    const file: unknown = key === null ? null : said?.[FILE_MESSAGE_KEY];
    const isFile = typeof file === "string" && !!file && !isExternalUrl(file);
    if (!isFile && !isWebLink(url)) return;
    const now = Date.now();
    if (now - lastOpen < OPEN_INTERVAL_MS) return;
    lastOpen = now;
    if (isFile) host.ctx.openFile(host.machine, resolveRef(dirname(host.path), file));
    else openUrl(url as string).catch((err) => host.ctx.toast("Could not open link: " + errText(err), "error"));
  };
  window.addEventListener("message", onMessage);

  const runText = h("span", { class: "ed-banner-text" });
  const runBtn = button("Run this page", () => {
    running = !running;
    frame = null; // what the page before still says no longer counts
    dual.rerender();
  });
  const runNote = h("div", { class: "ed-banner ed-banner-ask ed-banner-note", style: { display: "none" } }, runText, runBtn);
  const note = h("div", null, runNote);
  if (host.machine !== "local") {
    note.append(h("div", { class: "ed-banner ed-banner-note" }, "Linked files are not loaded here. Use Open in browser for the whole page."));
  }
  const paint = (text: string): void => {
    runNote.style.display = running || wantsToRun(text) ? "" : "none";
    runText.textContent = running ? "This page is running." : "This page's scripts and the network are off.";
    runBtn.textContent = running ? "Stop" : "Run this page";
    runBtn.title = running ? "Show it still again" : "Runs its scripts and lets it use the network, in this tab only";
  };

  const dual = createDual({
    host,
    previewClass: "ed-html",
    // No re-render on a theme change: it would reload the page and lose its state.
    // Only the page itself is fetched from a remote machine, not the files beside it.
    note,
    actions: [
      button("Reload", () => dual.reload(), "Read the file again and render it"),
      button("Open in browser", openExternal, "Open with the default browser"),
    ],
    async render(text, el) {
      paint(text);
      const dir = await getDir();
      const f = h("iframe", { class: "ed-frame", title: host.name });
      // Never with the app's origin. Still, the only script is the one for the links.
      f.setAttribute("sandbox", running ? "allow-scripts allow-popups allow-forms allow-modals" : "allow-scripts");
      f.setAttribute("referrerpolicy", "no-referrer");
      const mine = running ? null : crypto.randomUUID();
      f.srcdoc =
        mine === null ? wrapHtml(text, host.ctx.theme(), dirUrl(dir)) : wrapHtml(still(text), host.ctx.theme(), dirUrl(dir), mine);
      f.addEventListener("load", () => {
        // The frame went to another page after all, and that one is not still: back to this one.
        if (frame === f && key !== null && settled) dual.rerender();
      });
      clear(el);
      key = mine;
      settled = false;
      frame = f;
      el.append(f);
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
