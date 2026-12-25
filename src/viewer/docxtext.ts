// The text of a Word document: a zip with XML in it. No imports, so it can be tested without a DOM.
// Everything in the file is untrusted: each offset is checked, and unpacking stops at a limit.

export type Block =
  | { kind: "heading"; level: number; text: string }
  | { kind: "paragraph"; text: string }
  | { kind: "item"; level: number; text: string }
  | { kind: "table"; rows: string[][] };

const MB = 1024 * 1024;
const MAX_PART = 20 * MB;

// ---------------------------------------------------------------- zip

/** Unpack raw deflate, and stop as soon as more than `max` comes out. */
async function inflate(packed: Uint8Array, max: number): Promise<Uint8Array> {
  let at = 0;
  // In small pieces: one piece can become a thousand times as large before anybody can say stop.
  const source = new ReadableStream<Uint8Array<ArrayBuffer>>({
    pull(c) {
      if (at >= packed.length) return c.close();
      c.enqueue(new Uint8Array(packed.slice(at, at + 4096)));
      at += 4096;
    },
  });
  const reader = source.pipeThrough(new DecompressionStream("deflate-raw")).getReader();
  const parts: Uint8Array[] = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > max) {
      reader.cancel().catch(() => {});
      throw new Error("the document is too large");
    }
    parts.push(value);
  }
  const out = new Uint8Array(size);
  let to = 0;
  for (const p of parts) {
    out.set(p, to);
    to += p.length;
  }
  return out;
}

/** One file of a zip, or null when it holds none of that name. Throws for a zip that is not sound. */
export async function unzip(bytes: Uint8Array, name: string, max = MAX_PART): Promise<Uint8Array | null> {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const bad = (): never => {
    throw new Error("the zip is damaged");
  };
  const u16 = (o: number): number => (o >= 0 && o + 2 <= bytes.length ? view.getUint16(o, true) : bad());
  const u32 = (o: number): number => (o >= 0 && o + 4 <= bytes.length ? view.getUint32(o, true) : bad());

  // The end record is the last thing in the file, before a comment of at most 64 KB.
  let end = bytes.length - 22;
  const lowest = Math.max(0, end - 0xffff);
  while (end >= lowest && u32(end) !== 0x06054b50) end--;
  if (end < lowest) bad();
  const count = u16(end + 10);
  let at = u32(end + 16);
  const names = new TextDecoder();
  for (let i = 0; i < count; i++) {
    if (u32(at) !== 0x02014b50) bad();
    const nameLen = u16(at + 28);
    const next = at + 46 + nameLen + u16(at + 30) + u16(at + 32);
    if (next > bytes.length) bad();
    if (names.decode(bytes.subarray(at + 46, at + 46 + nameLen)) !== name) {
      at = next;
      continue;
    }
    if (u16(at + 8) & 1) throw new Error("the document is encrypted");
    const method = u16(at + 10);
    const packed = u32(at + 20);
    const local = u32(at + 42);
    if (u32(local) !== 0x04034b50) bad();
    const from = local + 30 + u16(local + 26) + u16(local + 28);
    if (from + packed > bytes.length) bad();
    const data = bytes.subarray(from, from + packed);
    if (method === 0) {
      if (data.length > max) throw new Error("the document is too large");
      return data;
    }
    return method === 8 ? inflate(data, max) : bad();
  }
  return null;
}

// ---------------------------------------------------------------- xml

const NAMED: Record<string, string> = { lt: "<", gt: ">", amp: "&", quot: '"', apos: "'" };

function decode(text: string): string {
  if (!text.includes("&")) return text;
  return text.replace(/&(?:#x([0-9a-f]{1,6})|#(\d{1,7})|(lt|gt|amp|quot|apos));/gi, (all, x?: string, d?: string, n?: string) => {
    if (n) return NAMED[n.toLowerCase()];
    const code = x ? parseInt(x, 16) : Number(d);
    return code > 0 && code <= 0x10ffff ? String.fromCodePoint(code) : all;
  });
}

interface Reader {
  /** `attr` reads an attribute by its full name. `empty`: the element closes itself. */
  open(name: string, attr: (name: string) => string | null, empty: boolean): void;
  close(name: string): void;
  text(t: string): void;
}

