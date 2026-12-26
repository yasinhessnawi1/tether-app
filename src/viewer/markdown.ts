import MarkdownIt from "markdown-it";
import hljs from "highlight.js/lib/common";
import DOMPurify from "dompurify";
import taskLists from "markdown-it-task-lists";
import footnote from "markdown-it-footnote";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api } from "../api";
import { h, clear, basename, dirname } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { createDual } from "./dual";
import { button, errText, isExternalUrl, message, resolveRef } from "./ui";
import { exportMarkdownPdf } from "./pdf";
import {
  ID_PREFIX,
  IMAGE_EXT,
  MD_SANITIZE,
  attrFetches,
  extOf,
  frontMatterToFence,
  hasMath,
  heldBack,
  hostOf,
  isOwnHost,
  isSvgData,
  isWebSource,
  mermaidFetches,
  namesOwnHost,
  slug,
  stripBom,
} from "./pure";

/** A local copy of an image the document refers to. */
export interface LocalImage {
  path: string;
  /** Asset URL of `path`, with the file's mtime so a changed image is not served from the cache. */
  url: string;
}

export interface RenderOpts {
  machine: string;
  path: string;
  theme: "dark" | "light";
  /** Kept by one viewer between its renders, so an image is fetched once and not on every render. */
  images?: Map<string, Promise<LocalImage>>;
  /** Load pictures from the web, and draw diagrams that may. Only after the person asked for it: loading one tells its server. */
  web?: boolean;
  /** How many pictures from the web were left out, and how many diagrams. */
  onWeb?(pictures: number, diagrams: number): void;
}

/** A remote image larger than this is not downloaded for a preview. */
const IMAGE_MAX_BYTES = 20 * 1024 * 1024;
const IMAGE_CONCURRENCY = 4;

type MD = InstanceType<typeof MarkdownIt>;
let mdPlain: MD | null = null;
let mdMath: MD | null = null;
let mermaidSeq = 0;
const generation = new WeakMap<HTMLElement, number>();

/** The code as HTML with its words marked, or "" when the language is not known. */
export function highlightCode(code: string, lang: string): string {
  const l = (lang || "").trim().split(/\s+/)[0].toLowerCase();
  if (!l || l === "mermaid") return "";
  try {
    if (hljs.getLanguage(l)) return hljs.highlight(code, { language: l, ignoreIllegals: true }).value;
  } catch {
    /* fall through to plain escaping */
  }
  return "";
}

/** HTML of a file, without anything that runs. What would load something is still in it: see `cutWeb`. */
export function sanitized(html: string): DocumentFragment {
  return DOMPurify.sanitize(html, MD_SANITIZE as unknown as Parameters<typeof DOMPurify.sanitize>[1]) as unknown as DocumentFragment;
}

const MAY_FETCH = "[style],[fill],[stroke],[filter],[mask],[clip-path],[cursor],[marker],[marker-start],[marker-mid],[marker-end],[*|href]:not(a)";

/**
 * Take out what would load something from the web, and return how many pictures that were; a link
 * stands in for each. The fragment must be as the sanitizer made it: a picture loads as soon as it
 * becomes part of the page's document, also when it is not shown.
 */
