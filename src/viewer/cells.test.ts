import { describe, expect, it } from "vitest";
import { parseNotebook, plainOutput, type Output } from "./cells";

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
