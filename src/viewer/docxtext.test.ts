import { describe, expect, it } from "vitest";
import { docxBlocks, docxText, fitBlocks, mainPart, unzip, type Block } from "./docxtext";

const bytes = (s: string): Uint8Array<ArrayBuffer> => new TextEncoder().encode(s) as Uint8Array<ArrayBuffer>;

async function deflate(data: Uint8Array<ArrayBuffer>): Promise<Uint8Array<ArrayBuffer>> {
  const out = new Blob([data]).stream().pipeThrough(new CompressionStream("deflate-raw"));
  return new Uint8Array(await new Response(out).arrayBuffer());
}

/** A small zip. `method` 0 stores, 8 packs. */
async function zip(files: Record<string, string | Uint8Array<ArrayBuffer>>, method = 8, comment = ""): Promise<Uint8Array> {
  const parts: number[] = [];
  const central: number[] = [];
  const u16 = (n: number) => [n & 255, (n >> 8) & 255];
  const u32 = (n: number) => [...u16(n & 0xffff), ...u16((n >>> 16) & 0xffff)];
  const push = (to: number[], more: Iterable<number>) => {
    for (const b of more) to.push(b);
  };
  for (const [name, content] of Object.entries(files)) {
    const raw = typeof content === "string" ? bytes(content) : content;
    const data = method === 8 ? await deflate(raw) : raw;
    const at = parts.length;
    const about = [...u16(0), ...u16(method), ...u32(0), ...u32(0), ...u32(data.length), ...u32(raw.length), ...u16(name.length)];
    push(parts, [0x50, 0x4b, 3, 4, ...u16(20), ...about, ...u16(3), ...bytes(name), 1, 2, 3]);
    push(parts, data);
    push(central, [0x50, 0x4b, 1, 2, ...u16(20), ...u16(20), ...about, ...u16(0), ...u16(0), ...u16(0), ...u16(0), ...u32(0), ...u32(at), ...bytes(name)]);
  }
  const at = parts.length;
  push(parts, central);
  const n = Object.keys(files).length;
  push(parts, [0x50, 0x4b, 5, 6, ...u16(0), ...u16(0), ...u16(n), ...u16(n), ...u32(central.length), ...u32(at), ...u16(comment.length), ...bytes(comment)]);
  return new Uint8Array(parts);
}

const text = (b: Uint8Array | null): string | null => (b ? new TextDecoder().decode(b) : null);

describe("unzip", () => {
  it.each([0, 8])("method %i", async (method) => {
    const z = await zip({ "a.txt": "first", "dir/b.txt": "second ".repeat(5000) }, method, "a comment");
    expect(text(await unzip(z, "a.txt"))).toBe("first");
    expect(text(await unzip(z, "dir/b.txt"))).toBe("second ".repeat(5000));
    expect(await unzip(z, "c.txt")).toBeNull();
  });

  it("stops when more comes out than allowed, whatever the zip says about its size", async () => {
    const z = await zip({ big: new Uint8Array(3_000_000) });
    expect(z.length).toBeLessThan(10_000);
    await expect(unzip(z, "big", 1_000_000)).rejects.toThrow("too large");
    expect((await unzip(z, "big", 3_000_000))?.length).toBe(3_000_000);
    await expect(unzip(await zip({ big: new Uint8Array(2000) }, 0), "big", 1000)).rejects.toThrow("too large");
  });

  it("offsets that lead out of the file are an error, not a crash", async () => {
    const z = await zip({ a: "hello" }, 0);
    const end = z.length - 22;
    const broken = (at: number, value: number): Uint8Array => {
      const b = z.slice();
      new DataView(b.buffer).setUint32(at, value, true);
      return b;
    };
    const central = new DataView(z.buffer).getUint32(end + 16, true);
    for (const b of [broken(end + 16, 0xfffffff0), broken(central + 42, 0xfffffff0), broken(central + 20, 0xfffffff0), broken(central, 0), z.slice(0, 30), new Uint8Array(0), bytes("not a zip at all, but long enough to be one")]) {
      await expect(unzip(b, "a")).rejects.toThrow("damaged");
    }
  });

  it("damaged and encrypted content", async () => {
    const z = await zip({ a: "hello ".repeat(50) });
    const hurt = z.slice();
    hurt.fill(0xff, 34, 40);
    await expect(unzip(hurt, "a")).rejects.toThrow();
    const locked = z.slice();
    locked[new DataView(z.buffer).getUint32(z.length - 6, true) + 8] = 1;
    await expect(unzip(locked, "a")).rejects.toThrow("encrypted");
  });
});

