import { openPath } from "@tauri-apps/plugin-opener";
import { api } from "../api";
import type { AppCtx } from "../ctx";
import { h, basename, dirname, joinPath } from "../dom";
import { renderMarkdownInto } from "./markdown";
import { errText } from "./ui";
import { ID_PREFIX, inlineFontFaces, leftOut, printDocument, woff2Urls } from "./pure";

/** All pictures of one document together. They travel inside it, and the page is held in memory. */
const PICTURES_MAX_BYTES = 40 * 1024 * 1024;

/** Print stylesheet: light, independent of the app theme. The page size is in `printDocument`. */
const PRINT_CSS = `
*, *::before, *::after { box-sizing: border-box; }
html { -webkit-print-color-adjust: exact; print-color-adjust: exact; }
body {
  margin: 0; padding: 0; background: #ffffff; color: #111111;
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "Helvetica Neue", Helvetica, Arial, "Noto Sans", sans-serif;
  font-size: 11pt; line-height: 1.55; text-rendering: optimizeLegibility;
  -webkit-font-smoothing: antialiased; word-wrap: break-word; overflow-wrap: break-word;
}
@media screen { body { max-width: 178mm; margin: 0 auto; padding: 14mm 0; } }
article > *:first-child { margin-top: 0 !important; }
article > *:last-child { margin-bottom: 0 !important; }
h1, h2, h3, h4, h5, h6 {
  color: #000000; font-weight: 600; line-height: 1.25; margin: 1.5em 0 0.55em;
  page-break-after: avoid; break-after: avoid-page; page-break-inside: avoid; break-inside: avoid;
}
h1 { font-size: 22pt; margin-top: 0.9em; padding-bottom: 0.25em; border-bottom: 1px solid #d0d7de; letter-spacing: -0.01em; }
h2 { font-size: 16pt; padding-bottom: 0.2em; border-bottom: 1px solid #d8dee4; }
h3 { font-size: 13pt; }
h4 { font-size: 11.5pt; }
h5 { font-size: 11pt; }
h6 { font-size: 10.5pt; color: #57606a; }
p { margin: 0 0 0.8em; orphans: 3; widows: 3; }
a { color: #0550ae; text-decoration: none; }
a[href^="http"] { text-decoration: underline; text-decoration-color: #9cc0ee; text-underline-offset: 2px; }
strong { font-weight: 600; }
hr { border: 0; border-top: 1px solid #d0d7de; margin: 1.6em 0; height: 0; }
ul, ol { margin: 0 0 0.8em; padding-left: 1.7em; }
li { margin: 0.18em 0; }
li > p { margin: 0.3em 0; }
li > ul, li > ol { margin: 0.15em 0 0.2em; }
ul.contains-task-list { list-style: none; padding-left: 0.4em; }
li.task-list-item { list-style: none; }
li.task-list-item input[type="checkbox"] { margin: 0 0.5em 0 0; vertical-align: -0.08em; width: 0.95em; height: 0.95em; }
ul.contains-task-list ul.contains-task-list { padding-left: 1.6em; }
blockquote {
  margin: 0 0 0.9em; padding: 0.1em 0 0.1em 1em; border-left: 3px solid #d0d7de; color: #57606a;
  page-break-inside: avoid; break-inside: avoid;
}
blockquote > :last-child { margin-bottom: 0; }
code, kbd, samp, pre {
  font-family: ui-monospace, "SF Mono", SFMono-Regular, Menlo, Consolas, "Liberation Mono", monospace;
}
code { font-size: 9.5pt; background: #f1f3f5; padding: 0.12em 0.36em; border-radius: 3px; }
kbd { font-size: 9pt; padding: 0.1em 0.4em; border: 1px solid #c8ced6; border-bottom-width: 2px; border-radius: 3px; background: #f6f8fa; }
pre {
  font-size: 9.5pt; line-height: 1.45; background: #f6f8fa; border: 1px solid #e1e5ea; border-radius: 4px;
  padding: 9pt 11pt; margin: 0 0 1em; white-space: pre-wrap; word-break: break-word; overflow-wrap: anywhere;
  overflow: visible; page-break-inside: avoid; break-inside: avoid; tab-size: 2;
}
pre code { background: transparent; padding: 0; border-radius: 0; font-size: inherit; color: #24292f; white-space: inherit; }
.ed-table-wrap { margin: 0 0 1em; }
table {
  border-collapse: collapse; border-spacing: 0; width: auto; max-width: 100%; margin: 0 0 1em; font-size: 10pt;
  page-break-inside: avoid; break-inside: avoid;
}
.ed-table-wrap > table { margin: 0; }
thead { display: table-header-group; }
tr { page-break-inside: avoid; break-inside: avoid; }
th, td { border: 1px solid #c8ced6; padding: 4.5pt 8pt; text-align: left; vertical-align: top; overflow-wrap: anywhere; }
th { background: #f1f3f5; font-weight: 600; }
tbody tr:nth-child(even) td { background: #fafbfc; }
img, svg, video { max-width: 100%; height: auto; }
img { page-break-inside: avoid; break-inside: avoid; }
figure { margin: 0 0 1em; page-break-inside: avoid; break-inside: avoid; }
figcaption { font-size: 9.5pt; color: #57606a; text-align: center; margin-top: 0.4em; }
.ed-mermaid { text-align: center; margin: 0.4em 0 1.1em; page-break-inside: avoid; break-inside: avoid; }
.ed-mermaid svg { max-width: 100%; height: auto; }
.katex { font-size: 1.08em; }
.katex-display { margin: 0.9em 0; overflow: visible; page-break-inside: avoid; break-inside: avoid; }
.footnotes { font-size: 9.5pt; color: #3d444d; margin-top: 2em; }
.footnotes-sep { margin: 2em 0 0.8em; }
.footnotes ol { padding-left: 1.5em; }
.footnote-ref a, .footnote-backref { text-decoration: none; }
sup { font-size: 0.75em; line-height: 0; }
details { margin: 0 0 0.8em; }
summary { font-weight: 600; }
mark { background: #fff3b0; color: inherit; }
dt { font-weight: 600; margin-top: 0.5em; }
dd { margin: 0 0 0.5em 1.5em; }

/* highlight.js, GitHub light */
.hljs { color: #24292e; }
.hljs-doctag, .hljs-keyword, .hljs-meta .hljs-keyword, .hljs-template-tag, .hljs-template-variable, .hljs-type, .hljs-variable.language_ { color: #d73a49; }
.hljs-title, .hljs-title.class_, .hljs-title.class_.inherited__, .hljs-title.function_ { color: #6f42c1; }
.hljs-attr, .hljs-attribute, .hljs-literal, .hljs-meta, .hljs-number, .hljs-operator, .hljs-variable, .hljs-selector-attr, .hljs-selector-class, .hljs-selector-id { color: #005cc5; }
.hljs-regexp, .hljs-string, .hljs-meta .hljs-string { color: #032f62; }
.hljs-built_in, .hljs-symbol { color: #e36209; }
.hljs-comment, .hljs-code, .hljs-formula { color: #6a737d; }
.hljs-name, .hljs-quote, .hljs-selector-tag, .hljs-selector-pseudo { color: #22863a; }
.hljs-subst { color: #24292e; }
.hljs-section { color: #005cc5; font-weight: 700; }
.hljs-bullet { color: #735c0f; }
.hljs-emphasis { color: #24292e; font-style: italic; }
.hljs-strong { color: #24292e; font-weight: 700; }
.hljs-addition { color: #22863a; background-color: #f0fff4; }
.hljs-deletion { color: #b31d28; background-color: #ffeef0; }
`;

