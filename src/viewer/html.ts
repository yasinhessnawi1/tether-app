import { openPath, openUrl } from "@tauri-apps/plugin-opener";
import { api } from "../api";
import { h, clear, dirname } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { createDual } from "./dual";
import { button, errText, refInside } from "./ui";
import { hasFrames, linkOf, pageFolder, wrapHtml } from "./pure";
import { askInFront, pageState, type PageState } from "../docs/page";
import { projectPage, updateTask } from "../docs/pure";
import { IS_WINDOWS } from "../platform";

const NOT_LOADED = "Linked files are not loaded here. Use Open in browser for the whole page.";
const NO_FRAMES = "This page shows other pages in frames, which stay empty here. Use Open in browser for the whole page.";

/** One click opens one thing. */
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
 * The line above a project's own page that says what is older than what, and the button to its published
 * copy. `look` reads the notes' times again; there is no timer.
 */
function projectLine(host: ViewerHost, docs: string): { el: HTMLElement; online: HTMLElement; look(): void } {
  const { ctx, machine } = host;
  const old = h("div", { class: "ed-banner ed-banner-ask", "data-behind": "" });
  old.style.display = "none";
  const el = h("div", null, old);
  let url: string | null = null;
  const online = button("Online copy", () => url && ctx.emit("artifact-open", { url }), "Open the published page, under the account it belongs to");
  online.style.display = "none";

  const draw = (s: PageState | null): void => {
    url = s?.url ?? null;
    online.style.display = url ? "" : "none";
    const behind = s?.behind ?? null;
    old.dataset.behind = behind ?? "";
    old.style.display = behind ? "" : "none";
    clear(old);
    if (!s || !behind) return;
    const [text, label] =
      behind === "notes"
        ? ["The notes changed after this page was built.", "Ask the session in front to update it"]
        : ["The copy online is older than this page.", "Ask the session in front to publish it"];
    old.append(h("span", { class: "ed-banner-text" }, text));
    // a session here can do nothing about the page of another machine
    if (machine === "local") {
      const ask = () => askInFront(ctx, updateTask(docs, { tool: s.tool, url: s.url !== null })).catch((e) => ctx.toast("Could not ask for it: " + errText(e), "error"));
      old.append(button(label, () => void ask()));
    }
  };

  let turn = 0;
  const look = (): void => {
    const mine = ++turn;
    api
      .fsList(machine, docs)
      .then((files) => pageState(machine, docs, files))
      .catch(() => null)
      .then((s) => {
        if (mine === turn) draw(s);
      });
  };
  return { el, online, look };
}

export function createHtmlViewer(host: ViewerHost): Viewer {
  // A project's own page is shown more strictly than a file somebody previews, and says when it is old.
  const project = projectPage(host.path);
  const line = project ? projectLine(host, project.docs) : null;
  const here = host.machine === "local";
  // Linked from another page, it may use the files and links of that one's folder, as it did in the browser.
  const root = project ? project.docs : pageFolder(host.path, host.root);
  const frames = h("div", { class: "ed-banner ed-banner-note" }, NO_FRAMES);
  frames.style.display = "none";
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

  // Links clicked in the preview, as its link script reports them.
  let frame: HTMLIFrameElement | null = null;
  let key = "";
  let lastOpen = 0;
  const onMessage = (e: MessageEvent): void => {
    if (!frame || e.source !== frame.contentWindow) return;
    const link = linkOf(e.data, key);
    if (!link) return;
    const now = Date.now();
    if (now - lastOpen < OPEN_INTERVAL_MS) return;
    lastOpen = now;
    if ("web" in link) {
      openUrl(link.web).catch((err) => host.ctx.toast("Could not open link: " + errText(err), "error"));
      return;
    }
    const to = refInside(root, dirname(host.path), link.file);
    if (to === null) host.ctx.toast("This link leads out of the folder, so it was not opened.", "error");
    else if (to !== host.path) host.ctx.openFile(host.machine, to, project ? undefined : { root });
  };
  window.addEventListener("message", onMessage);

  const dual = createDual({
    host,
    previewClass: "ed-html",
    // No re-render on a theme change: it would reload the page and lose its state.
    // Only the page itself is fetched from a remote machine, not the files beside it.
    note: h("div", null, here ? null : h("div", { class: "ed-banner ed-banner-note" }, NOT_LOADED), frames, line?.el),
    onLoaded: () => line?.look(),
    actions: [
      button("Reload", () => dual.reload(), "Read the file again and render it"),
      button("Open in browser", openExternal, "Open with the default browser"),
      ...(line ? [line.online] : []),
    ],
    async render(text, el) {
      const dir = await getDir();
      const f = h("iframe", { class: "ed-frame", title: host.name });
      // Scripts run, but never with the app's origin: with it, a page could call Tether's commands.
      f.setAttribute("sandbox", project ? "allow-scripts" : "allow-scripts allow-popups allow-forms allow-modals");
      f.setAttribute("referrerpolicy", "no-referrer");
      key = crypto.randomUUID();
      // of another machine only the page itself is here
      f.srcdoc = wrapHtml(text, host.ctx.theme(), dirUrl(dir), key, project !== null, dirUrl(here ? root : dir));
      frames.style.display = here && hasFrames(text, IS_WINDOWS || project !== null) ? "" : "none";
      clear(el);
      el.append(f);
      frame = f;
    },
  });
  if (line) {
    const refresh = dual.refresh;
    dual.refresh = () => {
      refresh?.();
      line.look();
    };
  }
  const disposeDual = dual.dispose.bind(dual);
  dual.dispose = () => {
    window.removeEventListener("message", onMessage);
    frame = null;
    disposeDual();
  };
  return dual;
}
