// Pure helpers of the viewer. No imports, so they can be table-tested without a DOM
// or the Tauri bridge.

// ---------------------------------------------------------------- file kinds

export type Kind =
  | "text"
  | "markdown"
  | "image"
  | "pdf"
  | "html"
  | "csv"
  | "mermaid"
  | "json"
  | "notebook"
  | "audio"
  | "video"
  | "docx"
  | "binary";

/** What an <img> may show. Which of the later ones it can depends on the system; the rest end on the card. */
export const IMAGE_EXT: ReadonlySet<string> = new Set(
  "png jpg jpeg jfif gif apng webp bmp ico avif svg heic heif tif tiff jxl".split(" "),
);
const AUDIO_EXT: ReadonlySet<string> = new Set("mp3 m4a aac wav flac ogg oga opus".split(" "));
const VIDEO_EXT: ReadonlySet<string> = new Set("mp4 m4v mov webm ogv".split(" "));
const JSON_EXT: ReadonlySet<string> = new Set("json geojson jsonl ndjson".split(" "));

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
  if (e === "csv" || e === "tsv" || e === "tab") return "csv";
  if (e === "mmd" || e === "mermaid") return "mermaid";
  if (JSON_EXT.has(e)) return "json";
  if (e === "ipynb") return "notebook";
  if (AUDIO_EXT.has(e)) return "audio";
  if (VIDEO_EXT.has(e)) return "video";
  if (e === "docx") return "docx";
  return "text";
}

const WHAT: [string, string][] = [
  ["doc docx docm dot dotx odt rtf", "Word document"],
  ["xls xlsx xlsm xlsb ods", "Excel workbook"],
  ["ppt pptx pptm odp", "PowerPoint presentation"],
  ["pages", "Pages document"],
  ["numbers", "Numbers spreadsheet"],
  ["key", "Keynote presentation"],
  ["zip gz tgz bz2 xz zst 7z rar tar jar whl", "Archive"],
  ["dmg iso img vhdx", "Disk image"],
  ["db sqlite sqlite3 parquet duckdb", "Database"],
  ["ttf otf woff woff2 ttc", "Font"],
  ["exe dll so dylib o a wasm class pyc", "Program"],
  ["psd ai sketch fig xcf", "Design file"],
  ["mkv avi wmv flv mpg mpeg", "Video"],
  ["aiff aif wma mid midi", "Sound"],
];

/** What the card calls a file that cannot be shown. */
export function whatIs(name: string): string {
  const e = extOf(name);
  const k = kindOf(name);
  if (k === "image") return "Picture";
  if (k === "audio") return "Sound";
  if (k === "video") return "Video";
  return WHAT.find(([exts]) => e !== "" && exts.split(" ").includes(e))?.[1] ?? "Binary file";
}

const OPENS: ReadonlySet<string> = new Set(
  ("doc docx dotx odt rtf xls xlsx ods ppt pptx odp pages numbers key pdf zip gz tgz bz2 xz zst 7z rar tar " +
    "ttf otf woff woff2 ttc psd ai sketch fig xcf mkv avi wmv flv mpg mpeg aiff aif wma mid midi").split(" "),
);

/** Whether another app shows this kind of file. Any other may be a program, and opening it would start it. */
export function opensElsewhere(name: string): boolean {
  const k = kindOf(name);
  return k === "image" || k === "audio" || k === "video" || OPENS.has(extOf(name));
}

/** A PDF starts with this; the asset handler then types the file application/pdf, never text/html. */
export function isPdfMagic(head: string): boolean {
  return head.startsWith("%PDF-");
}

/** A list of addresses under the name of a sound or a film: playing it would fetch them. */
export function isPlaylist(head: string): boolean {
  return /^[\uFEFF\s]*#EXTM3U/i.test(head);
}

// ---------------------------------------------------------------- pictures

const ZOOM = [0.1, 0.25, 0.5, 0.75, 1, 1.5, 2, 3, 4, 6, 8];
export const ZOOM_MIN = ZOOM[0];
export const ZOOM_MAX = ZOOM[ZOOM.length - 1];