async function dataUri(url: string): Promise<string> {
  const res = await fetch(url);
  if (!res.ok) throw new Error(url + ": " + res.status);
  const bytes = new Uint8Array(await res.arrayBuffer());
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return "data:font/woff2;base64," + btoa(bin);
}

let katexCss: Promise<string> | null = null;

/**
 * The KaTeX stylesheet of the version that made the markup, with its fonts inside it. The printed
 * document is a file in a temp folder: it cannot reach the app's bundled assets, and it must not
 * need the network.
 */
function katexStylesheet(): Promise<string> {
  katexCss ??= (async () => {
    const css = (await import("katex/dist/katex.min.css?inline")).default;
    const fonts = new Map<string, string>();
    await Promise.all(
      woff2Urls(css).map(async (u) => {
        try {
          fonts.set(u, await dataUri(u));
        } catch (e) {
          console.warn("font not embedded", u, e);
        }
      }),
    );
    return inlineFontFaces(css, (u) => fonts.get(u));
  })();
  katexCss.catch(() => {
    katexCss = null;
  });
  return katexCss;
}

function stem(name: string): string {
  const i = name.lastIndexOf(".");
  return i > 0 ? name.slice(0, i) : name;
}

function blobUri(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result));
    r.onerror = () => reject(r.error ?? new Error("the picture could not be read"));
    r.readAsDataURL(blob);
  });
}

/**
 * The rendered article as text, with every local picture inside it: the printed document may read
 * no files. `missing` says how many there was no room for, and how many the page may not read (the
 * asset protocol refuses folders that hold settings and keys); their text stands in for them.
 */