/** Walk the tags of a document. A document type, which could define entities, is not XML we read. */
function walk(xml: string, r: Reader): void {
  let i = 0;
  while (i < xml.length) {
    const lt = xml.indexOf("<", i);
    if (lt !== i) r.text(decode(xml.slice(i, lt < 0 ? xml.length : lt)));
    if (lt < 0) return;
    if (xml.startsWith("<!--", lt)) {
      const e = xml.indexOf("-->", lt + 4);
      if (e < 0) return;
      i = e + 3;
      continue;
    }
    if (xml.startsWith("<![CDATA[", lt)) {
      const e = xml.indexOf("]]>", lt + 9);
      if (e < 0) return;
      r.text(xml.slice(lt + 9, e));
      i = e + 3;
      continue;
    }
    if (xml[lt + 1] === "!") throw new Error("the document has a document type");
    // The end of the tag: a ">" in a quoted value does not count.
    let e = lt + 1;
    for (; e < xml.length && xml[e] !== ">"; e++) {
      if (xml[e] === '"' || xml[e] === "'") {
        const q = xml.indexOf(xml[e], e + 1);
        if (q < 0) return;
        e = q;
      }
    }
    if (e >= xml.length) return;
    i = e + 1;
    if (xml[lt + 1] === "?") continue;
    if (xml[lt + 1] === "/") {
      r.close(xml.slice(lt + 2, e).trim());
      continue;
    }
    const empty = xml[e - 1] === "/";
    const tag = xml.slice(lt + 1, empty ? e - 1 : e);
    const name = /^[^\s/]+/.exec(tag)?.[0] ?? "";
    const attr = (want: string): string | null => {
      for (const m of tag.slice(name.length).matchAll(/\s([^\s=]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g)) {
        if (m[1] === want) return decode(m[2] ?? m[3] ?? "");
      }
      return null;
    };
    r.open(name, attr, empty);
    if (empty) r.close(name);
  }
}

// ---------------------------------------------------------------- word

interface Style {
  based: string | null;
  /** 1 to 6; null when the style itself says nothing. */
  heading: number | null;
  item: number | null;
}

/** "heading 2" is the name in every language of Word; the id is what gets translated. */
function headingOf(name: string): number | null {
  if (/^title$/i.test(name)) return 1;
  const m = /^heading (\d)$/i.exec(name);
  return m ? Math.min(6, Math.max(1, Number(m[1]))) : null;
}

/** `outlineLvl` counts from 0, and 9 is plain text. */
function outline(v: string | null): number | null {
  const n = v === null ? NaN : Number(v);
  return n >= 0 && n < 9 ? Math.min(6, n + 1) : null;
}

const listLevel = (v: string | null): number => Math.min(8, Math.max(0, Math.floor(Number(v)) || 0));

function stylesOf(xml: string): Map<string, Style> {
  const out = new Map<string, Style>();
  let cur: Style | null = null;
  walk(xml, {
    open(name, attr) {
      if (name === "w:style") {
        cur = { based: null, heading: null, item: null };
        out.set(attr("w:styleId") ?? "", cur);
      } else if (!cur) return;
      else if (name === "w:name") cur.heading ??= headingOf(attr("w:val") ?? "");
      else if (name === "w:basedOn") cur.based = attr("w:val");
      else if (name === "w:outlineLvl") cur.heading ??= outline(attr("w:val"));
      else if (name === "w:numId") cur.item = attr("w:val") === "0" ? null : (cur.item ?? 0);
      else if (name === "w:ilvl") cur.item = listLevel(attr("w:val"));
    },
    close(name) {
      if (name === "w:style") cur = null;
    },
    text() {},
  });
  return out;
}

interface Para {
  text: string;
  style: string | null;
  heading: number | null;
  /** undefined: the paragraph says nothing about a list. null: it is in none. */
  item: number | null | undefined;
  level: number;
  /** How deep in runs: a tab stop of the paragraph has the same name as a tab in the text. */
  runs: number;
}

interface Table {
  rows: string[][];
  /** Paragraphs of the cell that is open. */
  cell: string[] | null;
}

/** What is not there for a reader: deleted or moved text, an older look, the copy for an old Word. */
const SKIPPED = new Set(["w:del", "w:moveFrom", "w:pPrChange", "w:rPrChange", "w:sectPrChange", "w:tblPrChange", "mc:Fallback"]);

/** The text of a document in the order it is written. */
export function docxBlocks(documentXml: string, stylesXml = ""): Block[] {
  const styles = stylesOf(stylesXml);
  /** What the style, or one it is based on, says. */
  const fromStyle = (id: string | null, what: "heading" | "item"): number | null => {
    for (let i = 0; id !== null && i < 10; i++) {
      const s = styles.get(id);
      if (!s) return null;
      if (s[what] !== null) return s[what];
      id = s.based;
    }
    return null;
  };
  const blocks: Block[] = [];
  const paras: Para[] = [];
  const tables: Table[] = [];
  let skip = 0;
  let inText = 0;
  const top = <T>(a: T[]): T | undefined => a[a.length - 1];

  const endPara = (p: Para): void => {
    const cell = top(tables)?.cell;
    if (cell) {
      cell.push(p.text);
      return;
    }
    if (!p.text.trim()) return;
    const heading = p.heading ?? fromStyle(p.style, "heading");
    const listed = p.item === undefined ? fromStyle(p.style, "item") : p.item;
    if (heading !== null) blocks.push({ kind: "heading", level: heading, text: p.text });
    else if (listed !== null) blocks.push({ kind: "item", level: p.item === undefined ? listed : p.level, text: p.text });
    else blocks.push({ kind: "paragraph", text: p.text });
  };

  walk(documentXml, {
    open(name, attr, empty) {
      if (SKIPPED.has(name)) skip++;
      if (skip) return;
      const p = top(paras);
      const t = top(tables);
      switch (name) {
        case "w:p":
          paras.push({ text: "", style: null, heading: null, item: undefined, level: 0, runs: 0 });
          break;
        case "w:pStyle":
          if (p) p.style = attr("w:val");
          break;
        case "w:outlineLvl":
          if (p) p.heading = outline(attr("w:val"));
          break;
        case "w:ilvl":
          if (p) p.level = listLevel(attr("w:val"));
          break;
        case "w:numId":
          if (p) p.item = attr("w:val") === "0" ? null : 0;
          break;
        case "w:r":
          if (p && !empty) p.runs++;
          break;
        case "w:t":
        case "m:t":
          if (!empty) inText++;
          break;
        case "w:tab":
          if (p?.runs) p.text += "\t";
          break;
        case "w:br":
        case "w:cr":
          if (p?.runs) p.text += "\n";
          break;
        case "w:noBreakHyphen":
          if (p?.runs) p.text += "-";
          break;
        case "w:tbl":
          tables.push({ rows: [], cell: null });
          break;
        case "w:tr":
          t?.rows.push([]);
          break;
        case "w:tc":
          if (t) t.cell = [];
          break;
      }
    },
    close(name) {
      if (SKIPPED.has(name)) {
        if (skip) skip--;
        return;
      }
      if (skip) return;
      const p = top(paras);
      const t = top(tables);
      if (name === "w:p") {
        if (paras.pop()) endPara(p!);
      } else if (name === "w:r") {
        if (p?.runs) p.runs--;
      } else if (name === "w:t" || name === "m:t") {
        if (inText) inText--;
      } else if (name === "w:tc" && t?.cell) {
        top(t.rows)?.push(t.cell.join("\n").trim());
        t.cell = null;
      } else if (name === "w:tbl" && tables.pop()) {
        const rows = t!.rows.filter((r) => r.some((c) => c));
        const outer = top(tables)?.cell;
        // A table in a cell becomes lines of that cell.
        if (outer) outer.push(...rows.map((r) => r.join("\t")));
        else if (rows.length) blocks.push({ kind: "table", rows });
      }
    },
    text(s) {
      const p = top(paras);
      if (inText && !skip && p) p.text += s;
    },
  });
  return blocks;
}

const MAX_BLOCKS = 5000;
/** Every cell is an element of the page, so all tables together have a limit. */
const MAX_CELLS = 60_000;
const MAX_ROWS = 2000;
const MAX_COLS = 200;

/** As much of a document as is drawn. `cut`: something was left out. */
export function fitBlocks(blocks: Block[], maxCells = MAX_CELLS): { blocks: Block[]; cut: boolean } {
  let cut = blocks.length > MAX_BLOCKS;
  let room = maxCells;
  const out: Block[] = [];
  for (const b of blocks.slice(0, MAX_BLOCKS)) {
    if (b.kind !== "table") {
      out.push(b);
      continue;
    }
    const rows: string[][] = [];
    for (const r of b.rows) {
      const cells = Math.min(MAX_COLS, r.length);
      if (cells < r.length) cut = true;
      if (rows.length >= MAX_ROWS || cells > room) {
        cut = true;
        break;
      }
      rows.push(cells < r.length ? r.slice(0, cells) : r);
      room -= cells;
    }
    if (rows.length) out.push({ kind: "table", rows });
  }
  return { blocks: out, cut };
}

/** Where the document itself lies in the zip. Almost always the same place, but only this list says so. */
export function mainPart(relsXml: string): string {
  let found = "word/document.xml";
  walk(relsXml, {
    open(name, attr) {
      if (name === "Relationship" && (attr("Type") ?? "").endsWith("/officeDocument")) {
        found = (attr("Target") ?? found).replace(/^\/+/, "");
      }
    },
    close() {},
    text() {},
  });
  return found;
}

/** The text of a .docx file. */
export async function docxText(bytes: Uint8Array): Promise<Block[]> {
  const part = async (name: string): Promise<string | null> => {
    const b = await unzip(bytes, name);
    if (!b) return null;
    return new TextDecoder(b[0] === 0xff && b[1] === 0xfe ? "utf-16le" : b[0] === 0xfe && b[1] === 0xff ? "utf-16be" : "utf-8").decode(b);
  };
  const main = mainPart((await part("_rels/.rels")) ?? "");
  const doc = await part(main);
  if (doc === null) throw new Error("there is no document in it");
  const styles = (await part(main.replace(/[^/]*$/, "styles.xml"))) ?? "";
  return docxBlocks(doc, styles);
}