const doc = (body: string): string => '<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="x"><w:body>' + body + "</w:body></w:document>";
const p = (t: string, props = ""): string => "<w:p>" + (props ? "<w:pPr>" + props + "</w:pPr>" : "") + '<w:r><w:t xml:space="preserve">' + t + "</w:t></w:r></w:p>";
const STYLES =
  '<w:styles><w:style w:type="paragraph" w:styleId="Overskrift2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/></w:style>' +
  '<w:style w:styleId="Mine"><w:name w:val="My own"/><w:basedOn w:val="Overskrift2"/></w:style>' +
  '<w:style w:styleId="Tittel"><w:name w:val="Title"/></w:style>' +
  '<w:style w:styleId="Punkt"><w:name w:val="List Bullet"/><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="4"/></w:numPr></w:pPr></w:style>' +
  '<w:style w:styleId="Loop"><w:name w:val="loop"/><w:basedOn w:val="Loop"/></w:style></w:styles>';
const blocks = (body: string) => docxBlocks(doc(body), STYLES);

describe("docxBlocks", () => {
  it("headings by the name of the style, whatever language its id is in", () => {
    expect(
      blocks(p("A", '<w:pStyle w:val="Tittel"/>') + p("B", '<w:pStyle w:val="Overskrift2"/>') + p("C", '<w:pStyle w:val="Mine"/>') + p("D", '<w:outlineLvl w:val="0"/>') + p("E", '<w:pStyle w:val="Loop"/>')),
    ).toEqual([
      { kind: "heading", level: 1, text: "A" },
      { kind: "heading", level: 2, text: "B" },
      { kind: "heading", level: 2, text: "C" },
      { kind: "heading", level: 1, text: "D" },
      { kind: "paragraph", text: "E" },
    ]);
  });

  it("lists, from the paragraph or from its style, and taken off again", () => {
    expect(
      blocks(
        p("one", '<w:numPr><w:ilvl w:val="2"/><w:numId w:val="1"/></w:numPr>') +
          p("two", '<w:pStyle w:val="Punkt"/>') +
          p("three", '<w:pStyle w:val="Punkt"/><w:numPr><w:numId w:val="0"/></w:numPr>'),
      ),
    ).toEqual([
      { kind: "item", level: 2, text: "one" },
      { kind: "item", level: 1, text: "two" },
      { kind: "paragraph", text: "three" },
    ]);
  });

  it("tabs and line breaks of the text, not the tab stops of the paragraph", () => {
    expect(
      blocks('<w:p><w:pPr><w:tabs><w:tab w:val="left" w:pos="720"/></w:tabs></w:pPr><w:r><w:t>a</w:t><w:tab/><w:t>b</w:t><w:br/><w:t>c</w:t></w:r></w:p>'),
    ).toEqual([{ kind: "paragraph", text: "a\tb\nc" }]);
  });

  it("deleted text, field codes and the copy for an old Word are not text", () => {
    expect(
      blocks(
        "<w:p><w:r><w:t>keep </w:t></w:r><w:del><w:r><w:delText>gone</w:delText><w:t>gone</w:t></w:r></w:del>" +
          "<w:ins><w:r><w:t>new </w:t></w:r></w:ins><w:r><w:instrText>PAGE</w:instrText></w:r><w:moveFrom><w:r><w:t>moved</w:t></w:r></w:moveFrom>" +
          "<mc:AlternateContent><mc:Choice><w:r><w:t>once</w:t></w:r></mc:Choice><mc:Fallback><w:r><w:t>twice</w:t></w:r></mc:Fallback></mc:AlternateContent></w:p>",
      ),
    ).toEqual([{ kind: "paragraph", text: "keep new once" }]);
    // A deleted paragraph mark is an empty element.
    expect(blocks("<w:p><w:pPr><w:rPr><w:del w:id='1'/></w:rPr></w:pPr><w:r><w:t>still here</w:t></w:r></w:p>" + p("next"))).toHaveLength(2);
  });

  it("tables, and a table in a cell", () => {
    const cell = (inner: string) => "<w:tc>" + inner + "</w:tc>";
    const inner = "<w:tbl><w:tr>" + cell(p("x")) + cell(p("y")) + "</w:tr></w:tbl>";
    expect(blocks("<w:tbl><w:tr>" + cell(p("a") + p("b")) + cell(p("c")) + "</w:tr><w:tr>" + cell(inner + "<w:p/>") + cell(p("d")) + "</w:tr></w:tbl>" + p("after"))).toEqual([
      { kind: "table", rows: [["a\nb", "c"], ["x\ty", "d"]] },
      { kind: "paragraph", text: "after" },
    ]);
  });

  it("the five entities and numbers, and nothing else", () => {
    expect(blocks(p("&lt;b&gt; &amp;amp; &#229;&#xF8; &unknown; &#99999999;"))).toEqual([{ kind: "paragraph", text: "<b> &amp; åø &unknown; &#99999999;" }]);
    expect(blocks('<w:p w:x="a>b"><w:r><w:t><![CDATA[<raw>]]></w:t></w:r></w:p>')).toEqual([{ kind: "paragraph", text: "<raw>" }]);
    expect(() => docxBlocks('<!DOCTYPE x [<!ENTITY a "b">]>' + doc(p("&a;")))).toThrow("document type");
  });

  it("broken XML ends without an error or a long wait", () => {
    const t0 = Date.now();
    for (const s of ["<w:p><w:r><w:t>x", "</w:p></w:tc></w:tbl>", "<", '<w:p a="', "<w:tc><w:p>", "<w:p " + "a ".repeat(200_000) + ">", "<w:p><w:pStyle " + "a".repeat(400_000) + "/></w:p>", "<w:p>".repeat(100_000)]) {
      expect(() => docxBlocks(s)).not.toThrow();
    }
    expect(Date.now() - t0).toBeLessThan(3000);
  });
});

