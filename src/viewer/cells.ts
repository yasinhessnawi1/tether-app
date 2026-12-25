// A Jupyter notebook as cells to draw. Nothing of it is run. No imports beside other pure files.
import { stripBom } from "./pure";

export interface Output {
  /** For "image", `text` is a data URI; "none" is a kind that is not shown. */
  kind: "text" | "error" | "image" | "html" | "markdown" | "none";
  text: string;
  /** What to show when nothing is left of the HTML without its scripts. */
  plain?: string;
}

export interface Cell {
  kind: "markdown" | "code" | "raw";
  source: string;
  /** The number of the run, when the cell was run. */
  count: number | null;
  outputs: Output[];
}

export type Notebook = { lang: string; cells: Cell[] } | { error: string };

type Obj = Record<string, unknown>;
const obj = (v: unknown): Obj => (typeof v === "object" && v !== null && !Array.isArray(v) ? (v as Obj) : {});
const list = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
/** The format allows a text to be written as a list of lines. */
const joined = (v: unknown): string =>
  typeof v === "string" ? v : Array.isArray(v) ? v.filter((x) => typeof x === "string").join("") : "";

/** Output as a terminal would leave it: no colour codes, and of a progress bar only its last state. */
export function plainOutput(text: string): string {
  const bare = text
    .replace(/\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)/g, "")
    .replace(/\x1b\[[0-?]*[ -/]*[@-~]/g, "")
    .replace(/\x1b[@-Z\\-_]/g, "");
  if (!bare.includes("\r")) return bare;
  return bare
    .split("\n")
    .map((l) => {
      const line = l.replace(/\r+$/, "");
      return line.slice(line.lastIndexOf("\r") + 1);
    })
    .join("\n");
}

const RASTER = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/** The picture as a data URI, or null when it is not one. */
function pictureUri(type: string, v: unknown): string | null {
  const text = joined(v);
  if (!text) return null;
  if (type === "image/svg+xml") {
    try {
      return "data:image/svg+xml," + encodeURIComponent(text);
    } catch {
      return null; // half a character
    }
  }
  if (!RASTER.includes(type)) return null;
  const b64 = text.replace(/\s+/g, "");
  return /^[A-Za-z0-9+/]+={0,2}$/.test(b64) ? "data:" + type + ";base64," + b64 : null;
}

function picture(data: Obj): string | null {
  for (const type of [...RASTER, "image/svg+xml"]) {
    const uri = pictureUri(type, data[type]);
    if (uri) return uri;
  }
  return null;
}

/** Of the forms one result comes in, the best that can be shown. */
function shown(data: Obj): Output {
  const plain = plainOutput(joined(data["text/plain"]));
  const image = picture(data);
  if (image) return { kind: "image", text: image, plain };
  const html = joined(data["text/html"]);
  if (html.trim()) return { kind: "html", text: html, plain };
  const md = joined(data["text/markdown"]) || joined(data["text/latex"]);
  if (md.trim()) return { kind: "markdown", text: md };
  return plain ? { kind: "text", text: plain } : { kind: "none", text: "" };
}

function output(raw: unknown): Output {
  const o = obj(raw);
  switch (o.output_type) {
    case "stream":
      return { kind: "text", text: plainOutput(joined(o.text)) };
    case "error": {
      const trace = list(o.traceback).filter((x) => typeof x === "string").join("\n");
      return { kind: "error", text: plainOutput(trace || [o.ename, o.evalue].filter((x) => typeof x === "string").join(": ")) };
    }
    case "execute_result":
    case "display_data":
      return shown(obj(o.data));
    default:
      return { kind: "none", text: "" };
  }
}

/** Put the pictures that were pasted into a cell where its text names them. */
function withAttachments(source: string, attachments: Obj): string {
  if (!source.includes("attachment:")) return source;
  let out = source;
  // The longest name first: one name may be the beginning of another.
  for (const name of Object.keys(attachments).sort((a, b) => b.length - a.length)) {
    const uri = picture(obj(attachments[name]));
    if (!uri) continue;
    for (const n of new Set([name, encodeURI(name)])) if (n) out = out.replaceAll("attachment:" + n, () => uri);
  }
  return out;
}

export function parseNotebook(text: string): Notebook {
  let doc: Obj;
  try {
    doc = obj(JSON.parse(stripBom(text)));
  } catch (e) {
    return { error: "This is not a notebook: " + (e instanceof Error ? e.message : String(e)) + ". Source shows its text." };
  }
  if (typeof doc.nbformat === "number" && doc.nbformat < 4) return { error: "This notebook is in an old format. Source shows its text." };
  if (!Array.isArray(doc.cells)) return { error: "This is not a notebook: it has no cells. Source shows its text." };
  const meta = obj(doc.metadata);
  const lang = [obj(meta.language_info).name, obj(meta.kernelspec).language].find((x) => typeof x === "string" && x) as string | undefined;
  const cells = doc.cells.map((raw): Cell => {
    const c = obj(raw);
    const kind = c.cell_type === "markdown" || c.cell_type === "code" ? c.cell_type : "raw";
    const source = joined(c.source);
    return {
      kind,
      source: kind === "markdown" ? withAttachments(source, obj(c.attachments)) : source,
      count: typeof c.execution_count === "number" ? c.execution_count : null,
      outputs: kind === "code" ? list(c.outputs).map(output).filter((o) => o.kind !== "none") : [],
    };
  });
  return { lang: lang ?? "python", cells };
}
