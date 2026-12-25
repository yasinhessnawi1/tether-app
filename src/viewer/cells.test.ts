import MarkdownIt from "markdown-it";
import { describe, expect, it } from "vitest";
import { cutMarkup, parseNotebook, plainOutput, type Output } from "./cells";
import { isSvgData } from "./pure";

const book = (cells: unknown[], more: object = {}): string => JSON.stringify({ nbformat: 4, nbformat_minor: 5, metadata: {}, cells, ...more });
const read = (text: string) => {
  const nb = parseNotebook(text);
  if ("error" in nb) throw new Error(nb.error);
  return nb;
};
/** The one output of a code cell that has only this. */
const out = (output: object): Output | undefined => read(book([{ cell_type: "code", source: "", outputs: [output] }])).cells[0].outputs[0];
const data = (d: object) => out({ output_type: "display_data", data: d });

describe("parseNotebook", () => {
  it("cells, their text in either form, and the number of the run", () => {
    const nb = read(
      book([
        { cell_type: "markdown", source: ["# Title\n", "text"] },
        { cell_type: "code", source: "print(1)", execution_count: 7, outputs: [] },
        { cell_type: "code", source: "x", execution_count: null },
        { cell_type: "raw", source: "raw" },
        { cell_type: "unknown", source: 5 },
      ]),
    );
    expect(nb.cells.map((c) => [c.kind, c.source, c.count])).toEqual([
      ["markdown", "# Title\ntext", null],
      ["code", "print(1)", 7],
      ["code", "x", null],
      ["raw", "raw", null],
      ["raw", "", null],
    ]);
  });

  it("the language", () => {
    expect(read(book([])).lang).toBe("python");
    expect(read(book([], { metadata: { kernelspec: { language: "R" } } })).lang).toBe("R");
    expect(read(book([], { metadata: { kernelspec: { language: "R" }, language_info: { name: "julia" } } })).lang).toBe("julia");
  });

  it("says what is wrong", () => {
    const why = (t: string) => (parseNotebook(t) as { error: string }).error;
    expect(why("{")).toContain("not a notebook");
    expect(why("[]")).toContain("no cells");
    expect(why(JSON.stringify({ nbformat: 3, worksheets: [] }))).toContain("old format");
  });

  it("a pasted picture stands where the text names it", () => {
    const nb = read(
      book([
        {
          cell_type: "markdown",
          source: "![a](attachment:a.png) ![b](attachment:a.png.png) ![c](attachment:my%20b.png) ![d](attachment:none.png)",
          attachments: { "a.png": { "image/png": "QUJD" }, "a.png.png": { "image/png": "REVG" }, "my b.png": { "image/png": "R0hJ" } },
        },
      ]),
    );
    expect(nb.cells[0].source).toBe(
      "![a](data:image/png;base64,QUJD) ![b](data:image/png;base64,REVG) ![c](data:image/png;base64,R0hJ) ![d](attachment:none.png)",
    );
  });
});

describe("outputs", () => {
  it("text from the program", () => {
    expect(out({ output_type: "stream", name: "stdout", text: ["a\n", "b"] })).toEqual({ kind: "text", text: "a\nb" });
  });

  it("an error with its colours taken off", () => {
    expect(out({ output_type: "error", ename: "E", evalue: "v", traceback: ["\u001b[0;31mE\u001b[0m: v", "line"] })).toEqual({ kind: "error", text: "E: v\nline" });
    expect(out({ output_type: "error", ename: "E", evalue: "v" })).toEqual({ kind: "error", text: "E: v" });
  });

  it("a picture before everything else", () => {
    expect(data({ "image/png": "QUJD\nREVG\n", "text/html": "<b>x</b>", "text/plain": "<Figure>" })).toEqual({
      kind: "image",
      text: "data:image/png;base64,QUJDREVG",
      plain: "<Figure>",
    });
    expect(data({ "image/svg+xml": ["<svg>", "é</svg>"] })?.text).toBe("data:image/svg+xml," + encodeURIComponent("<svg>é</svg>"));
  });

  it("what only calls itself a picture is not one", () => {
    expect(data({ "image/png": 'x" onerror="y', "text/plain": "p" })).toEqual({ kind: "text", text: "p" });
    expect(data({ "image/svg+xml": "\ud800", "text/plain": "p" })).toEqual({ kind: "text", text: "p" });
    expect(data({ "image/x-other": "QUJD" })).toBeUndefined();
  });

  it("HTML keeps the plain text beside it, for when only a script is in it", () => {
    expect(data({ "text/html": ["<script>", "x()</script>"], "text/plain": ["a", "b"] })).toEqual({ kind: "html", text: "<script>x()</script>", plain: "ab" });
  });

  it("Markdown, formulas and plain text", () => {
    expect(data({ "text/markdown": "**x**", "text/plain": "p" })).toEqual({ kind: "markdown", text: "**x**" });
    expect(data({ "text/latex": "$$x$$" })).toEqual({ kind: "markdown", text: "$$x$$" });
    expect(out({ output_type: "execute_result", data: { "text/plain": "42" } })).toEqual({ kind: "text", text: "42" });
  });

  it("what cannot be shown is left out, and nonsense is no error", () => {
    expect(data({ "application/vnd.x+json": {} })).toBeUndefined();
    expect(read(book([{ cell_type: "code", source: "", outputs: [null, 5, {}, "x"] }, null, 3])).cells.map((c) => c.outputs.length)).toEqual([0, 0, 0]);
  });
});