async function serialize(article: HTMLElement): Promise<{ body: string; missing: string }> {
  // An inert document: a picture in a copy that belongs to the page would be loaded once more.
  const copy = document.implementation.createHTMLDocument("").importNode(article, true);
  let room = PICTURES_MAX_BYTES;
  let large = 0;
  let unread = 0;
  for (const img of Array.from(copy.querySelectorAll("img"))) {
    const local = img.dataset.localPath;
    delete img.dataset.localPath;
    delete img.dataset.ref;
    img.removeAttribute("loading");
    if (!local) continue;
    let uri: string | null = null;
    try {
      const res = await fetch(api.fileUrl(local));
      const blob = await res.blob();
      if (!res.ok || !blob.type.startsWith("image/")) throw new Error(basename(local) + ": status " + res.status + ", " + blob.type);
      if (blob.size > room) large++;
      else {
        uri = await blobUri(blob);
        room -= blob.size;
      }
    } catch (e) {
      unread++;
      console.warn("picture not in the PDF", e);
    }
    if (uri) img.setAttribute("src", uri);
    else img.replaceWith(copy.ownerDocument.createTextNode(img.alt || basename(local)));
  }
  copy.querySelectorAll("[title]").forEach((n) => {
    if (n.classList.contains("ed-mermaid-error")) n.removeAttribute("title");
  });
  // Ids carry the preview's prefix; point the in-document links at them so they work in the PDF.
  const ids = new Set(Array.from(copy.querySelectorAll("[id]"), (n) => n.id));
  copy.querySelectorAll('a[href^="#"]').forEach((a) => {
    let id = (a.getAttribute("href") || "").slice(1);
    try {
      id = decodeURIComponent(id);
    } catch {
      /* keep */
    }
    if (id && !ids.has(id) && ids.has(ID_PREFIX + id)) a.setAttribute("href", "#" + encodeURIComponent(ID_PREFIX + id));
  });
  return { body: copy.innerHTML, missing: leftOut(large, unread) };
}

/**
 * The standalone HTML document that is printed: the Markdown rendered with a light theme, with
 * its local pictures, every stylesheet and font inside it. Pictures from the web stay links.
 */
export async function buildPdfHtml(machine: string, path: string, text: string): Promise<{ html: string; missing: string }> {
  const off = h("div", {
    class: "ed-md-offscreen",
    style: { position: "fixed", left: "-20000px", top: "0", width: "800px", visibility: "hidden" },
  });
  document.body.append(off);
  try {
    await renderMarkdownInto(off, text, { machine, path, theme: "light" });
    const article = off.querySelector<HTMLElement>("article") ?? off;
    const math = !!article.querySelector(".katex, .katex-display, .katex-error");
    const { body, missing } = await serialize(article);
    return { html: printDocument(stem(basename(path)), body, PRINT_CSS, math ? await katexStylesheet() : ""), missing };
  } finally {
    off.remove();
  }
}

/** A path beside `outPath` for the printable HTML that does not replace a file that is already there. */
async function freeHtmlPath(outPath: string): Promise<string> {
  const base = outPath.replace(/\.pdf$/i, "");
  for (let i = 1; i <= 50; i++) {
    const p = base + (i === 1 ? ".print.html" : ".print-" + i + ".html");
    const st = await api.fsStat("local", p);
    if (!st.exists) return p;
  }
  throw new Error("no free name for the printable HTML beside " + outPath);
}

/**
 * Save a Markdown file as a PDF: build the standalone document, ask where to save, and hand it to
 * the backend, which prints it with the Mac's own web view or with a browser of the Chrome family.
 * Where there is neither, the document is written beside the chosen path and opened in the
 * default browser, which can print it to a PDF.
 */
export async function exportMarkdownPdf(ctx: AppCtx, machine: string, path: string, text: string): Promise<void> {
  const { html, missing } = await buildPdfHtml(machine, path, text);
  const name = stem(basename(path)) + ".pdf";
  const outPath = await ctx.pickPath("save", {
    title: "Save as PDF",
    defaultPath: machine === "local" ? joinPath(dirname(path), name) : name,
    filters: [{ name: "PDF", extensions: ["pdf"] }],
  });
  if (!outPath) return;

  try {
    const written = await api.exportPdf(html, outPath);
    const out = written || outPath;
    ctx.toast("Saved " + out + missing);
    openPath(out).catch((e) => console.warn("openPath", e));
  } catch (e) {
    if (errText(e) !== "NO_BROWSER") throw e;
    const htmlPath = await freeHtmlPath(outPath);
    await api.fsWriteText("local", htmlPath, html);
    await openPath(htmlPath);
    ctx.toast("No Chrome-family browser found. Opened " + basename(htmlPath) + " in your browser: print it to a PDF from there" + missing);
  }
}
