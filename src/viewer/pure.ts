// Pure helpers of the viewer. No imports, so they can be table-tested without a DOM
// or the Tauri bridge.

// ---------------------------------------------------------------- file kinds

export type Kind = "text" | "markdown" | "image" | "pdf" | "html" | "csv" | "mermaid" | "binary";

export const IMAGE_EXT: ReadonlySet<string> = new Set(["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "avif", "svg"]);

export function extOf(name: string): string {
  const i = name.lastIndexOf(".");
  return i <= 0 ? "" : name.slice(i + 1).toLowerCase();
}

/** The viewer for a file name. Viewers that embed the file check its leading bytes themselves. */
export function kindOf(name: string): Kind {
  const e = extOf(name);
  if (e === "md" || e === "markdown" || e === "mdx") return "markdown";
  if (IMAGE_EXT.has(e)) return "image";
  if (e === "pdf") return "pdf";
  if (e === "html" || e === "htm") return "html";
  if (e === "csv" || e === "tsv") return "csv";
  if (e === "mmd" || e === "mermaid") return "mermaid";
  return "text";
}

/** A PDF starts with this; the asset handler then types the file application/pdf, never text/html. */
export function isPdfMagic(head: string): boolean {
  return head.startsWith("%PDF-");
}

// ---------------------------------------------------------------- stamps and line endings

export interface Stamp {
  mtimeMs: number;
  size: number;
}

export function sameStamp(a: Stamp | null | undefined, b: Stamp | null | undefined): boolean {
  return !!a && !!b && a.mtimeMs === b.mtimeMs && a.size === b.size;
}

export type Eol = "\n" | "\r\n" | "\r";

/** The line ending a file is written back with. Mixed endings count as CRLF. */
export function detectEol(text: string): Eol {
  if (text.includes("\r\n")) return "\r\n";
  if (text.includes("\r") && !text.includes("\n")) return "\r";
  return "\n";
}

/** The editor's form: every line ending is "\n". */
export function toEditorText(text: string): string {
  return text.includes("\r") ? text.replace(/\r\n?/g, "\n") : text;
}

/** The form written to disk: the editor's "\n" turned back into the file's line ending. */
export function toDiskText(text: string, eol: Eol): string {
  return eol === "\n" ? text : text.replace(/\n/g, eol);
}

// ---------------------------------------------------------------- markdown

export function stripBom(text: string): string {
  return text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
}

export function hasMath(text: string): boolean {
  return /\$\$|\$[^\s$][^$\n]*\$|\\\(|\\\[/.test(text);
}

/**
 * Show YAML front matter as a code block. Only a block whose first line looks like `key:` counts,
 * so a document that opens with a horizontal rule is left alone.
 */
export function frontMatterToFence(text: string): string {
  const m = /^---[ \t]*\r?\n([\s\S]*?)\r?\n---[ \t]*(\r?\n|$)/.exec(text);
  if (!m || !/^[\w-]+[ \t]*:/.test(m[1])) return text;
  // A tilde fence longer than any run inside the body cannot be closed by it.
  let fence = "~~~~";
  while (m[1].includes(fence)) fence += "~";
  return fence + "yaml\n" + m[1] + "\n" + fence + "\n\n" + text.slice(m[0].length);
}

/** GitHub's heading anchor: lower case, punctuation dropped, every whitespace character a hyphen. */
export function slug(s: string): string {
  return s
    .trim()
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\p{M}\s_-]/gu, "")
    .replace(/\s/g, "-");
}

/** DOMPurify (SANITIZE_NAMED_PROPS) puts this in front of every id, as GitHub does. */
export const ID_PREFIX = "user-content-";

/** Sanitizer options of the Markdown preview. No forms, no style elements, no image maps. */
export const MD_SANITIZE = {
  ADD_TAGS: ["semantics", "annotation"],
  ADD_ATTR: ["encoding", "target", "align"],
  FORBID_TAGS: ["form", "button", "textarea", "select", "option", "map", "area", "style", "dialog"],
  FORBID_ATTR: ["action", "formaction", "form", "usemap"],
  SANITIZE_NAMED_PROPS: true,
  RETURN_DOM_FRAGMENT: true,
} as const;

// ---------------------------------------------------------------- paths and urls

/** file:// URL of an absolute path; `#` and `?` in a name must not end the path. */
export function fileUrlOf(absPath: string): string {
  const path = absPath.split("/").map(encodeURIComponent).join("/");
  return /^[A-Za-z]:\//.test(absPath) ? "file:///" + absPath.slice(0, 2) + path.slice(4) : "file://" + path;
}

function escAttr(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;").replace(/'/g, "&#39;");
}

// ---------------------------------------------------------------- html preview

/** The document's own folder as a source expression with a space before it; empty when it cannot be one. */
function folderSource(baseHref: string): string {
  // A source expression must not contain ';' or ',' and ends with '/' to match as a prefix.
  return /^[a-z][a-z0-9+.-]*:\/\/[^\s;,]+\/$/i.test(baseHref) ? " " + baseHref : "";
}

/**
 * Policy of the preview document: inline code and the network stay allowed, but files served by
 * the app's asset protocol only from the folder the document belongs to.
 */
export function previewCsp(folderHref: string): string {
  return "default-src 'unsafe-inline' 'unsafe-eval' data: blob: http: https: ws: wss:" + folderSource(folderHref);
}

/** The folder a page belongs to: the one it was given, when the page lies in it, else its own. */
export function pageFolder(path: string, root: string | undefined): string {
  const own = path.slice(0, path.lastIndexOf("/")) || "/";
  const given = root?.replace(/\/+$/, "");
  return given && (own === given || own.startsWith(given + "/")) && !path.split("/").includes("..") ? given : own;
}

/** The text without what stands between two marks, in one pass whatever the text is. */
function without(text: string, from: string, to: string): string {
  const low = text.toLowerCase();
  let out = "";
  for (let at = 0; ; ) {
    const a = low.indexOf(from, at);
    if (a < 0) return out + text.slice(at);
    out += text.slice(at, a);
    const b = low.indexOf(to, a + from.length);
    if (b < 0) return out;
    at = b + to.length;
  }
}

/**
 * Whether a page holds other pages in frames, which stay empty in a preview: they would run without
 * its policy. `pdf`: PDFs stay empty too, as on Windows. Frames that a script makes are not seen here.
 */
export function hasFrames(html: string, pdf: boolean): boolean {
  const shown = without(without(html, "<!--", "-->"), "<script", "</script");
  // tag by tag: one expression over the whole text can take seconds on a text made for it
  for (const piece of shown.split("<")) {
    const tag = /^(i?frame|embed|object)\s/i.exec(piece)?.[1];
    const m = tag && /\s(?:src|data)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))/i.exec(piece.split(">", 1)[0].slice(0, 2000));
    if (!m) continue;
    const at = (m[1] ?? m[2] ?? m[3]).trim();
    if (!at || /^about:/i.test(at)) continue;
    const ext = extOf(at.replace(/[?#].*$/, ""));
    if (ext === "pdf" ? pdf : /frame$/i.test(tag) || /^(html?|svg)$/.test(ext)) return true;
  }
  return false;
}

/**
 * Policy of a project's own page: its inline code and the files of its folder, and no request to the
 * network but to the two hosts of Google's fonts, which the pages that `docs.py` builds link to.
 *
 * It is no wall against a page that wants to say something: a policy covers neither looking up a
 * host's name (`<link rel=dns-prefetch>`) nor, in most engines, WebRTC. `NO_PEERS` takes that from the
 * page, though perhaps not from a frame it makes. What it could say is what stands in it and where it
 * lies; it can read no other file.
 */
export function pageCsp(baseHref: string): string {
  const dir = folderSource(baseHref);
  return [
    "default-src 'none'",
    "script-src 'unsafe-inline'" + dir,
    "style-src 'unsafe-inline' https://fonts.googleapis.com" + dir,
    "font-src data: https://fonts.gstatic.com" + dir,
    "img-src data: blob:" + dir,
    "media-src data: blob:" + dir,
    "form-action 'none'",
    // only some engines know it
    "webrtc 'block'",
  ].join("; ");
}

/** Runs before the page's own scripts: without these no script of it opens a connection past the policy. */
const NO_PEERS = "['RTCPeerConnection','webkitRTCPeerConnection'].forEach(function(n){delete window[n]});";

/** A URL the preview may hand to the default browser. */
export function isWebLink(url: unknown): url is string {
  return typeof url === "string" && /^(https?:\/\/|mailto:)/i.test(url);
}

/** What a person clicked in a preview: a web link, or a link to a file as it is written in the page. */
export type PageLink = { web: string } | { file: string };

/**
 * The link a message of the preview frame reports; null for anything else. The page's own scripts can
 * post to the app too, so only a message with the `key` of the link script counts.
 */
export function linkOf(data: unknown, key: string): PageLink | null {
  const said = data as { tetherLink?: unknown; web?: unknown; href?: unknown } | null;
  if (!key || !said || typeof said !== "object" || said.tetherLink !== key || typeof said.href !== "string") return null;
  if (said.web === true) return isWebLink(said.href) ? { web: said.href } : null;
  const file = said.href.trim();
  // "" and "?x=1" are the page itself
  return /^[^?#]/.test(file) ? { file } : null;
}

/**
 * Link clicks the page itself did not handle. It runs in the bubble phase on window, after the
 * page's own handlers, and leaves alone any click they prevented. In a srcdoc document with a
 * <base>, "#top" resolves against the base and would navigate the frame away, so in-page links
 * move within the document. Web links go to the parent, which opens them in the browser, and links
 * to files go there too, which opens them as tabs: the app refuses every navigation of a preview,
 * because a load does not say it was a click. Any other scheme is left to that refusal.
 *
 * The page must not open anything by itself, for an address can carry data out. So a click made by a
 * script does not count, and the script takes itself out of the document, with its key, before
 * anything of the page runs. Strict mode keeps the page from reaching it through `caller`.
 */
const linkScript = (key: string): string =>
  "<script>(function(k,p){'use strict';document.currentScript.remove();" +
  "window.addEventListener('click',function(e){if(e.defaultPrevented)return;" +
  "var a=e.target&&e.target.closest?e.target.closest('a[href]'):null;if(!a)return;" +
  "var h=a.getAttribute('href');" +
  "if(h.charAt(0)==='#'){e.preventDefault();" +
  "try{location.hash=h}catch(_){}" +
  "var id=h.slice(1);try{id=decodeURIComponent(id)}catch(_){}" +
  "var t=id?document.getElementById(id)||document.getElementsByName(id)[0]:document.documentElement;" +
  "if(t&&t.scrollIntoView)t.scrollIntoView();return}" +
  "var u=String(a.href),w=/^(https?:\\/\\/|mailto:)/i.test(u);" +
  "if(!w&&/^\\s*([a-z][a-z0-9+.-]*:|\\/\\/)/i.test(h))return;" +
  "e.preventDefault();" +
  "if(e.isTrusted)p.postMessage({tetherLink:k,web:w,href:w?u:h},'*')})})('" + key + "',parent)</" +
  "script>";

/**
 * The document handed to the preview frame. The policy comes before anything of the file's own,
 * so no element of the file is parsed without it; a leading doctype stays first. `key`: new
 * for every document, letters, digits and hyphens; see linkOf. `page`: a project's own page, with the
 * tighter policy and Tether's light or dark. `folderHref`: the folder it belongs to, see pageFolder.
 */
export function wrapHtml(text: string, theme: "dark" | "light", baseHref: string, key: string, page = false, folderHref = baseHref): string {
  const csp = '<meta http-equiv="Content-Security-Policy" content="' + escAttr(page ? pageCsp(baseHref) : previewCsp(folderHref)) + '">';
  const scripts = linkScript(key) + (page ? "<script>" + NO_PEERS + "document.documentElement.setAttribute('data-theme','" + theme + "')</" + "script>" : "");
  const base = '<base href="' + escAttr(baseHref) + '">';
  const doctype = /^\s*<!doctype[^>]*>/i.exec(text)?.[0] ?? "";
  const rest = text.slice(doctype.length);
  if (doctype || /<html(\s[^>]*)?>/i.test(rest)) {
    // The file's own <base href> wins when it has one; the first base element counts.
    const ownBase = /<base\s[^>]*href\s*=/i.test(rest);
    return doctype + csp + (ownBase ? "" : base) + scripts + rest;
  }
  return (
    '<!doctype html><html data-theme="' + theme + '"><head>' + csp + '<meta charset="utf-8">' +
    '<meta name="viewport" content="width=device-width, initial-scale=1">' +
    base + scripts + "</head><body>" + text + "</body></html>"
  );
}

// ---------------------------------------------------------------- csv

const QUOTE_LOOKAHEAD = 64 * 1024;

/**
 * Index of the quote that closes a field opened at `open`, or -1 when that quote does not start a
 * quoted field: a closing quote must be followed by the delimiter, a line end or the end of the text.
 */
function closingQuote(text: string, open: number, delim: string): number {
  const end = Math.min(text.length, open + 1 + QUOTE_LOOKAHEAD);
  for (let i = open + 1; i < end; i++) {
    if (text[i] !== '"') continue;
    if (text[i + 1] === '"') {
      i++;
      continue;
    }
    const next = text[i + 1];
    return next === undefined || next === delim || next === "\n" || next === "\r" ? i : -1;
  }
  return -1;
}

/** RFC 4180 style parser; stops after `limit` records. A stray quote is kept as text. */
export function parseDelimited(text: string, delim: string, limit: number): { rows: string[][]; more: boolean } {
  const rows: string[][] = [];
  let row: string[] = [];
  let field = "";
  let started = false; // the current field has consumed a character
  const n = text.length;
  let i = text.charCodeAt(0) === 0xfeff ? 1 : 0;
  for (; i < n; i++) {
    const c = text[i];
    if (c === '"' && !started) {
      const close = closingQuote(text, i, delim);
      if (close >= 0) {
        field = text.slice(i + 1, close).replace(/""/g, '"');
        started = true;
        i = close;
        continue;
      }
    }
    if (c === delim) {
      row.push(field);
      field = "";
      started = false;
    } else if (c === "\n" || c === "\r") {
      if (c === "\r" && text[i + 1] === "\n") i++;
      row.push(field);
      field = "";
      started = false;
      rows.push(row);
      row = [];
      if (rows.length >= limit) return { rows, more: i + 1 < n };
    } else {
      field += c;
      started = true;
    }
  }
  if (started || field !== "" || row.length) {
    row.push(field);
    rows.push(row);
  }
  return { rows, more: false };
}

function countOutsideQuotes(line: string, delim: string): number {
  let n = 0;
  let inQ = false;
  for (const c of line) {
    if (c === '"') inQ = !inQ;
    else if (c === delim && !inQ) n++;
  }
  return n;
}

/** Guess the delimiter from the first lines: the same non-zero count on every line wins. */
export function detectDelimiter(text: string, ext: string): string {
  if (ext === "tsv" || ext === "tab") return "\t";
  const lines = stripBom(text.slice(0, 16000))
    .split(/\r\n?|\n/)
    .filter((l) => l !== "")
    .slice(0, 20);
  if (!lines.length) return ",";
  let best = ",";
  let bestScore = [0, 0, 0];
  for (const cand of [",", ";", "\t", "|"]) {
    const counts = lines.map((l) => countOutsideQuotes(l, cand));
    const min = Math.min(...counts);
    const total = counts.reduce((a, b) => a + b, 0);
    const score = [min > 0 && counts.every((c) => c === counts[0]) ? 1 : 0, min, total];
    const better =
      score[0] !== bestScore[0] ? score[0] > bestScore[0] : score[1] !== bestScore[1] ? score[1] > bestScore[1] : score[2] > bestScore[2];
    if (better) {
      best = cand;
      bestScore = score;
    }
  }
  return best;
}

// ---------------------------------------------------------------- pdf export

/**
 * Make a stylesheet self-contained: each @font-face keeps one woff2 source, taken from `data`
 * (url as written in the sheet -> data URI). A face whose font is missing is dropped, so the
 * text falls back to a system font and nothing is fetched.
 */
export function inlineFontFaces(css: string, data: (url: string) => string | undefined): string {
  return css.replace(/@font-face\s*\{[^}]*\}/g, (block) => {
    // The declaration up to its ';', where a url(...) or a string may itself contain one (data URIs do).
    const src = /src\s*:(?:[^;}"'(]|"[^"]*"|'[^']*'|\((?:[^)"']|"[^"]*"|'[^']*')*\))*/.exec(block);
    if (!src) return "";
    let uri: string | undefined;
    for (const m of src[0].matchAll(/url\(\s*(['"]?)([^'")]+)\1\s*\)/g)) {
      const u = m[2];
      if (u.startsWith("data:")) {
        if (/^data:font\/woff2|^data:application\/font-woff2/i.test(u)) uri = u;
      } else if (/\.woff2([?#].*)?$/i.test(u)) uri = data(u);
      if (uri) break;
    }
    if (!uri) return "";
    return block.replace(src[0], 'src:url("' + uri + '") format("woff2")');
  });
}

/** The font urls `inlineFontFaces` will ask for. */
export function woff2Urls(css: string): string[] {
  const out = new Set<string>();
  inlineFontFaces(css, (u) => {
    out.add(u);
    return undefined;
  });
  return [...out];
}

/** Every http(s) reference that a browser would load from the document (not links, not namespaces). */
export function networkRefs(html: string): string[] {
  const out: string[] = [];
  for (const m of html.matchAll(/<(link|script|img|iframe|source|video|audio|embed|object)\b[^>]*>/gi)) {
    const u = /\b(?:href|src|data)\s*=\s*["']?(https?:\/\/[^"'\s>]+)/i.exec(m[0]);
    if (u) out.push(u[1]);
  }
  for (const m of html.matchAll(/url\(\s*['"]?(https?:\/\/[^'")\s]+)/gi)) out.push(m[1]);
  for (const m of html.matchAll(/@import\s+['"](https?:\/\/[^'"]+)/gi)) out.push(m[1]);
  return out;
}