/** The next step from any size, up (1) or down (-1). */
export function zoomStep(scale: number, dir: 1 | -1): number {
  // A size that differs from a step by a rounding error is that step.
  if (dir > 0) return ZOOM.find((z) => z > scale * 1.001) ?? ZOOM_MAX;
  return [...ZOOM].reverse().find((z) => z < scale * 0.999) ?? ZOOM_MIN;
}

/** The size at which a picture fits a space. A small picture is not made larger. */
export function fitScale(nw: number, nh: number, w: number, h: number): number {
  if (!(nw > 0 && nh > 0 && w > 0 && h > 0)) return 1;
  return Math.min(1, w / nw, h / nh);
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

/** The line ending a file is written back with: the one that most of its lines have. */
export function detectEol(text: string): Eol {
  const lf = text.split("\n").length - 1;
  if (!lf) return text.includes("\r") ? "\r" : "\n";
  const crlf = text.split("\r\n").length - 1;
  return crlf * 2 >= lf ? "\r\n" : "\n";
}

/** The editor's form: every line ending is "\n". A "\r" alone is one only in a file without any "\n". */
export function toEditorText(text: string): string {
  if (!text.includes("\r")) return text;
  return text.includes("\n") ? text.replace(/\r\n/g, "\n") : text.replace(/\r/g, "\n");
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

/** Sanitizer options of the Markdown preview. No forms, no style elements, no image maps, nothing but <img> that loads. */
export const MD_SANITIZE = {
  ADD_TAGS: ["semantics", "annotation"],
  ADD_ATTR: ["encoding", "target", "align"],
  FORBID_TAGS: ["form", "button", "textarea", "select", "option", "map", "area", "style", "dialog", "video", "audio", "source", "track", "picture"],
  FORBID_ATTR: ["action", "formaction", "form", "usemap", "srcset", "poster", "background"],
  SANITIZE_NAMED_PROPS: true,
  RETURN_DOM_FRAGMENT: true,
} as const;

// ---------------------------------------------------------------- what would load something

/** `url(#shape)`: a place in the document itself. */
const OWN_URL = /url\(\s*(["']?)#[^"'()\\]*\1\s*\)/gi;

/** Could this CSS load something? An escape may hide the word, so one is enough. */
export function styleFetches(css: string): boolean {
  return /\\|url|image|src\s*\(/i.test(css.replace(OWN_URL, ""));
}

/** The SVG attributes that take a CSS value. */
const PAINT = /^(?:fill|stroke|filter|mask|clip-path|cursor|marker(?:-(?:start|mid|end))?)$/;

/** Would this attribute load something? <img src> has its own rule. Names in lower case. */
export function attrFetches(tag: string, name: string, value: string): boolean {
  if (name === "style" || PAINT.test(name)) return styleFetches(value);
  if (name === "href" || name === "xlink:href") return tag !== "a" && !/^\s*(?:#|data:image\/)/i.test(value);
  return false;
}

/** The source of a picture that is somewhere on the web, not in the document and not on the disk. */
export function isWebSource(src: string): boolean {
  const s = src.trim();
  return s.startsWith("//") || (/^[a-z][a-z0-9+.-]*:/i.test(s) && !/^(?:file|data):/i.test(s));
}

/** The server a web address names, or "" when it names none. */
export function hostOf(url: string): string {
  const u = url.trim();
  try {
    return new URL(u.startsWith("//") ? "https:" + u : u).host;
  } catch {
    return "";
  }
}

/**
 * Does the address name Tether itself? Its files are served from one on Windows, and to it any path is a file.
 * There `http://asset.` is enough, whatever follows.
 */
export function isOwnHost(url: string): boolean {
  const host = hostOf(url);
  return /\.localhost(?::80)?$/.test(host) || (OWN_NAME.test(host) && !/^https:/i.test(url.trim()));
}

const OWN_NAME = /^(?:asset|pdf|ipc|tauri)\./;

/**
 * Could a text hold such an address? A diagram is asked before it is drawn: Mermaid loads what it
 * names while it measures. `entities` reads the named ones of HTML, of which there are too many here.
 */
export function namesOwnHost(text: string, entities: (t: string) => string = (t) => t): boolean {
  // Taken out by Mermaid in the middle of a line, it could hide any word.
  if (HIDDEN_CUT.test(text)) return true;
  const found = (t: string): boolean => {
    // As a web view reads a host: signs that do not show are dropped, and wide letters are plain ones.
    const shown = t.replace(/[\t\r\n]|\p{Default_Ignorable_Code_Point}/gu, "").normalize("NFKC").replace(/\u3002/g, ".").toLowerCase();
    const plain = shown.replace(/[/\\]+/g, (m) => (m.length > 1 ? "//" : "/"));
    for (const m of plain.matchAll(/(https:)?\/\/(?:[^/]*@)?(?:asset|pdf|ipc|tauri)\./g)) if (!m[1]) return true;
    return /\.localhost(?!\w|:0*(?!80(?!\d))[1-9])/.test(plain);
  };
  const steps = [
    (t: string) => entities(t.replace(/#(?=[a-z]\w*;)/gi, "&")),
    (t: string) => t.replace(/%([0-7][0-9a-f])/gi, (_, x: string) => String.fromCharCode(parseInt(x, 16))),
    readEscapes,
  ];
  let t = text;
  if (found(t)) return true;
  // One escape can be written inside another.
  for (let round = 0; round < 4; round++) {
    const before = t;
    for (const step of steps) {
      t = step(t);
      if (found(t)) return true;
    }
    if (t === before) return false;
  }
  // Nobody hides a word this deep without a reason.
  return true;
}

/** A picture written out inside its own address. As <img> an SVG runs nothing and fetches nothing. */
export function isSvgData(url: string): boolean {
  return /^data:image\/svg\+xml[;,]/i.test(url.trim());
}

/** Text with the escapes of CSS, YAML, JSON and HTML read, as far as they can hide a word. */
function readEscapes(text: string): string {
  const char = (hex: string): string => {
    const n = parseInt(hex, 16);
    return n > 0 && n <= 0x10ffff ? String.fromCodePoint(n) : "";
  };
  const named: Record<string, string> = { lpar: "(", lt: "<", gt: ">", equals: "=" };
  return text
    .replace(/&?#x([0-9a-f]{1,6});/gi, (_, x: string) => char(x))
    .replace(/&?#(\d{1,7});/g, (_, d: string) => char(Number(d).toString(16)))
    .replace(/[&#](lpar|lt|gt|equals);/gi, (_, n: string) => named[n.toLowerCase()])
    .replace(/\\\r?\n[ \t]*/g, "")
    .replace(
      /\\(?:x([0-9a-f]{2})|u\{?([0-9a-f]{4,6})\}?|U([0-9a-f]{8})|([0-9a-f]{1,6})[ \t]?|(.))/gi,
      (_, x?: string, u?: string, long?: string, css?: string, c?: string) => c ?? char((x ?? u ?? long ?? css)!),
    );
}

/** `url(x)`: words and signs that cannot name a server, as in "fetch url(path)". */
const HARMLESS_URL = /url\s*\((["']?)[\w\s#.,+-]*\1\)/gi;

/** Stereotypes and generics, `<<use>>` and `List<Image>`, and tags without a value, such as `<br/>`. */
const HARMLESS_TAG = /<<[\w -]+>>|<\/?[a-z][\w ,.-]*\/?>/gi;

const HIDDEN_CUT = /[^\s%][ \t]*%%\{/;

/** Would a tag in this text load something? */
function tagFetches(text: string): boolean {
  // Taken out without a gap: `<<b>img src=x>` is a tag to the web view as well.
  const t = text.replace(HARMLESS_TAG, (m) => (/^<\/?(?:style|script|base)\b/i.test(m) ? m : ""));
  if (/<(?:img|image|picture|source|video|audio|track|iframe|frame|embed|object|link|use|feimage|input|style|base|script)\b/i.test(t)) return true;
  // Mermaid writes `List~int~` as `List<int>`.
  const generic = t.split("~").slice(1, -1);
  if (generic.some((g) => /^[a-z]/i.test(g) && !g.includes("\n") && /[\s"'/](?:src|srcset|poster|background|data|href)\s*=/i.test(g))) return true;
  const from = t.search(/<[a-z]/i);
  return from >= 0 && /[\s"'/](?:src|srcset|poster|background|data)\s*=/i.test(t.slice(from));
}

/**
 * Has a shape a picture (`A@{ img: … }`)? The text is YAML, where the key can be written in many
 * ways, so every "img" counts that is not plainly part of a longer name or a sentence.
 */
function shapeFetches(text: string): boolean {
  const at = text.indexOf("@{");
  if (at < 0) return false;
  const rest = text
    .slice(at)
    .replace(/\bimg(?=[./-]|[ \t]+[a-z0-9])|[./-]img\b/gi, " ")
    // A word before it, but not an anchor or a tag of YAML.
    .replace(/(?:^|[ \t\r\n])[^ \t\r\n&!*?:#%]*[a-z0-9][ \t]+img\b/gi, " ");
  return /\bimg\b/i.test(rest);
}

/** Has an actor of a sequence diagram an icon from an address? `@name` is an icon of Mermaid's own. */
function actorFetches(text: string): boolean {
  if (!/\bsequenceDiagram\b/i.test(text)) return false;
  for (const line of text.split("\n")) {
    const at = line.search(/\bproperties\b/i);
    if (at < 0 || !line.includes("{", at)) continue;
    // Markup and escapes could hide the word.
    if (/[<&\\]|"icon"\s*:/i.test(line.slice(at).replace(/"icon"\s*:\s*"\s*@/gi, ""))) return true;
  }
  // `details A: id` reads the same from any element of the page. What follows a colon is a message.
  const heads = text.replace(/\}%%/g, "}%%\n").replace(/:[^\n;#]*/g, ":");
  return /(?:^|[\n;]|%%|\bsequenceDiagram|\bend)[^\S\n]*details\b(?![^\S\n]*(?:[<(\-:,]|\n|$))[^\n:]*:/i.test(heads);
}

/**
 * Would drawing this diagram load something? Mermaid loads the pictures of shapes and actors and
 * what its labels and styles name, already while it measures, so this is asked before it sees the text.
 */
export function mermaidFetches(text: string): boolean {
  // Mermaid cuts `%%{…}%%` out wherever it stands. In the middle of a line it could hide any word.
  if (HIDDEN_CUT.test(text)) return true;
  return [text, readEscapes(text)].some(
    (t) => /url\s*\(|image-set\s*\(|@import/i.test(t.replace(HARMLESS_URL, " ")) || tagFetches(t) || shapeFetches(t) || actorFetches(t),
  );
}

/** One line about what is held back until the person asks for it; "" when nothing is. */
export function heldBack(pictures: number, diagrams: number): string {
  const p = pictures === 1 ? "One picture from the web is not loaded." : pictures ? pictures + " pictures from the web are not loaded." : "";
  const d =
    diagrams === 1
      ? "One diagram is not drawn: it may load something from the web."
      : diagrams
        ? diagrams + " diagrams are not drawn: they may load something from the web."
        : "";
  return [p, d].filter(Boolean).join(" ");
}

// ---------------------------------------------------------------- paths and urls

/** file:// URL of an absolute path; `#` and `?` in a name must not end the path. */
export function fileUrlOf(absPath: string): string {
  const path = absPath.split("/").map(encodeURIComponent).join("/");
  return /^[A-Za-z]:\//.test(absPath) ? "file:///" + absPath.slice(0, 2) + path.slice(4) : "file://" + path;
}

/** A folder's address that relative ones can resolve against, one segment per folder. `root`: the address of "/". */
export function folderUrl(root: string, dir: string): string {
  return root.replace(/%2F$/i, "") + dir.split("/").map(encodeURIComponent).join("/") + "/";
}

/**
 * A page for a new frame on Windows. What such a frame asks for in its first moment never reaches Tether, so the
 * page's pictures, styles and scripts would be missing. This one asks at `files` until something answers, whatever
 * it says, and then writes the page in its own place: a second page in the frame would be a step to go back.
 * The page's scripts run inside that writing. Strict mode keeps them from reaching what called them.
 */
export function onceHeard(page: string, files: string): string {
  const text = (t: string): string => JSON.stringify(t).replace(/</g, "\\u003c");
  return (
    "<!doctype html><script>(function(p,u,n){'use strict';function w(){var t=p;p='';document.open();document.write(t);document.close()}" +
    "(function t(){fetch(u,{mode:'no-cors'}).then(w,function(){if(++n<100)setTimeout(t,10);else w()})})()})(" +
    text(page) + "," + text(files) + ",0)</" + "script>"
  );
}

/** The address of a file a page names, or null when it does not lie in `folder`. `from`: what the name is written against. */
export function fileIn(folder: string, from: string, ref: string): string | null {
  if (!ref.trim() || /^\s*(?:#|data:|blob:)/i.test(ref)) return null;
  try {
    const url = new URL(ref, from);
    url.hash = "";
    // An encoded slash would lead out of the folder only where the file is read.
    return url.href.startsWith(folder) && !/%2f|%5c/i.test(url.href.slice(folder.length)) ? url.href : null;
  } catch {
    return null;
  }
}

/**
 * What may still be written into a page, in letters. It counts each time a text is written, not each file: one
 * small picture can be named a thousand times. The first that does not fit ends it.
 */
export function roomFor(max: number): { left(): number; take(text: string | null): string | null } {
  let left = max;
  return {
    left: () => left,
    take: (text) => {
      if (text === null || left <= 0) return null;
      left = text.length <= left ? left - text.length : 0;
      return left > 0 ? text : null;
    },
  };
}

/** A style sheet as it can stand in a <style>: nothing in it looks like a tag. */
export const inStyle = (css: string): string => css.replace(/<(?=[a-z/!?])/gi, "\\3c ");

/** A style sheet with the files it names put into it. What `load` has not stays as it is. Fit to stand in a <style>. */
export async function sheetWithFiles(css: string, load: (ref: string) => Promise<string | null>): Promise<string> {
  css = inStyle(css);
  let out = "";
  let at = 0;
  for (const m of css.matchAll(/url\(\s*(?:"([^"]*)"|'([^']*)'|([^"'()\s]+))\s*\)/gi)) {
    const data = await load(m[1] ?? m[2] ?? m[3]);
    out += css.slice(at, m.index) + (data ? 'url("' + data + '")' : m[0]);
    at = m.index + m[0].length;
  }
  return out + css.slice(at);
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
 * Policy of the preview document. With a nonce the page is still: only the script with that nonce
 * runs, and pictures, fonts and styles come from the document itself or the folder it belongs to.
 * Without one it runs, on the person's click: inline code and the network are allowed, but files
 * served by the app's asset protocol still only from that folder. On Windows those have an http:
 * address like any other, so there unencrypted ones are allowed from this computer's own servers only.
 */
export function previewCsp(folderHref: string, nonce?: string): string {
  const dir = folderSource(folderHref);
  if (nonce) {
    return (
      "default-src 'none'; script-src 'nonce-" + nonce + "'; style-src 'unsafe-inline'" + dir +
      "; img-src data: blob:" + dir + "; font-src data:" + dir + "; media-src data: blob:" + dir + "; form-action 'none'"
    );
  }
  const http = /^http:/i.test(folderHref) ? "http://localhost:* http://127.0.0.1:*" : "http:";
  return "default-src 'unsafe-inline' 'unsafe-eval' data: blob: " + http + " https: ws: wss:" + dir;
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
  // "" and "?x=1" are the page itself, and a file has no scheme but its own
  return /^[^?#]/.test(file) && !/^(?!file:)[a-z][a-z0-9+.-]*:/i.test(file) ? { file } : null;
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

/** Whether a message is the one a still page posts when it has loaded. Whatever loads in its frame later is another page. */
export function isStill(data: unknown, key: string): boolean {
  return !!key && (data as { tetherStill?: unknown } | null)?.tetherStill === key;
}

/**
 * The links of a still page: every one is stopped here, and what it means is done by the app. The
 * web view's own menu would follow a link without a click, and so does a middle click or a drag.
 */
function stillLinks(key: string): string {
  return (
    "(function(k){function say(m){parent.postMessage(m,'*')}" +
    "['contextmenu','auxclick','dragstart'].forEach(function(n){window.addEventListener(n,function(e){e.preventDefault()})});" +
    "window.addEventListener('load',function(){say({tetherStill:k})});" +
    "window.addEventListener('click',function(e){" +
    "var a=e.target&&e.target.closest?e.target.closest('a,area'):null;if(!a)return;e.preventDefault();" +
    "var h=(a.getAttribute('href')||a.getAttribute('xlink:href')||'').trim();if(!h)return;" +
    "if(h.charAt(0)==='#'){var id=h.slice(1);try{id=decodeURIComponent(id)}catch(_){}" +
    "var t=id?document.getElementById(id)||document.getElementsByName(id)[0]:document.documentElement;" +
    "if(t&&t.scrollIntoView)t.scrollIntoView();return}" +
    "if(h.slice(0,2)==='//')h='https:'+h;" +
    "say({tetherLink:k,web:/^(https?:\\/\\/|mailto:)/i.test(h),href:h})})})(" + JSON.stringify(key).replace(/</g, "\\u003c") + ")"
  );
}

const DOCTYPE = /^\s*<!doctype[^>]*>/i;

/** A whole document, or only a piece of one? */
export function isHtmlDocument(text: string): boolean {
  return DOCTYPE.test(text) || /<html[\s>]/i.test(text);
}

/** Where the tag that starts at `lt` ends, or -1. A ">" inside a quoted value does not end it. */
function tagEnd(text: string, lt: number): number {
  for (let i = lt + 1; i < text.length; i++) {
    if (text[i] === ">") return i + 1;
    if (text[i] !== "=") continue;
    let q = i + 1;
    while (q < text.length && /\s/.test(text[q])) q++;
    if (text[q] !== '"' && text[q] !== "'") continue;
    i = text.indexOf(text[q], q + 1);
    if (i < 0) return -1;
  }
  return -1;
}

/** What these hold is text, whatever it looks like. */
const RAW_TEXT = /^(?:style|script|title|textarea|xmp|noframes|noembed|iframe)$/i;

/**
 * The style sheets of a page with every "<" that looks like a tag written as CSS writes it. The
 * sanitizer drops a whole sheet for one of those, and a picture inside a sheet is full of them.
 * A "<style>" in a comment, a script or an attribute is not a sheet.
 */
export function calmStyles(text: string): string {
  let out = "";
  let at = 0; // up to here `out` has it
  let lt = text.indexOf("<");
  while (lt >= 0) {
    let next = lt + 1;
    if (text.startsWith("<!--", lt)) {
      // "<!-->" is a whole comment.
      const end = /-->|--!>/g;
      end.lastIndex = lt + 2;
      if (!end.exec(text)) break;
      next = end.lastIndex;
    } else if (/[a-z/]/i.test(text[lt + 1] ?? "")) {
      next = tagEnd(text, lt);
      if (next < 0) break;
      const name = /^<([a-z][^\s/>]*)/i.exec(text.slice(lt, lt + 16))?.[1] ?? "";
      if (RAW_TEXT.test(name)) {
        const close = new RegExp("</" + name + "(?=[\\s/>])", "gi");
        close.lastIndex = next;
        const end = close.exec(text);
        if (!end) break;
        if (/^style$/i.test(name)) {
          out += text.slice(at, next) + text.slice(next, end.index).replace(/<(?=[/\w!])/g, "\\3c ");
          at = end.index;
        }
        next = end.index;
      }
    }
    lt = text.indexOf("<", next);
  }
  return out + text.slice(at);
}

export function doctypeOf(text: string): string {
  return DOCTYPE.exec(text)?.[0] ?? "";
}

/** Does the page have something that a still preview leaves out? A guess, for one line above it. */
export function wantsToRun(text: string): boolean {
  return (
    /<script|<iframe|\son[a-z]+\s*=\s*["']/i.test(text) ||
    /\ssrc\s*=\s*["']?(?:https?:)?\/\/|<link[^<>]*\shref\s*=\s*["']?(?:https?:)?\/\/|url\(\s*["']?https?:|@import\s+["']https?:/i.test(text)
  );
}

/**
 * The document handed to the preview frame. The policy comes before anything of the file's own,
 * so no element of the file is parsed without it; a leading doctype stays first. `key`: new
 * for every document, letters, digits and hyphens; see linkOf. `mode`: still, and then `text` must
 * have been cleaned first; run, when the person said so; or a project's own page, with its own policy
 * and Tether's light or dark. `folderHref`: the folder it belongs to, see pageFolder.
 */
export function wrapHtml(text: string, theme: "dark" | "light", baseHref: string, key: string, mode: "still" | "run" | "page" = "still", folderHref = baseHref): string {
  const policy = mode === "page" ? pageCsp(baseHref) : previewCsp(folderHref, mode === "still" ? key : undefined);
  const csp = '<meta http-equiv="Content-Security-Policy" content="' + escAttr(policy) + '">';
  const scripts =
    mode === "still"
      ? '<script nonce="' + escAttr(key) + '">' + stillLinks(key) + "</" + "script>"
      : linkScript(key) + (mode === "page" ? "<script>" + NO_PEERS + "document.documentElement.setAttribute('data-theme','" + theme + "')</" + "script>" : "");
  const base = '<base href="' + escAttr(baseHref) + '">';
  const doctype = doctypeOf(text);
  const rest = text.slice(doctype.length);
  if (isHtmlDocument(text)) {
    // The file's own <base href> wins when it has one; the first base element counts.
    const ownBase = mode !== "still" && /<base\s[^>]*href\s*=/i.test(rest);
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

/** How much of a table is drawn: every cell is an element of the page, so a wide table shows fewer rows. */
export function tableShape(cols: number): { cols: number; rows: number } {
  const c = Math.max(1, Math.min(200, cols));
  return { cols: c, rows: Math.min(2000, Math.floor(60_000 / c)) };
}

// ---------------------------------------------------------------- pdf export

/** What the message about a saved PDF adds when pictures are missing in it. */
export function leftOut(large: number, unread: number): string {
  const say = (n: number, one: string, many: string): string => (n === 1 ? " One picture " + one : n ? " " + n + " pictures " + many : "");
  const said =
    say(large, "was too large and is left out.", "were too large and are left out.") +
    say(unread, "could not be read and is left out.", "could not be read and are left out.");
  return said && "." + said;
}

/**
 * The standalone document that is printed. The policy is the first thing in it: whatever the
 * Markdown brought along, printing it runs nothing and fetches nothing. The page size has a style
 * element of its own, because the Mac's web view gets it another way (`pdf.rs` takes it out).
 */
export function printDocument(title: string, bodyHtml: string, css: string, mathCss: string): string {
  return (
    '<!doctype html>\n<html lang="en">\n<head>\n' +
    "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:\">\n" +
    '<meta charset="utf-8">\n<meta name="viewport" content="width=device-width, initial-scale=1">\n' +
    "<title>" + escAttr(title) + "</title>\n" +
    '<style id="page">@page { size: A4; margin: 18mm 16mm; }</style>\n' +
    (mathCss ? "<style>" + mathCss + "</style>\n" : "") +
    "<style>" + css + "</style>\n</head>\n<body>\n<article>\n" + bodyHtml + "\n</article>\n</body>\n</html>\n"
  );
}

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