describe("plainOutput", () => {
  it("drops colours and window titles, and keeps the last state of a progress bar", () => {
    expect(plainOutput("\u001b[1;32mok\u001b[0m \u001b]0;title\u0007end")).toBe("ok end");
    expect(plainOutput(" 10%\r 50%\r100%\ndone\r\n")).toBe("100%\ndone\n");
    expect(plainOutput("[1, 2] a[0m]")).toBe("[1, 2] a[0m]");
  });
});

describe("an attached drawing", () => {
  it("becomes a picture in the Markdown, also with parentheses in it", () => {
    const svg = "<svg xmlns='http://www.w3.org/2000/svg'><g transform='rotate(4)) translate(1'/></svg>";
    const nb = parseNotebook(
      JSON.stringify({ nbformat: 4, cells: [{ cell_type: "markdown", source: "![p](attachment:a.svg)", attachments: { "a.svg": { "image/svg+xml": svg } } }] }),
    );
    if ("error" in nb) throw new Error(nb.error);
    // As the preview has it (`markdown.ts`).
    const md = new MarkdownIt();
    const valid = md.validateLink;
    md.validateLink = (url) => valid(url) || isSvgData(url);
    const src = /^<p><img src="([^"]*)" alt="p"><\/p>\n$/.exec(md.render(nb.cells[0].source))?.[1] ?? "";
    expect(decodeURIComponent(src.slice(src.indexOf(",") + 1))).toBe(svg);
  });
});

describe("cutMarkup", () => {
  const rows = (n: number) => "<table><tbody>" + "<tr><td>1</td><td>2</td></tr>".repeat(n) + "</tbody></table><p>end</p>";
  it("leaves what fits as it is", () => {
    expect(cutMarkup(rows(3), 100)).toEqual({ html: rows(3), tags: 12, cut: false });
    expect(cutMarkup("a < b <!-- <td> --> &lt;", 0)).toEqual({ html: "a < b <!-- <td> --> &lt;", tags: 0, cut: false });
  });
  it("cuts a table between two rows", () => {
    const got = cutMarkup(rows(1000), 10);
    expect(got).toEqual({ html: "<table><tbody>" + "<tr><td>1</td><td>2</td></tr>".repeat(2), tags: 10, cut: true });
    // After the table, not back in it.
    expect(cutMarkup(rows(1) + "<p>more</p>", 6).html).toBe(rows(1));
  });
  it("cuts long text, and does not count a script as text", () => {
    expect(cutMarkup("<pre>" + "x".repeat(50) + "</pre>", 10, 20)).toEqual({ html: "<pre>" + "x".repeat(20), tags: 1, cut: true });
    const script = "<script>" + "<td>".repeat(50) + "</script><b>x</b>";
    expect(cutMarkup(script, 10, 20)).toEqual({ html: script, tags: 2, cut: false });
  });
  it("is quick with a large one", () => {
    const t0 = Date.now();
    for (const piece of ["<td>x</td>", "<", "<a", "<!--", "<script>", "x"]) cutMarkup(piece.repeat(500_000), 60_000);
    expect(Date.now() - t0).toBeLessThan(3000);
  });
});
