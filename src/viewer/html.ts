import DOMPurify from "dompurify";
import { openPath, openUrl } from "@tauri-apps/plugin-opener";
import { api } from "../api";
import { h, clear, dirname } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { createDual } from "./dual";
import { button, errText, refInside } from "./ui";
import { calmStyles, doctypeOf, fileIn, folderUrl, hasFrames, isHtmlDocument, inStyle, isStill, linkOf, onceHeard, pageFolder, roomFor, sheetWithFiles, wantsToRun, wrapHtml } from "./pure";
import { askInFront, pageState, type PageState } from "../docs/page";
import { projectPage, updateTask } from "../docs/pure";
import { IS_WINDOWS } from "../platform";

const NOT_LOADED = "Linked files are not loaded here. Use Open in browser for the whole page.";
const NO_FRAMES = "This page shows other pages in frames, which stay empty here. Use Open in browser for the whole page.";

/** One click opens one thing. */
const OPEN_INTERVAL_MS = 1000;

function dirUrl(localDir: string): string {
  try {
    return folderUrl(api.fileUrl("/"), localDir);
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

/** What is put into a still page in all, in letters. */
const CARRY_MAX = 32 * 1024 * 1024;

/**
 * Windows: puts the pictures, styles and fonts of a still page into the page. What a new frame asks for in its
 * first moment never reaches Tether there, and a still page has no script that could wait. Sound and film stay out.
 */
async function carry(root: HTMLElement, base: string, folder: string): Promise<void> {
  const room = roomFor(CARRY_MAX);
  const had = new Map<string, Promise<Blob | null>>();
  const read = (url: string | null): Promise<Blob | null> => {
    if (!url || room.left() <= 0) return Promise.resolve(null);
    let b = had.get(url);
    if (!b) {
      b = fetch(url)
        .then((r) => (r.ok && Number(r.headers.get("content-length") ?? 0) <= room.left() ? r.blob() : null))
        .catch(() => null);
      had.set(url, b);
    }
    return b;
  };
  const data = (from: string) => async (ref: string): Promise<string | null> => {
    const b = await read(fileIn(folder, from, ref));
    if (!b) return null;
    return room.take(
      await new Promise<string | null>((done) => {
        const r = new FileReader();
        r.onload = () => done(r.result as string);
        r.onerror = () => done(null);
        r.readAsDataURL(b);
      }),
    );
  };
  const here = data(base);
  for (const el of root.querySelectorAll("img[src], image")) {
    const name = ["src", "href", "xlink:href"].find((n) => el.hasAttribute(n));
    const got = name && (await here(el.getAttribute(name)!));
    if (!got) continue;
    el.setAttribute(name, got);
    // The other sizes of the same picture would be asked for instead.
    el.removeAttribute("srcset");
    el.closest("picture")?.querySelectorAll("source").forEach((s) => s.remove());
  }
  for (const el of root.querySelectorAll("style")) el.textContent = await sheetWithFiles(el.textContent ?? "", here);
  for (const el of root.querySelectorAll('[style*="url("]')) el.setAttribute("style", await sheetWithFiles(el.getAttribute("style")!, here));
  for (const el of root.querySelectorAll("link[href]")) {
    const url = fileIn(folder, base, el.getAttribute("href")!);
    const b = await read(url);
    const css = b && room.take(inStyle(await b.text()));
    if (!url || css === null) continue;
    const style = document.createElement("style");
    if (el.hasAttribute("media")) style.setAttribute("media", el.getAttribute("media")!);
    style.textContent = await sheetWithFiles(css, data(url));
    el.replaceWith(style);
  }
}

/**
 * The page without its scripts, handlers, frames and jumps to other pages. The policy of the frame
 * stops them as well; this also takes away what a policy says nothing about, such as a refresh.
 */
async function still(text: string, files: ((root: HTMLElement) => Promise<void>) | null): Promise<string> {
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
  await files?.(root);
  if (isHtmlDocument(text)) return doctypeOf(text) + root.outerHTML;
  return (root.querySelector("head")?.innerHTML ?? "") + (root.querySelector("body")?.innerHTML ?? "");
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

  /** The person said "Run this page", in this tab. Nothing in the file can say it. A project's own page needs no such word. */
  let running = false;
  // Links clicked in the preview, as its link script reports them.
  let frame: HTMLIFrameElement | null = null;
  let key = "";
  /** The page in the frame is a still one. */
  let isStillPage = false;
  /** The still page has loaded. */
  let settled = false;
  let lastOpen = 0;
  let turns = 0;
  const onMessage = (e: MessageEvent): void => {
    if (!frame || e.source !== frame.contentWindow) return;
    if (isStillPage && isStill(e.data, key)) {
      settled = true;
      return;
    }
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

  const runText = h("span", { class: "ed-banner-text" });
  const runBtn = button("Run this page", () => {
    running = !running;
    frame = null; // what the page before still says no longer counts
    dual.rerender();
  });
  const runNote = h("div", { class: "ed-banner ed-banner-ask ed-banner-note", style: { display: "none" } }, runText, runBtn);
  const note = h("div", null, runNote, here ? null : h("div", { class: "ed-banner ed-banner-note" }, NOT_LOADED), frames, line?.el);
  const paint = (text: string): void => {
    runNote.style.display = !project && (running || wantsToRun(text)) ? "" : "none";
    // A still page has no frames at all, and the line above says how to get the rest.
    frames.style.display = here && (project || running) && hasFrames(text, IS_WINDOWS || project !== null) ? "" : "none";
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
    onLoaded: () => line?.look(),
    actions: [
      button("Reload", () => dual.reload(), "Read the file again and render it"),
      button("Open in browser", openExternal, "Open with the default browser"),
      ...(line ? [line.online] : []),
    ],
    async render(text, el) {
      paint(text);
      const turn = ++turns;
      const dir = await getDir();
      const [base, folder] = [dirUrl(dir), dirUrl(here ? root : dir)];
      const f = h("iframe", { class: "ed-frame", title: host.name });
      const mode = project ? "page" : running ? "run" : "still";
      // Never with the app's origin: with it, a page could call Tether's commands.
      f.setAttribute("sandbox", mode === "run" ? "allow-scripts allow-popups allow-forms allow-modals" : "allow-scripts");
      f.setAttribute("referrerpolicy", "no-referrer");
      const mine = crypto.randomUUID();
      // of another machine only the page itself is here
      const shown = mode === "still" ? await still(text, IS_WINDOWS && here ? (r) => carry(r, base, folder) : null) : text;
      // Another one was asked for meanwhile, or the tab is closed.
      if (turn !== turns) return;
      const page = wrapHtml(shown, host.ctx.theme(), base, mine, mode, folder);
      f.srcdoc = IS_WINDOWS && mode !== "still" ? onceHeard(page, api.fileUrl("")) : page;
      f.addEventListener("load", () => {
        // The frame went to another page after all, and that one is not still: back to this one.
        if (frame === f && isStillPage && settled) dual.rerender();
      });
      clear(el);
      key = mine;
      isStillPage = mode === "still";
      settled = false;
      frame = f;
      el.append(f);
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
    turns++;
    disposeDual();
  };
  return dual;
}