export function cutWeb(root: ParentNode, web = false): number {
  root.querySelectorAll(MAY_FETCH).forEach((el) => {
    for (const a of Array.from(el.attributes)) {
      if (attrFetches(el.localName.toLowerCase(), a.name.toLowerCase(), a.value)) el.removeAttributeNode(a);
    }
  });
  let n = 0;
  root.querySelectorAll("img").forEach((img) => {
    const src = img.getAttribute("src") || "";
    if (!isWebSource(src) || (web && !isOwnHost(src))) return;
    n++;
    const text = img.getAttribute("alt") || basename(src.replace(/[?#].*$/, "")) || "picture";
    const title = "Picture on " + (hostOf(src) || "the web") + ", not loaded";
    img.replaceWith(
      img.closest("a") ? h("span", { class: "ed-web-img", title }, text) : h("a", { class: "ed-web-img", href: src.trim(), title }, text),
    );
  });
  return web ? 0 : n;
}

function build(katexPlugin?: any): MD {
  const md = new MarkdownIt({ html: true, linkify: true, typographer: false, highlight: highlightCode });
  // The other pictures inside a document are allowed as they come.
  const valid = md.validateLink;
  md.validateLink = (url) => valid(url) || isSvgData(url);
  try {
    md.use(taskLists, { enabled: false, label: false });
  } catch (e) {
    console.warn("task lists plugin", e);
  }
  try {
    md.use(footnote);
  } catch (e) {
    console.warn("footnote plugin", e);
  }
  if (katexPlugin) {
    try {
      md.use(katexPlugin, { throwOnError: false });
    } catch (e) {
      console.warn("katex plugin", e);
    }
  }
  return md;
}

async function getMd(text: string): Promise<MD> {
  if (!hasMath(text)) return (mdPlain ??= build());
  if (mdMath) return mdMath;
  try {
    const [mod] = await Promise.all([import("@vscode/markdown-it-katex"), import("katex/dist/katex.min.css")]);
    const m: any = mod;
    const plugin = typeof m.default === "function" ? m.default : (m.default?.default ?? m);
    mdMath = build(plugin);
    return mdMath;
  } catch (e) {
    console.warn("katex unavailable", e);
    return (mdPlain ??= build());
  }
}

/**
 * Take the local image references out of the fragment before it is attached (a relative `src`
 * would be requested from the app's own origin) and return the images to resolve afterwards.
 */
function detachImages(root: ParentNode, o: RenderOpts): HTMLImageElement[] {
  const dir = dirname(o.path);
  const out: HTMLImageElement[] = [];
  root.querySelectorAll("img").forEach((img) => {
    const src = img.getAttribute("src") || "";
    if (!src || src.startsWith("//") || (isExternalUrl(src) && !/^file:/i.test(src))) return;
    img.removeAttribute("src");
    const abs = resolveRef(dir, src);
    // Only image files are fetched: a reference to anything else is not worth a download.
    if (!IMAGE_EXT.has(extOf(basename(abs)))) {
      img.alt = (img.alt || src) + " (not an image file)";
      return;
    }
    img.dataset.ref = abs;
    out.push(img);
  });
  return out;
}

function localImage(o: RenderOpts, abs: string): Promise<LocalImage> {
  const cached = o.images?.get(abs);
  if (cached) return cached;
  const p = (async (): Promise<LocalImage> => {
    const path = await api.fsLocalPath(o.machine, abs, IMAGE_MAX_BYTES);
    let v = 0;
    try {
      v = (await api.fsStat("local", path)).mtimeMs;
    } catch {
      /* no cache-buster */
    }
    return { path, url: api.fileUrl(path) + (v ? "?v=" + v : "") };
  })();
  if (o.images) {
    const images = o.images;
    images.set(abs, p);
    // A failure is not remembered: the file may exist the next time.
    p.catch(() => {
      if (images.get(abs) === p) images.delete(abs);
    });
  }
  return p;
}

/** Resolve the images a few at a time; an ssh server limits the sessions on one connection. */
async function resolveImages(imgs: HTMLImageElement[], o: RenderOpts, live: () => boolean): Promise<void> {
  let next = 0;
  const worker = async (): Promise<void> => {
    while (next < imgs.length && live()) {
      const img = imgs[next++];
      const abs = img.dataset.ref || "";
      try {
        const local = await localImage(o, abs);
        img.dataset.localPath = local.path;
        img.src = local.url;
      } catch (e) {
        img.alt = (img.alt || basename(abs)) + " (not found)";
        img.title = errText(e);
      }
    }
  };
  await Promise.all(Array.from({ length: Math.min(IMAGE_CONCURRENCY, imgs.length) }, worker));
}

function readEntities(text: string): string {
  const el = document.createElement("textarea");
  el.innerHTML = text.replace(/</g, "&lt;");
  return el.value;
}

async function renderMermaid(container: HTMLElement, theme: "dark" | "light", gen: number, web = false): Promise<void> {
  const blocks = Array.from(container.querySelectorAll<HTMLElement>("pre > code.language-mermaid"));
  if (!blocks.length) return;
  let mermaid: any;
  try {
    mermaid = (await import("mermaid")).default;
    mermaid.initialize({
      startOnLoad: false,
      theme: theme === "dark" ? "dark" : "default",
      securityLevel: "strict",
      // What a diagram may not change about itself: the usual list, and what goes into its styles as it is.
      secure: [
        "secure", "securityLevel", "startOnLoad", "maxTextSize", "suppressErrorRendering", "maxEdges",
        "themeCSS", "fontFamily", "altFontFamily", "dompurifyConfig",
      ],
      fontFamily: "-apple-system, BlinkMacSystemFont, 'Segoe UI', Helvetica, Arial, sans-serif",
    });
  } catch (e) {
    console.warn("mermaid unavailable", e);
    return;
  }
  for (const code of blocks) {
    if (generation.get(container) !== gen) return;
    const pre = code.parentElement;
    if (!pre) continue;
    const source = code.textContent || "";
    if (web ? namesOwnHost(source, readEntities) : mermaidFetches(source)) {
      pre.classList.add("ed-mermaid-off");
      pre.title = web ? "Not drawn: it may name an address of Tether itself" : "Not drawn: it may load something from outside this file";
      continue;
    }
    const id = "ed-mmd-" + ++mermaidSeq;
    // What mermaid leaves in the page while measuring. Removed before the result is inserted:
    // the drawn svg carries the same id, and removing by id afterwards would delete the diagram.
    const sweep = (): void => {
      document.getElementById(id)?.remove();
      document.getElementById("d" + id)?.remove();
    };
    try {
      const { svg } = await mermaid.render(id, source);
      sweep();
      if (generation.get(container) !== gen) return;
      // In a template nothing loads yet, so an address that got through is still cut out here.
      const drawn = document.createElement("template");
      drawn.innerHTML = svg;
      if (!web) cutWeb(drawn.content);
      pre.replaceWith(h("div", { class: "ed-mermaid" }, drawn.content));
    } catch (e) {
      sweep();
      pre.classList.add("ed-mermaid-error");
      pre.title = "Mermaid: " + errText(e);
    }
  }
}

/**
 * Render markdown into `container`: sanitized HTML first, then mermaid diagrams, with local images
 * filled in as they arrive. The promise settles when the images are resolved, which the PDF export
 * waits for.
 */
export async function renderMarkdownInto(container: HTMLElement, text: string, o: RenderOpts): Promise<void> {
  const gen = (generation.get(container) ?? 0) + 1;
  generation.set(container, gen);
  const live = (): boolean => generation.get(container) === gen;
  // The BOM is dropped for rendering only; the editor keeps it, so a save does not change the file.
  const source = stripBom(text);
  const md = await getMd(source);
  const raw = md.render(frontMatterToFence(source));
  const frag = sanitized(raw);
  // These two come first: moving a picture into an element of ours would already load it.
  const left = cutWeb(frag, o.web);
  const undrawn = o.web
    ? 0
    : Array.from(frag.querySelectorAll("pre > code.language-mermaid")).filter((c) => mermaidFetches(c.textContent || "")).length;
  const imgs = detachImages(frag, o);

  // Task lists need their checkboxes; no other input has a place in a document.
  frag.querySelectorAll("input").forEach((inp) => {
    if (inp.getAttribute("type") !== "checkbox") inp.remove();
  });
  // Ids are namespaced like GitHub's, so a heading named "App" cannot pick up the app's own #app rules.
  // The sanitizer has already prefixed the ids that came from raw HTML and footnotes.
  const used = new Set<string>();
  frag.querySelectorAll("h1,h2,h3,h4,h5,h6").forEach((hd) => {
    if (hd.id) return;
    let s = slug(hd.textContent || "");
    if (!s) return;
    const base = s;
    let i = 1;
    while (used.has(s)) s = base + "-" + i++;
    used.add(s);
    hd.id = ID_PREFIX + s;
  });
  frag.querySelectorAll("table").forEach((t) => {
    if (t.parentElement?.classList.contains("ed-table-wrap")) return;
    const wrap = h("div", { class: "ed-table-wrap" });
    t.replaceWith(wrap);
    wrap.append(t);
  });
  if (!live()) return;
  o.onWeb?.(left, undrawn);
  const scroll = container.scrollTop;
  clear(container);
  container.append(h("article", { class: "ed-md" }, frag));
  container.scrollTop = scroll;
  const images = resolveImages(imgs, o, live);
  await renderMermaid(container, o.theme, gen, o.web);
  await images;
}

/** Render a file that is one mermaid diagram (.mmd, .mermaid). `web`: also when it may load something. */
export async function renderMermaidInto(container: HTMLElement, text: string, theme: "dark" | "light", web: boolean): Promise<void> {
  const gen = (generation.get(container) ?? 0) + 1;
  generation.set(container, gen);
  const code = h("code", { class: "language-mermaid" }, text);
  const pre = h("pre", null, code);
  clear(container);
  container.append(h("article", { class: "ed-md" }, pre));
  await renderMermaid(container, theme, gen, web);
  if (generation.get(container) === gen && pre.classList.contains("ed-mermaid-error")) container.prepend(message("The diagram could not be drawn", pre.title));
}

export function installLinks(container: HTMLElement, host: ViewerHost): void {
  container.addEventListener("click", (ev) => {
    const a = (ev.target as HTMLElement | null)?.closest?.("a");
    if (!a || !container.contains(a)) return;
    // the second in a diagram
    const href = a.getAttribute("href") || a.getAttribute("xlink:href") || "";
    ev.preventDefault();
    if (!href) return;
    if (href.startsWith("#")) {
      let id = href.slice(1);
      try {
        id = decodeURIComponent(id);
      } catch {
        /* keep */
      }
      const named = Array.from(container.querySelectorAll<HTMLElement>("[id], a[name]"));
      const find = (want: string) => named.find((n) => n.id === want || n.getAttribute("name") === want);
      (find(ID_PREFIX + id) ?? find(id))?.scrollIntoView({ block: "start" });
      return;
    }
    if (isExternalUrl(href) || href.startsWith("//")) {
      const url = href.startsWith("//") ? "https:" + href : href;
      if (/^(https?|mailto):/i.test(url)) {
        openUrl(url).catch((e) => host.ctx.toast("Could not open link: " + errText(e), "error"));
      }
      return;
    }
    const lineM = /#L(\d+)/.exec(href);
    const target = resolveRef(dirname(host.path), href);
    if (target) host.ctx.openFile(host.machine, target, lineM ? { line: Number(lineM[1]) } : undefined);
  });
}

/** The line that says what is held back, with the button for it. The answer counts for one tab. */
function createWebNote(rerender: () => void): { el: HTMLElement; asked(): boolean; say(pictures: number, diagrams: number): void } {
  let asked = false;
  const text = h("span", { class: "ed-banner-text" });
  const load = button(
    "Load",
    () => {
      asked = true;
      rerender();
    },
    "In this tab only. The servers see that you do",
  );
  const el = h("div", { class: "ed-banner ed-banner-ask ed-banner-note", style: { display: "none" } }, text, load);
  return {
    el,
    asked: () => asked,
    say(pictures, diagrams) {
      text.textContent = heldBack(pictures, diagrams);
      load.textContent = pictures ? (diagrams ? "Load and draw" : "Load") : "Draw";
      el.style.display = pictures || diagrams ? "" : "none";
    },
  };
}

export function createMarkdownViewer(host: ViewerHost): Viewer {
  let exporting = false;
  /** False until the file is loaded, and for a file that is only partly loaded. */
  let exportable = false;
  const images = new Map<string, Promise<LocalImage>>();
  const paint = (): void => {
    exportBtn.disabled = exporting || !exportable;
    exportBtn.textContent = exporting ? "Saving…" : "Save as PDF";
    host.ctx.emit("menu-moved", undefined);
  };
  const canExport = () => !exporting && exportable;
  const exportBtn = button(
    "Save as PDF",
    () => {
      if (!canExport()) return;
      exporting = true;
      paint();
      exportMarkdownPdf(host.ctx, host.machine, host.path, dual.pane.getText())
        .catch((e) => host.ctx.toast("The PDF could not be saved: " + errText(e), "error"))
        .finally(() => {
          exporting = false;
          paint();
        });
    },
    "Save this document as a PDF",
  );
  exportBtn.disabled = true;
  const web = createWebNote(() => dual.rerender());
  const dual = createDual({
    host,
    previewClass: "ed-md-scroll",
    rerenderOnTheme: true,
    actions: [exportBtn],
    note: web.el,
    onLoaded: (info) => {
      exportable = !info.truncated;
      exportBtn.title = info.truncated
        ? "Only the beginning of this file is loaded, so it cannot be saved as a PDF"
        : "Save this document as a PDF";
      paint();
    },
    onChanged: () => images.clear(),
    render: (text, el) =>
      renderMarkdownInto(el, text, {
        machine: host.machine,
        path: host.path,
        theme: host.ctx.theme(),
        images,
        web: web.asked(),
        onWeb: web.say,
      }),
  });
  installLinks(dual.previewEl, host);
  return {
    ...dual,
    pdf: () => (canExport() ? () => exportBtn.click() : null),
    refresh() {
      // Coming back to the tab: the next render looks at the images again.
      images.clear();
      dual.refresh?.();
    },
  };
}

export function createMermaidViewer(host: ViewerHost): Viewer {
  const web = createWebNote(() => dual.rerender());
  const dual = createDual({
    host,
    previewClass: "ed-md-scroll",
    rerenderOnTheme: true,
    note: web.el,
    render(text, el) {
      web.say(0, !web.asked() && mermaidFetches(text) ? 1 : 0);
      return renderMermaidInto(el, text, host.ctx.theme(), web.asked());
    },
  });
  installLinks(dual.previewEl, host);
  return dual;
}