describe("fitBlocks", () => {
  const table = (rows: number, cols: number): Block => ({ kind: "table", rows: Array.from({ length: rows }, () => Array(cols).fill("x")) });
  const cells = (b: Block[]) => b.reduce((n, x) => n + (x.kind === "table" ? x.rows.reduce((m, r) => m + r.length, 0) : 0), 0);
  it("a usual document stays whole", () => {
    const blocks: Block[] = [{ kind: "paragraph", text: "a" }, table(20, 5), { kind: "heading", level: 1, text: "b" }];
    expect(fitBlocks(blocks)).toEqual({ blocks, cut: false });
  });
  it("all tables together have one limit, and the text goes on after it", () => {
    const end: Block = { kind: "paragraph", text: "end" };
    const got = fitBlocks([...Array.from({ length: 4000 }, () => table(100, 10)), end]);
    expect(cells(got.blocks)).toBe(60_000);
    expect(got.cut).toBe(true);
    expect(got.blocks[got.blocks.length - 1]).toBe(end);
  });
  it("a long table, a wide one, and many paragraphs", () => {
    expect(cells(fitBlocks([table(9000, 1)]).blocks)).toBe(2000);
    expect(cells(fitBlocks([table(2, 900)]).blocks)).toBe(400);
    const many = fitBlocks(Array.from({ length: 5001 }, (): Block => ({ kind: "paragraph", text: "x" })));
    expect([many.blocks.length, many.cut]).toEqual([5000, true]);
  });
});

describe("docxText", () => {
  it("reads a whole document, wherever its main part lies", async () => {
    const rels = '<Relationships><Relationship Id="r2" Type="http://x/other" Target="no.xml"/><Relationship Id="r1" Type="http://x/officeDocument" Target="/word/document2.xml"/></Relationships>';
    expect(mainPart(rels)).toBe("word/document2.xml");
    expect(mainPart("")).toBe("word/document.xml");
    const z = await zip({ "_rels/.rels": rels, "word/document2.xml": doc(p("Hei på deg", '<w:pStyle w:val="Overskrift2"/>')), "word/styles.xml": STYLES });
    expect(await docxText(z)).toEqual([{ kind: "heading", level: 2, text: "Hei på deg" }]);
  });
  it("a zip without a document is an error", async () => {
    await expect(docxText(await zip({ "a.txt": "x" }))).rejects.toThrow("no document");
  });
});
