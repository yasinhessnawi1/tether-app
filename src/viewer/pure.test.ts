import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  ID_PREFIX,
  MD_SANITIZE,
  attrFetches,
  calmStyles,
  detectDelimiter,
  detectEol,
  extOf,
  fileUrlOf,
  folderUrl,
  fitScale,
  frontMatterToFence,
  hasMath,
  heldBack,
  hostOf,
  inlineFontFaces,
  isOwnHost,
  isPdfMagic,
  isPlaylist,
  isSvgData,
  isWebSource,
  kindOf,
  leftOut,
  mermaidFetches,
  namesOwnHost,
  networkRefs,
  onceHeard,
  fileIn,
  roomFor,
  sheetWithFiles,
  pageCsp,
  parseDelimited,
  hasFrames,
  pageFolder,
  previewCsp,
  printDocument,
  sameStamp,
  slug,
  stripBom,
  styleFetches,
  tableShape,
  toDiskText,
  toEditorText,
  wantsToRun,
  whatIs,
  opensElsewhere,
  woff2Urls,
  wrapHtml,
  isWebLink,
  isStill,
  linkOf,
  zoomStep,
} from "./pure";

const require = createRequire(import.meta.url);

describe("kindOf", () => {
  const table: [string, string][] = [
    ["README.md", "markdown"],
    ["notes.MARKDOWN", "markdown"],
    ["page.mdx", "markdown"],
    ["plot.PNG", "image"],
    ["logo.svg", "image"],
    ["report.pdf", "pdf"],
    ["index.html", "html"],
    ["index.htm", "html"],
    ["data.csv", "csv"],
    ["data.tsv", "csv"],
    ["data.tab", "csv"],
    ["photo.HEIC", "image"],
    ["scan.tiff", "image"],
    ["package.json", "json"],
    ["session.jsonl", "json"],
    ["map.geojson", "json"],
    ["work.ipynb", "notebook"],
    ["memo.m4a", "audio"],
    ["clip.MOV", "video"],
    ["letter.docx", "docx"],
    ["letter.doc", "text"],
    ["flow.mmd", "mermaid"],
    ["flow.mermaid", "mermaid"],
    ["main.rs", "text"],
    ["Makefile", "text"],
    [".gitignore", "text"],
    ["archive.tar.gz", "text"],
  ];
  it.each(table)("%s -> %s", (name, want) => {
    expect(kindOf(name)).toBe(want);
  });

  it("extOf", () => {
    expect(["a.MD", ".gitignore", "a", "a.", "a.tar.gz", ".env.local"].map(extOf)).toEqual(["md", "", "", "", "gz", "local"]);
  });
});

describe("whatIs", () => {
  const table: [string, string][] = [
    ["a.xlsx", "Excel workbook"],
    ["a.doc", "Word document"],
    ["a.docx", "Word document"],
    ["a.tar.gz", "Archive"],
    ["a.heic", "Picture"],
    ["a.webm", "Video"],
    ["a.mkv", "Video"],
    ["a.ogg", "Sound"],
    ["a.sqlite", "Database"],
    ["report.pdf", "Binary file"],
    ["Makefile", "Binary file"],
    [".gitignore", "Binary file"],
  ];
  it.each(table)("%s -> %s", (name, want) => {
    expect(whatIs(name)).toBe(want);
  });
});

describe("opensElsewhere", () => {
  it("offers another app for data, never for what could be a program", () => {
    for (const name of ["a.xlsx", "b.ZIP", "c.mkv", "d.heic", "e.pages", "f.pdf"]) expect(opensElsewhere(name), name).toBe(true);
    for (const name of ["Makefile", "run", ".x", "a.exe", "a.EXE", "a.app", "a.command", "a.sh", "a.bat", "a.scr", "a.lnk", "a.jar", "a.dmg", "a.pkg", "a.msi", "a.desktop", "a.AppImage", "a.workflow", "a.terminal", "a.zip.exe", "a.pdf ", "a.xlsm", "a.dylib"])
      expect(opensElsewhere(name), name).toBe(false);
  });
});

describe("isPlaylist", () => {
  const table: [string, boolean][] = [
    ["#EXTM3U\n#EXT-X", true],
    ["\uFEFF#EXTM3U", true],
    ["\r\n  #extm3u", true],
    ["RIFF\u0024WAVE", false],
    ["ID3 #EXTM3U", false],
    ["", false],
  ];
  it.each(table)("%j -> %s", (head, want) => {
    expect(isPlaylist(head)).toBe(want);
  });
});

describe("the size of a picture", () => {
  it("steps up and down, and stops at both ends", () => {
    expect([1, 0.33, 1.99, 8, 20].map((s) => zoomStep(s, 1))).toEqual([1.5, 0.5, 2, 8, 8]);
    expect([1, 0.33, 2.01, 0.1, 0.01].map((s) => zoomStep(s, -1))).toEqual([0.75, 0.25, 2, 0.1, 0.1]);
  });
  it("a size that is a step but for rounding moves on", () => {
    expect(zoomStep(0.50001, -1)).toBe(0.25);
    expect(zoomStep(0.49999, 1)).toBe(0.75);
  });
  it("fits without making a small one larger", () => {
    expect(fitScale(2000, 1000, 500, 500)).toBe(0.25);
    expect(fitScale(1000, 2000, 500, 500)).toBe(0.25);
    expect(fitScale(16, 16, 500, 500)).toBe(1);
    expect(fitScale(0, 0, 500, 500)).toBe(1);
    expect(fitScale(10, 10, 0, 0)).toBe(1);
  });
});

describe("isSvgData", () => {
  it("knows a drawing inside its own address, and nothing else", () => {
    expect(isSvgData("data:image/svg+xml,%3Csvg%3E")).toBe(true);
    expect(isSvgData("data:image/svg+xml;base64,QUJD")).toBe(true);
    for (const u of ["data:text/html,x", "data:image/svg+xmlx,", "https://example.com/data:image/svg+xml,", ""]) expect(isSvgData(u)).toBe(false);
  });
});

describe("tableShape", () => {
  it("keeps the number of cells bounded", () => {
    expect(tableShape(3)).toEqual({ cols: 3, rows: 2000 });
    expect(tableShape(100)).toEqual({ cols: 100, rows: 600 });
    expect(tableShape(20000)).toEqual({ cols: 200, rows: 300 });
    expect(tableShape(0)).toEqual({ cols: 1, rows: 2000 });
  });
});

describe("what would load something", () => {
  const styles: [string, boolean][] = [
    ["color:red;text-align:center", false],
    ["height:0.8em;vertical-align:-0.2em", false],
    ["fill:url(#shade)", false],
    ["fill:url( '#shade' ) red", false],
    ["background:url(https://example.com/a.png)", true],
    ["background:URL (a.png)", true],
    ["background:u\\72l(https://example.com/a.png)", true],
    ["background-image:image-set('a.png' 1x)", true],
    ["fill:url(#a);background:url(//example.com/a)", true],
    ["fill:url(#a\\29);b:url(x)", true],
  ];
  it.each(styles)("style %j -> %s", (css, want) => {
    expect(styleFetches(css)).toBe(want);
  });

  const attrs: [string, string, string, boolean][] = [
    ["p", "style", "background:url(x)", true],
    ["rect", "fill", "url(#grad)", false],
    ["rect", "fill", "#abc", false],
    ["rect", "mask", "url(https://example.com/m.png)", true],
    ["path", "marker-end", "url(#arrow)", false],
    ["path", "marker-end", "url(other.svg#arrow)", true],
    ["image", "href", "https://example.com/a.png", true],
    ["image", "xlink:href", "a.png", true],
    ["image", "xlink:href", "data:image/png;base64,AA", false],
    ["use", "href", "#shape", false],
    ["use", "href", "data:text/html,x", true],
    ["a", "href", "https://example.com/", false],
    ["p", "title", "url(x)", false],
  ];
  it.each(attrs)("<%s %s=%j> -> %s", (tag, name, value, want) => {
    expect(attrFetches(tag, name, value)).toBe(want);
  });

  const sources: [string, boolean][] = [
    ["https://example.com/a.png", true],
    ["  HTTP://example.com/a.png", true],
    ["//example.com/a.png", true],
    ["asset://localhost/x.png", true],
    ["file:///a/b.png", false],
    ["data:image/png;base64,AA", false],
    ["img/a.png", false],
    ["/a/b.png", false],
    ["", false],
  ];
  it.each(sources)("source %j -> %s", (src, want) => {
    expect(isWebSource(src)).toBe(want);
  });

  it("names the server", () => {
    expect(hostOf("https://img.example.com/badge.svg?x=1")).toBe("img.example.com");
    expect(hostOf("//example.com/a")).toBe("example.com");
    expect(hostOf("a.png")).toBe("");
  });

  it("the sanitizer keeps nothing but <img> that loads", () => {
    for (const t of ["video", "audio", "source", "track", "picture"]) expect(MD_SANITIZE.FORBID_TAGS).toContain(t);
    for (const a of ["srcset", "poster", "background"]) expect(MD_SANITIZE.FORBID_ATTR).toContain(a);
  });
});

describe("mermaidFetches", () => {
  const plain = [
    "graph TD\n  A[Start] --> B[End]",
    "sequenceDiagram\n  Alice->>Bob: hello",
    "graph LR\n  A[\"line<br/>break <b>bold</b>\"] --> B{{an img in words}}",
    "classDiagram\n  Animal <|-- Duck\n  class Box~T~",
    "graph TD\n  A@{ shape: cyl, label: \"Store\" }\n  style A fill:#f9f,stroke:#333",
    "graph TD\n  A --> B\n  click A href \"https://example.com/\"",
    "graph TD\n  A[\"C:\\\\temp\\\\new\"]",
    // Words that only look like something that loads.
    "classDiagram\n  Order ..> Cart : <<use>>\n  class Shape { <<object>> }",
    "classDiagram\n  Animal <|-- Duck\n  Duck : +String data = 3\n  Duck : ~int src = 1",
    "sequenceDiagram\n  A->>B: line one<br/>send data = 5",
    'graph LR\n  A["src = main.ts"] <--> B',
    'graph TD\n  A["fetch url(x)"] --> B["url(path, opts)"]',
    'graph TD\n  A["List<Image> and Map<String, Object>"] --> B{"a < input"}',
    'graph TD\n  A@{ shape: cyl, label: "the img folder" }\n  B["src/img/a.png"] --> C["save the img"]',
    'sequenceDiagram\n  participant A\n  properties A: {"class": "x", "icon": "@clock"}\n  A->>B: details of B: none',
    "sequenceDiagram\n  participant details\n  details->>A: hi\n  A->>details: the properties of it",
    "graph TD\n  A[properties] --> B[details: more]",
    "%%{init: {'theme': 'forest'}}%%\ngraph TD\n  A --> B",
  ];
  it.each(plain)("%j is drawn", (text) => {
    expect(mermaidFetches(text)).toBe(false);
  });
  const loads = [
    'graph TD\n  A@{ img: "https://example.com/a.png" }',
    "graph TD\n  A@{ \"img\": 'https://example.com/a.png' }",
    'graph TD\n  A@{ "\\x69mg": "https://example.com/a.png" }',
    'graph TD\n  A@{ "\\u0069mg": "https://example.com/a.png" }',
    "graph TD\n  A@{ ? img\n : x }",
    'graph TD\n  A["<img src=https://example.com/a.png>"]',
    "graph TD\n  A[\"<table background='//example.com/a'>\"]",
    "graph TD\n  A\n  style A background:url(https://example.com/a)",
    "graph TD\n  A\n  style A background:u\\72l(https://example.com/a)",
    'graph TD\n  A["<b style=\'background:&#117;rl(//example.com/a)\'>x</b>"]',
    'graph TD\n  A["<b style=\'background:url&lpar;//example.com/a)\'>x</b>"]',
    '%%{init: {"themeCSS": "@import \'https://example.com/a.css\'"}}%%\ngraph TD\n A',
    '%%{init: {"themeCSS": "a{b:\\u0075rl(//example.com/a)}"}}%%\ngraph TD\n A',
    'sequenceDiagram\n  participant A\n  properties A: {"icon":"https://example.com/p.png"}\n  A->>A: hi',
    'sequenceDiagram\n  properties A: {"icon" : " //example.com/p.png"}',
    'sequenceDiagram\n  PROPERTIES A: {"\\u0069con":"https://example.com/p.png"}',
    'sequenceDiagram\n  properties A: {"icon":"@a","icon":"https://example.com/p.png"}',
    'sequenceDiagram\n  properties A: {"ic<x></x>on":"https://example.com/p.png"}',
    'sequenceDiagram\n  A->>B: hi;properties A: {"icon":"https://example.com/p.png"}',
    'sequenceDiagram\n  prop%%{x}%%erties A: {"icon":"https://example.com/p.png"}',
    "sequenceDiagram\n  details A: some-element",
    "%%{init: {}}%%sequenceDiagram details A: some-element",
    "graph TD\n  A@{ ? &x img\n : x }",
    "graph TD\n  A@{ ? &x\u00a0b img\n : x }",
    "graph TD\n  A@{ a: &x img, *x : 'https://example.com/a.png' }",
    "graph TD\n  A@{ ? !!str img\n : x }",
    "graph TD\n  A@{ i%%{x}%%mg: 'https://example.com/a.png' }",
    'graph TD\n  A["<<b>img src=//example.com/a.png>"]',
    'graph TD\n  A["<table title=\'>\' background=//example.com/a>"]',
    'graph TD\n  A["&lt;img src&equals;//example.com/a.png&gt;"]',
    'graph TD\n  A["<style>x</style>"]',
    "classDiagram\n  class A {\n ~img src=//example.com/a.png~ x\n }",
    'graph TD\n  A\n  style A background:url("//example.com/a")',
    "graph TD\n  A\n  style A background:url(\\\\example.com)",
  ];
  it.each(loads)("%j is not", (text) => {
    expect(mermaidFetches(text)).toBe(true);
  });
  it("a code point that does not exist is not an error", () => {
    expect(mermaidFetches("A[\"\\UFFFFFFFF &#9999999; \\0\"]")).toBe(false);
  });
  it("a diagram made to be slow is not", () => {
    const t0 = Date.now();
    for (const piece of ["properties ", "~a src=", "url(", "url( ", "<a", "<<a ", "@{ img ", "a ", "\n", "details ", " ", "a;", "}%%"]) {
      mermaidFetches("sequenceDiagram @{ <a" + piece.repeat(100_000));
      mermaidFetches("sequenceDiagram @{ url(" + piece.repeat(100_000) + "x");
    }
    expect(Date.now() - t0).toBeLessThan(5000);
  });
  it("one line says what is held back", () => {
    expect(heldBack(0, 0)).toBe("");
    expect(heldBack(1, 0)).toBe("One picture from the web is not loaded.");
    expect(heldBack(3, 1)).toBe("3 pictures from the web are not loaded. One diagram is not drawn: it may load something from the web.");
    expect(heldBack(0, 2)).toBe("2 diagrams are not drawn: they may load something from the web.");
  });
});

describe("leftOut", () => {
  it("says which pictures a PDF does not have", () => {
    expect(leftOut(0, 0)).toBe("");
    expect(leftOut(1, 0)).toBe(". One picture was too large and is left out.");
    expect(leftOut(0, 2)).toBe(". 2 pictures could not be read and are left out.");
    expect(leftOut(2, 1)).toBe(". 2 pictures were too large and are left out. One picture could not be read and is left out.");
  });
});

describe("printDocument", () => {
  const out = printDocument('A <b> & "c"', '<p>x</p><a href="https://example.com/">l</a>', "p{}", ".katex{}");
  it("the policy is the first thing in the head, and allows no network", () => {
    const head = out.slice(out.indexOf("<head>") + 6).trimStart();
    expect(head.startsWith('<meta http-equiv="Content-Security-Policy"')).toBe(true);
    const policy = /content="([^"]*)"/.exec(head)![1];
    expect(policy).toContain("default-src 'none'");
    expect(policy).not.toMatch(/https?:|script|\*/);
    expect(networkRefs(out)).toEqual([]);
  });
  it("escapes the title, and has both style sheets and the page rule once", () => {
    expect(out).toContain("<title>A &lt;b&gt; &amp; &quot;c&quot;</title>");
    expect(out).toContain("<style>p{}</style>");
    expect(out).toContain("<style>.katex{}</style>");
    // The backend looks for exactly this element.
    expect(out.split('<style id="page">@page').length).toBe(2);
    expect(out.indexOf('<style id="page">')).toBeLessThan(out.indexOf("</head>"));
    expect(printDocument("t", "", "p{}", "")).not.toContain("<style></style>");
  });
});

describe("a still page", () => {
  const BASE = "asset://localhost//a/b/";
  const N = "0c5a1f9e-nonce";

  it("the policy names no network and runs only our script", () => {
    const csp = previewCsp(BASE, N);
    const rule = (name: string) => csp.split(";").map((x) => x.trim()).find((x) => x.startsWith(name + " "));
    expect(rule("default-src")).toBe("default-src 'none'");
    expect(rule("script-src")).toBe("script-src 'nonce-" + N + "'");
    expect(rule("form-action")).toBe("form-action 'none'");
    expect(rule("img-src")).toBe("img-src data: blob: " + BASE);
    expect(csp).not.toMatch(/https?:|wss?:|unsafe-eval/);
    // A folder that cannot be written as one source is left out, and nothing gets wider.
    expect(previewCsp("asset://localhost//a;b/", N)).not.toContain("asset:");
  });

  it("the nonce is on our script, and only there", () => {
    const out = wrapHtml('<!doctype html><html><body><base href="https://example.com/"><p>x</p></body></html>', "dark", BASE, N);
    expect(out.startsWith('<!doctype html><meta http-equiv="Content-Security-Policy"')).toBe(true);
    expect(out.split('<script nonce="' + N + '">').length).toBe(2);
    expect(out.split("<script").length).toBe(2);
    // Whatever the file says, relative names mean its own folder.
    expect(out).toContain('<base href="' + BASE + '">');
    expect(wrapHtml("<p>x</p>", "light", BASE, N)).toContain('<html data-theme="light">');
    // A page that a link led to has the pictures and styles of the first one's folder, and still nothing more.
    const linked = wrapHtml("<p>x</p>", "light", BASE + "c/", N, "still", BASE);
    expect(linked).toContain('<base href="' + BASE + 'c/">');
    expect(linked).toContain("img-src data: blob: " + BASE + ";");
    expect(linked).toContain("default-src &#39;none&#39;");
  });

  it("stops every link and says what it was", () => {
    const out = wrapHtml("<p>x</p>", "dark", BASE, N);
    const body = out.slice(out.indexOf(">", out.indexOf("<script")) + 1, out.indexOf("</script>"));
    const on: Record<string, (e: unknown) => void> = {};
    const posted: unknown[] = [];
    const scrolled: string[] = [];
    const doc = {
      getElementById: (id: string) => (id === "å b" ? { scrollIntoView: () => scrolled.push(id) } : null),
      getElementsByName: () => [],
      documentElement: { scrollIntoView: () => scrolled.push("top") },
    };
    new Function("window", "document", "parent", body)(
      { addEventListener: (n: string, f: (e: unknown) => void) => (on[n] = f) },
      doc,
      { postMessage: (m: unknown) => posted.push(m) },
    );
    let stopped = 0;
    const click = (attrs: Record<string, string>) =>
      on.click({ target: { closest: () => ({ getAttribute: (n: string) => attrs[n] ?? null }) }, preventDefault: () => stopped++ });
    click({ href: "#%C3%A5%20b" });
    click({ href: "#" });
    click({ href: "https://example.com/a" });
    click({ href: "//example.com/b" });
    click({ href: "mailto:a@example.com" });
    click({ href: "other.html#x" });
    click({ "xlink:href": "../up.md" });
    click({ href: "javascript:alert(1)" });
    click({});
    expect(stopped).toBe(9);
    expect(scrolled).toEqual(["å b", "top"]);
    expect(posted).toEqual([
      { tetherLink: N, web: true, href: "https://example.com/a" },
      { tetherLink: N, web: true, href: "https://example.com/b" },
      { tetherLink: N, web: true, href: "mailto:a@example.com" },
      { tetherLink: N, web: false, href: "other.html#x" },
      { tetherLink: N, web: false, href: "../up.md" },
      { tetherLink: N, web: false, href: "javascript:alert(1)" },
    ]);
    // Both kinds of page say it alike.
    expect(posted.map((m) => linkOf(m, N))).toEqual([
      { web: "https://example.com/a" },
      { web: "https://example.com/b" },
      { web: "mailto:a@example.com" },
      { file: "other.html#x" },
      { file: "../up.md" },
      null,
    ]);
    on.click({ target: { closest: () => null }, preventDefault: () => stopped++ });
    expect(stopped).toBe(9);
    // The other ways to follow a link: the web view's own menu, a middle click, a drag.
    for (const n of ["contextmenu", "auxclick", "dragstart"]) on[n]({ preventDefault: () => stopped++ });
    expect(stopped).toBe(12);
    posted.length = 0;
    on.load({});
    expect(posted).toEqual([{ tetherStill: N }]);
    expect([isStill(posted[0], N), isStill(posted[0], "other"), isStill({}, ""), isStill(null, N)]).toEqual([true, false, false, false]);
    expect(linkOf(posted[0], N)).toBeNull();
  });

  const runs: [string, boolean][] = [
    ["<p>on purpose = fine</p>", false],
    ['<img src="a.png"><a href="https://example.com/">x</a>', false],
    ["<script>1</script>", true],
    ['<button onclick="x()">x</button>', true],
    ['<iframe src="a.html">', true],
    ['<img alt="" src="https://example.com/a.png">', true],
    ['<link rel="stylesheet" href="https://example.com/a.css">', true],
    ["<style>@import 'https://example.com/a.css'</style>", true],
  ];
  it.each(runs)("%j leaves something out: %s", (text, want) => {
    expect(wantsToRun(text)).toBe(want);
  });

  it("a style sheet has nothing that looks like a tag, and nothing else changes", () => {
    expect(calmStyles('<p>a <b>c</b></p><style type="x">a{b:url("data:image/svg+xml,<svg></svg>")}/* <div> */ @media (width < 9px){}</style><i>')).toBe(
      '<p>a <b>c</b></p><style type="x">a{b:url("data:image/svg+xml,\\3c svg>\\3c /svg>")}/* \\3c div> */ @media (width < 9px){}</style><i>',
    );
    expect(calmStyles("<STYLE>a<b</STYLE ><style>c<d</style>")).toBe("<STYLE>a\\3c b</STYLE ><style>c\\3c d</style>");
    for (const same of ["", "<style>a<b", "<styled>a<b</styled>", "no style"]) expect(calmStyles(same)).toBe(same);
  });

  it("a style sheet that is only spoken of is none", () => {
    const real = "<style>p{color:red}</style>";
    const same = [
      "<!doctype html><html><head><!-- the <style> block is below --><title>T</title></head><body><h1>Hi</h1>" + real + "</body></html>",
      "<script>const css = '<style>' + x</script><h1>Hi</h1>" + real,
      '<p title="a > <style>">x</p><h1>Hi</h1>' + real,
      "<title>The <style> element</title><h1>Hi</h1>" + real,
      "<textarea><style></textarea><h1>Hi</h1>" + real,
      "<!--><h1>Hi</h1>" + real,
      "<p>a < b <3 </p>" + real,
      "<!-- never closed <style> <p>",
    ];
    for (const s of same) expect(calmStyles(s)).toBe(s);
    expect(calmStyles("<!-- <style> --><b>x</b><style>a<b</style><b>y</b>")).toBe("<!-- <style> --><b>x</b><style>a\\3c b</style><b>y</b>");
  });

  it("a page made to be slow is not", () => {
    const t0 = Date.now();
    for (const piece of ["<img ", "<html ", "<link ", "< on", "<style>", "url( ", "src  ", "<!--", "<p a=\"", "<title>", "<p>", "</"]) {
      const text = piece.repeat(100_000);
      wantsToRun(text);
      calmStyles("<style>" + text);
      calmStyles(text);
      wrapHtml(text, "dark", BASE, N);
    }
    expect(Date.now() - t0).toBeLessThan(3000);
  });
});

describe("isPdfMagic", () => {
  const table: [string, boolean][] = [
    ["%PDF-", true],
    ["%PDF-1.7\n", true],
    ["<html", false],
    ["<!DOC", false],
    [" %PDF", false],
    ["%pdf-", false],
    ["", false],
  ];
  it.each(table)("%j -> %s", (head, want) => {
    expect(isPdfMagic(head)).toBe(want);
  });
});

describe("stamps and line endings", () => {
  it("sameStamp compares both fields and never matches a missing stamp", () => {
    expect(sameStamp({ mtimeMs: 5, size: 3 }, { mtimeMs: 5, size: 3 })).toBe(true);
    expect(sameStamp({ mtimeMs: 5, size: 3 }, { mtimeMs: 5, size: 4 })).toBe(false);
    expect(sameStamp({ mtimeMs: 5, size: 3 }, { mtimeMs: 6, size: 3 })).toBe(false);
    expect(sameStamp(null, { mtimeMs: 5, size: 3 })).toBe(false);
    expect(sameStamp(null, null)).toBe(false);
    expect(sameStamp(undefined, undefined)).toBe(false);
  });

  const eols: [string, string][] = [
    ["a\nb\n", "\n"],
    ["a\r\nb\r\n", "\r\n"],
    ["one\ntwo\r\nthree", "\r\n"],
    ["one\ntwo\r\nthree\nfour\n", "\n"],
    ["one\r\ntwo\nthree\r\n", "\r\n"],
    ["\r50%\r100%\n", "\n"],
    ["a\rb\rc", "\r"],
    ["a\rb\nc", "\n"],
    ["", "\n"],
    ["no newline", "\n"],
  ];
  it.each(eols)("detectEol(%j) -> %j", (text, want) => {
    expect(detectEol(text)).toBe(want);
  });

  it("the editor form has only \\n as line ending, whatever the file used", () => {
    expect(toEditorText("one\ntwo\r\nthree")).toBe("one\ntwo\nthree");
    expect(toEditorText("one\rtwo\r")).toBe("one\ntwo\n");
    expect(toEditorText("plain")).toBe("plain");
  });

  const roundTrips = ["a\nb\n", "a\r\nb\r\n", "a\r\nb", "a\rb\r", "", "x", "\r50%\r100%\n", "a\rb\r\n", "\r\n\r\n", "æøå\r\nκ\r\n"];
  it.each(roundTrips)("%j survives read, edit form, write", (text) => {
    expect(toDiskText(toEditorText(text), detectEol(text))).toBe(text);
  });

  it("text pasted with \\n into a CRLF file is written with CRLF", () => {
    const pasted = toEditorText("a\r\nb\r\n") + "x\ny\nz";
    expect(toDiskText(pasted, "\r\n")).toBe("a\r\nb\r\nx\r\ny\r\nz");
  });

  it("mixed endings become the more frequent one on save", () => {
    const one = "a\n".repeat(20) + "pasted\r\n";
    expect(toDiskText(toEditorText(one), detectEol(one))).toBe("a\n".repeat(20) + "pasted\n");
    const text = "one\ntwo\r\nthree";
    expect(toDiskText(toEditorText(text), detectEol(text))).toBe("one\r\ntwo\r\nthree");
  });
});

it("knows the addresses that Tether itself answers", () => {
  expect(isOwnHost("http://asset.localhost/%5C%5Cserver%5Cx.png")).toBe(true);
  expect(isOwnHost("//ASSET.localhost:80/x.png")).toBe(true);
  // On Windows the first part of the name decides.
  expect(isOwnHost("http://asset.example.com/x.png")).toBe(true);
  expect(isOwnHost("http://asset.localhost./x.png")).toBe(true);
  for (const other of ["http://localhost:3000/x.png", "https://example.com/asset.localhost", "https://asset.example.com/x.png", "http://assets.example.com/x.png", "x.png", "data:,"]) {
    expect(isOwnHost(other), other).toBe(false);
  }
});

it("finds such an address in a diagram, however it is written", () => {
  const shape = (url: string) => `graph TD\n  A@{ img: "${url}" }`;
  const named = (t: string) => t.replace(/&period;/g, ".").replace(/&lscr;/g, "\u2113");
  for (const url of [
    "http://asset.localhost/%5C%5Cserver%5Cx.png", "//ASSET.localhost:80/x.png", "http:\\\\asset.localhost/x", "http://asset.example.com/x", "http://me@asset.example.com/x",
    "http://%61sset.%6cocalhost/x", "http://asset&#46;localhost/x", "http://&#97;sset.x/", "http://asset#period;&lscr;ocalhost/x", "http://\\x61sset.x/", "http://a\u00adsset.x/", "http://\uff41sset\u3002localhost/x",
    "http://&#37;61sset.x/", "http://as\nset.x/", "http://ass%%{x}%%et.x/", "http://pdf.localhost/x",
  ]) {
    expect(namesOwnHost(shape(url), named), url).toBe(true);
  }
  for (const url of ["https://example.com/a.png", "https://asset.example.com/a.png", "http://assets.example.com/a.png", "http://app.localhost:3000/a.png", "http://app.localhost:8080/a.png", "src/asset.png"]) {
    expect(namesOwnHost(shape(url), named), url).toBe(false);
  }
  const t0 = Date.now();
  for (const piece of ["//", "//a", "%25", "\\\\", "&#38;", ".localhost:0", "@"]) namesOwnHost("//" + piece.repeat(100_000));
  expect(Date.now() - t0).toBeLessThan(5000);
});

describe("slug (GitHub's anchors)", () => {
  // Right-hand side: the anchor github.com generates for that heading text.
  const table: [string, string][] = [
    ["Hello World", "hello-world"],
    ["  A  B  ", "a--b"],
    ["C++ & Rust!", "c--rust"],
    ["Æøå Test", "æøå-test"],
    ["1. Intro", "1-intro"],
    ["a_b-c", "a_b-c"],
    ["snake_case_name", "snake_case_name"],
    ["code here", "code-here"],
    ["日本語", "日本語"],
    ["🚀 Launch", "-launch"],
    ["a\tb", "a-b"],
    ["What's new?", "whats-new"],
    ["R-002 · critical", "r-002--critical"],
    ["foo.bar()", "foobar"],
    ["Über — uns", "über--uns"],
    ["!!!", ""],
  ];
  it.each(table)("%j -> %j", (text, want) => {
    expect(slug(text)).toBe(want);
  });
});

describe("markdown source helpers", () => {
  const math: [string, boolean][] = [
    ["$x$", true],
    ["$$\nx\n$$", true],
    ["\\(x\\)", true],
    ["a \\[ b", true],
    ["price: $5", false],
    ["$ 5 $", false],
    ["no math here", false],
  ];
  it.each(math)("hasMath(%j) -> %s", (text, want) => {
    expect(hasMath(text)).toBe(want);
  });

  it("stripBom removes one leading BOM only", () => {
    expect(stripBom("﻿# T")).toBe("# T");
    expect(stripBom("# T﻿")).toBe("# T﻿");
    expect(stripBom("")).toBe("");
  });

  it("front matter becomes a yaml block", () => {
    expect(frontMatterToFence("---\ntitle: x\n---\nbody")).toBe("~~~~yaml\ntitle: x\n~~~~\n\nbody");
    expect(frontMatterToFence("---\r\na: 1\r\n---\r\nbody")).toBe("~~~~yaml\na: 1\n~~~~\n\nbody");
    expect(frontMatterToFence("---\ntitle: x\n---")).toBe("~~~~yaml\ntitle: x\n~~~~\n\n");
  });

  it("a fence inside the front matter cannot close the block", () => {
    const out = frontMatterToFence("---\ncode: |\n  ~~~~\n---\nx");
    expect(out.startsWith("~~~~~yaml\n")).toBe(true);
    expect(out).toContain("\n~~~~~\n\nx");
  });

  const untouched = [
    "---\n\n---\nhr then hr",
    "---\nJust a paragraph between two rules\n---\n",
    "text\n---\na: 1\n---\n",
    "---\na: 1\n----\nb",
    "# no front matter",
  ];
  it.each(untouched)("%j is not front matter", (text) => {
    expect(frontMatterToFence(text)).toBe(text);
  });

  it("the sanitizer options forbid forms, style elements and image maps, and namespace ids", () => {
    for (const tag of ["form", "button", "style", "map", "area", "textarea", "select"]) {
      expect(MD_SANITIZE.FORBID_TAGS).toContain(tag);
    }
    for (const attr of ["action", "formaction", "usemap"]) expect(MD_SANITIZE.FORBID_ATTR).toContain(attr);
    expect(MD_SANITIZE.SANITIZE_NAMED_PROPS).toBe(true);
    expect(ID_PREFIX).toBe("user-content-");
  });
});

describe("onceHeard", () => {
  const PAGE = "<!doctype html><p>\"x\" \u2028</p><script>1</script>";
  const run = async (answers: (n: number) => boolean): Promise<{ asked: string[]; wrote: string[] }> => {
    const html = onceHeard(PAGE, "http://asset.localhost/");
    const code = /^<!doctype html><script>((?:(?!<\/).)*)<\/script>$/s.exec(html)![1];
    const asked: string[] = [];
    const wrote: string[] = [];
    const document = { open: () => wrote.push("open"), write: (t: string) => wrote.push(t), close: () => wrote.push("close") };
    const fetch = (u: string, o: { mode: string }): Promise<void> => {
      asked.push(o.mode + " " + u);
      return answers(asked.length) ? Promise.resolve() : Promise.reject(new Error("nobody"));
    };
    new Function("document", "fetch", "setTimeout", code)(document, fetch, (f: () => void) => queueMicrotask(f));
    await new Promise((r) => setTimeout(r, 20));
    return { asked, wrote };
  };
  it("writes the page once its first question is answered", async () => {
    const { asked, wrote } = await run((n) => n === 3);
    expect(asked).toEqual(Array(3).fill("no-cors http://asset.localhost/"));
    expect(wrote).toEqual(["open", PAGE, "close"]);
  });
  it("shows the page nothing of itself", async () => {
    const code = /<script>((?:(?!<\/).)*)<\/script>$/s.exec(onceHeard(PAGE, "http://asset.localhost/"))![1];
    const seen: unknown[] = [];
    // As a script of the page, which is not strict.
    const looks = new Function("seen", "return function () { seen.push(arguments.callee.caller); }")(seen) as () => void;
    const stacks: unknown[] = [];
    const E = Error as unknown as { prepareStackTrace?: unknown };
    const was = E.prepareStackTrace;
    const write = (): void => {
      looks();
      E.prepareStackTrace = (_: unknown, sites: { getFunction(): unknown }[]) => sites.map((c) => c.getFunction());
      const all = (new Error() as unknown as { stack: unknown[] }).stack;
      E.prepareStackTrace = was;
      stacks.push(...all.filter((f) => typeof f === "function" && String(f).includes("mode:'no-cors'")));
    };
    new Function("document", "fetch", "setTimeout", code)({ open: looks, write, close: looks }, () => Promise.resolve(), setTimeout);
    await new Promise((r) => setTimeout(r, 20));
    expect(seen).toHaveLength(3);
    expect(seen.filter((f) => typeof f === "function" && String(f).includes("document.write"))).toEqual([]);
    expect(stacks).toEqual([]);
    expect(code).toMatch(/^\(function\([a-z,]*\)\{'use strict';/);
  });
  it("does not wait for ever", async () => {
    const { asked, wrote } = await run(() => false);
    expect(asked).toHaveLength(100);
    expect(wrote).toEqual(["open", PAGE, "close"]);
  });
});

describe("the files a still page carries", () => {
  const dir = "http://asset.localhost/D%3A/site/";
  it("are those of its folder", () => {
    expect(fileIn(dir, dir + "sub/", "../a b.png?v=1#x")).toBe(dir + "a%20b.png?v=1");
    for (const no of ["../x.png", "sub/../../x.png", "..%2Fx.png", "a%5C..%5C..%5Cx", "//example.com/x", "https://example.com/x", "/C%3A/x", "data:image/png,x", "#a", " ", "http://"])
      expect(fileIn(dir, dir, no), no).toBeNull();
  });
  it("are put into a style sheet, which cannot end its element", async () => {
    const load = async (ref: string) => (ref === "no.png" ? null : "data:x;base64," + ref.length);
    const css = "a{background:url(a.png)}b{background:url( 'b c.png' )}c{src:url(\"no.png\")}/*</style><script>*/";
    expect(await sheetWithFiles(css, load)).toBe("a{background:url(\"data:x;base64,5\")}b{background:url(\"data:x;base64,7\")}c{src:url(\"no.png\")}/*\\3c /style>\\3c script>*/");
    expect(await sheetWithFiles("@media (width < 9px){}", load)).toBe("@media (width < 9px){}");
  });
  it("have a limit that counts a picture each time it is named", async () => {
    const picture = "data:x;base64," + "A".repeat(986); // 1000 letters
    const room = roomFor(100_500);
    const named = Array.from({ length: 1000 }, (_, i) => ".a" + i + "{background:url(p.png)}").join("");
    const out = await sheetWithFiles(named, async () => room.take(picture));
    expect(out.split(picture).length - 1).toBe(100);
    expect(out.length).toBeLessThan(named.length + 101_000);
    expect(out.split("url(p.png)").length - 1).toBe(900);
    // It is over then, also for what would still fit.
    expect([room.left(), room.take("x")]).toEqual([0, null]);
  });
});

describe("folderUrl", () => {
  it.each([
    ["asset://localhost/%2F", "/a b/c", "asset://localhost//a%20b/c/"],
    ["http://asset.localhost/%2F", "D:/a b/c", "http://asset.localhost/D%3A/a%20b/c/"],
    ["http://asset.localhost/%2F", "//server/a", "http://asset.localhost///server/a/"],
  ])("%s with %s", (root, dir, want) => {
    expect(folderUrl(root, dir)).toBe(want);
    // The file is what stands after the first slash.
    expect(decodeURIComponent(new URL("x.svg", want).pathname).slice(1)).toBe(dir + "/x.svg");
  });
});

describe("fileUrlOf", () => {
  const table: [string, string][] = [
    ["/a/b.png", "file:///a/b.png"],
    ["/work/C#/plot.png", "file:///work/C%23/plot.png"],
    ["/a/what?.png", "file:///a/what%3F.png"],
    ["/a b/c d.png", "file:///a%20b/c%20d.png"],
    ["/a/100%.png", "file:///a/100%25.png"],
    ["/æ/ø.png", "file:///%C3%A6/%C3%B8.png"],
  ];
  it.each(table)("%s -> %s", (path, want) => {
    expect(fileUrlOf(path)).toBe(want);
    expect(decodeURIComponent(new URL(fileUrlOf(path)).pathname)).toBe(path);
  });
});

describe("wrapHtml", () => {
  const BASE = "asset://localhost//a/b/";
  const wrap = (t: string) => wrapHtml(t, "dark", BASE, "k-1", "run");
  const CSP = '<meta http-equiv="Content-Security-Policy"';
  const BASE_TAG = '<base href="' + BASE + '">';
  /** The policy is in the output before any markup of the file itself. */
  const policyFirst = (out: string, own: string): boolean => {
    const at = out.indexOf(CSP);
    const ownAt = out.indexOf(own);
    return at >= 0 && ownAt > at;
  };

  // The eleven inputs of the review's probe, plus the cases the policy adds.
  const fragments = ["<p>hi</p>", "<p>text mentioning <base> tag</p>", "<body>no html tag</body>", "<header>x</header>"];
  it.each(fragments)("fragment %j gets a full document around it", (t) => {
    const out = wrap(t);
    expect(out.startsWith('<!doctype html><html data-theme="dark"><head>' + CSP)).toBe(true);
    expect(out).toContain(BASE_TAG);
    expect(out.endsWith("<body>" + t + "</body></html>")).toBe(true);
  });

  const documents = [
    "<html><head><title>x</title></head><body></body></html>",
    "<html><body><header>x</header></body></html>",
    "<HTML lang=en><HEAD></HEAD></HTML>",
    "<html>\n<body>no head</body></html>",
    "<html><head\n data-x></head></html>",
    "<html><body><p>$1 $& costs</p></body></html>",
    // <html> inside a comment counts as a document; the result renders the same either way
    "<!-- <html> --><p>fragment</p>",
  ];
  it.each(documents)("document %j keeps its text and gets policy and base in front", (t) => {
    const out = wrap(t);
    expect(out.endsWith(t)).toBe(true);
    expect(out.startsWith(CSP)).toBe(true);
    expect(out.split(BASE_TAG).length).toBe(2);
    expect(out.split(CSP).length).toBe(2);
  });

  it("a doctype stays the first thing in the document", () => {
    const out = wrap("<!DOCTYPE html>\n<html><head></head><body>x</body></html>");
    expect(out.startsWith("<!DOCTYPE html>" + CSP)).toBe(true);
    expect(out.endsWith("\n<html><head></head><body>x</body></html>")).toBe(true);
    const noHtmlTag = wrap("<!doctype html><body>no html tag</body>");
    expect(noHtmlTag.startsWith("<!doctype html>" + CSP)).toBe(true);
    expect(noHtmlTag.endsWith("<body>no html tag</body>")).toBe(true);
  });

  it("<header> is not taken for <head>, and nothing is spliced into the file's text", () => {
    const t = "<html><body><header>x</header></body></html>";
    expect(wrap(t)).toContain("<header>x</header>");
    expect(wrap(t).indexOf(BASE_TAG)).toBeLessThan(wrap(t).indexOf("<html>"));
  });

  it("the file's own <base href> is kept as the only base", () => {
    const t = "<html><head><base href='https://example.org/x/'></head></html>";
    const out = wrap(t);
    expect(out).not.toContain(BASE_TAG);
    expect(out.startsWith(CSP)).toBe(true);
    // a <base> without href does not count
    expect(wrap("<html><head><base target=_blank></head></html>")).toContain(BASE_TAG);
  });

  it("a script placed before <head> still comes after the policy", () => {
    const t = '<script src="asset://localhost/%2Fetc%2Fpasswd"></script><html><head></head></html>';
    expect(policyFirst(wrap(t), "<script src=")).toBe(true);
    const frag = '<script src="../secrets.js"></script>';
    expect(policyFirst(wrap(frag), "<script src=")).toBe(true);
  });

  it("links are handled inside the frame, after the page's own handlers", () => {
    for (const t of ["<p>hi</p>", "<html><body><a href='#x'>x</a></body></html>"]) {
      const out = wrap(t);
      expect(out).toContain("window.addEventListener('click'");
      expect(out).toContain("if(e.defaultPrevented)return;");
      expect(out).toContain("'use strict'");
    }
  });

  describe("the link script, run against a stand-in page", () => {
    type Handler = (e: unknown) => void;
    const run = () => {
      const out = wrap("<p>x</p>");
      const body = out.slice(out.indexOf("<script>") + 8, out.indexOf("</script>"));
      const listeners: { type: string; fn: Handler; capture: unknown }[] = [];
      const posted: unknown[] = [];
      const scrolled: string[] = [];
      const loc = { hash: "" };
      const win = { addEventListener: (type: string, fn: Handler, capture?: unknown) => listeners.push({ type, fn, capture }) };
      let removed = 0;
      const doc = {
        currentScript: { remove: () => removed++ },
        getElementById: (id: string) => (id === "x" ? { scrollIntoView: () => scrolled.push(id) } : null),
        getElementsByName: () => [],
        documentElement: { scrollIntoView: () => scrolled.push("top") },
      };
      const par = { postMessage: (m: unknown) => posted.push(m) };
      new Function("window", "document", "location", "parent", body)(win, doc, loc, par);
      const click = (href: string, abs: string, prevented = false, isTrusted = true) => {
        let prevent = 0;
        const a = { getAttribute: () => href, href: abs };
        listeners[0].fn({ isTrusted, defaultPrevented: prevented, target: { closest: () => a }, preventDefault: () => prevent++ });
        return prevent;
      };
      return { listeners, posted, scrolled, loc, click, removed: () => removed, links: () => posted.map((m) => linkOf(m, "k-1")) };
    };

    it("listens in the bubble phase", () => {
      const r = run();
      expect(r.listeners.map((l) => [l.type, l.capture ?? false])).toEqual([["click", false]]);
    });
    it("leaves a click the page handled alone", () => {
      const r = run();
      expect(r.click("#x", BASE + "#x", true)).toBe(0);
      expect(r.click("https://example.com/", "https://example.com/", true)).toBe(0);
      expect(r.posted).toEqual([]);
      expect(r.scrolled).toEqual([]);
    });
    it("moves within the page for an in-page link", () => {
      const r = run();
      expect(r.click("#x", BASE + "#x")).toBe(1);
      expect(r.click("#", BASE + "#")).toBe(1);
      expect(r.scrolled).toEqual(["x", "top"]);
      expect(r.posted).toEqual([]);
    });
    it("hands a web link to the app and nothing else", () => {
      const r = run();
      expect(r.click("https://example.com/a", "https://example.com/a")).toBe(1);
      expect(r.click("mailto:a@b.c", "mailto:a@b.c")).toBe(1);
      expect(r.links()).toEqual([{ web: "https://example.com/a" }, { web: "mailto:a@b.c" }]);
    });
    it("hands a link to a file to the app as it is written", () => {
      const r = run();
      for (const h of ["other.html", "../STATE.md#now", "/etc/passwd", "b/c"]) expect(r.click(h, BASE + h), h).toBe(1);
      expect(r.links()).toEqual([{ file: "other.html" }, { file: "../STATE.md#now" }, { file: "/etc/passwd" }, { file: "b/c" }]);
    });
    it("a file link with a web base is a web link", () => {
      const r = run();
      expect(r.click("a.html", "https://example.com/a.html")).toBe(1);
      expect(r.links()).toEqual([{ web: "https://example.com/a.html" }]);
    });
    it("a click made by a script opens nothing and leads nowhere", () => {
      const r = run();
      expect(r.click("https://example.com/?data", "https://example.com/?data", false, false)).toBe(1);
      expect(r.click("other.html", BASE + "other.html", false, false)).toBe(1);
      expect(r.posted).toEqual([]);
    });
    it("takes its key out of the document before anything of the page runs", () => {
      expect(run().removed()).toBe(1);
      const out = wrap("<html><head><script>own()</script></head></html>");
      expect(out.split("k-1").length).toBe(2);
      expect(out.indexOf("k-1")).toBeLessThan(out.indexOf("own()"));
    });
    it("leaves every other scheme to the app's guard", () => {
      const r = run();
      for (const h of ["javascript:alert(1)", " javascript:alert(1)", "file:///etc/passwd", "asset://localhost/x", "data:text/html,x", "//example.com/x"]) expect(r.click(h, "asset://x/" + h), h).toBe(0);
      expect(r.posted).toEqual([]);
    });
  });

  it("only the link script's own messages count", () => {
    const said = (o: object) => linkOf({ tetherLink: "k-1", web: false, href: "a.md", ...o }, "k-1");
    expect(said({})).toEqual({ file: "a.md" });
    expect(said({ href: " ../a.md " })).toEqual({ file: "../a.md" });
    expect(said({ tetherLink: "k-2" })).toBeNull();
    expect(said({ tetherLink: undefined })).toBeNull();
    expect(said({ href: 7 })).toBeNull();
    expect(said({ web: true, href: "file:///etc/passwd" })).toBeNull();
    for (const other of ["javascript:alert(1)", "asset://localhost/x", "data:text/html,x"]) expect(said({ href: other }), other).toBeNull();
    for (const itself of ["", "?x=1", " "]) expect(said({ href: itself }), itself).toBeNull();
    for (const bad of [null, "x", 1, { tetherOpen: "https://example.com/" }, { tetherLink: "", web: true, href: "https://example.com/" }]) {
      expect(linkOf(bad, "k-1")).toBeNull();
      expect(linkOf(bad, "")).toBeNull(); // no document yet
    }
  });

  it("only web links go to the browser", () => {
    expect(isWebLink("https://example.com/a")).toBe(true);
    expect(isWebLink("HTTP://example.com")).toBe(true);
    expect(isWebLink("mailto:a@b.c")).toBe(true);
    for (const u of ["javascript:alert(1)", "file:///etc/passwd", "asset://localhost/x", "data:text/html,x", "ssh://h/", 7, null]) {
      expect(isWebLink(u)).toBe(false);
    }
  });

  it("the base href is escaped as an attribute", () => {
    const out = wrapHtml("<p>x</p>", "light", 'asset://localhost//a"b/', "k-1", "run");
    expect(out).toContain('<base href="asset://localhost//a&quot;b/">');
    expect(out).toContain('data-theme="light"');
  });

  it("the policy allows asset files from the document's folder only", () => {
    // On Windows the files have an http: address, so http: as a whole would be every folder.
    const win = previewCsp("http://asset.localhost/C%3A/site/");
    expect(win.split(" ")).not.toContain("http:");
    expect(win).toContain("http://localhost:* http://127.0.0.1:* https: ws: wss: http://asset.localhost/C%3A/site/");
    const csp = previewCsp("asset://localhost//Users/me/site/");
    expect(csp.startsWith("default-src ")).toBe(true);
    expect(csp.endsWith(" asset://localhost//Users/me/site/")).toBe(true);
    expect(csp).not.toMatch(/\basset:(\s|$)/);
    expect(csp).toContain("'unsafe-inline'");
    expect(csp).toContain("https:");
    // a folder that cannot be written as one source expression gets no asset source at all
    expect(previewCsp("asset://localhost//a b/")).not.toContain("asset:");
    expect(previewCsp("asset://localhost//a;b/")).not.toContain("asset:");
    expect(previewCsp("asset://localhost//a/file.html")).not.toContain("asset:");
  });

  it("a page that a link led to keeps the folder of the first one", () => {
    const out = wrapHtml("<p>x</p>", "light", "asset://localhost//r/lcov/src/", "k-1", "run", "asset://localhost//r/lcov/");
    expect(out).toContain('<base href="asset://localhost//r/lcov/src/">');
    expect(out).toContain(' asset://localhost//r/lcov/">');
    expect(pageFolder("/r/lcov/src/index.html", "/r/lcov")).toBe("/r/lcov");
    expect(pageFolder("/r/lcov/index.html", "/r/lcov/")).toBe("/r/lcov");
    // only a folder it lies in
    for (const other of [undefined, "", "/r/lcov/s", "/r/other", "/r/lcov/src/deep"]) expect(pageFolder("/r/lcov/src/index.html", other), other).toBe("/r/lcov/src");
    expect(pageFolder("/r/lcov/../../x.html", "/r/lcov")).toBe("/r/lcov/../..");
    expect(pageFolder("C:/r/a/b.html", "C:/r")).toBe("C:/r");
  });

  it("sees the pages a page holds in frames", () => {
    for (const yes of ['<iframe src="plot.html"></iframe>', "<IFRAME\n width=3 src=plot.html>", "<frame src='a'>", '<iframe src="https://example.com/">', '<object type="image/svg+xml" data="plot.svg?x"></object>', "<embed src=a.htm#b>"]) {
      expect(hasFrames(yes, false), yes).toBe(true);
    }
    for (const no of ["<p>x</p>", "<iframe srcdoc='x'></iframe>", "<iframe src='about:blank'>", "<iframe data-src='a.html'>", '<object data="a.png">', "<!-- <iframe src=a.html> -->", "<script>var s='<iframe src=a.html>'</script>", "<iframes src=a>", '<iframe src="">']) {
      expect(hasFrames(no, true), no).toBe(false);
    }
    expect([hasFrames('<iframe src="a.PDF#page=2">', true), hasFrames('<iframe src="a.PDF#page=2">', false)]).toEqual([true, false]);
    // a hostile file cannot hold the window
    const t0 = Date.now();
    for (const x of ["<!--", "<iframe ", "<script", "<iframe src"]) hasFrames(x.repeat(200_000), true);
    expect(Date.now() - t0).toBeLessThan(3000);
  });

  describe("a project's own page", () => {
    const DIR = "asset://localhost//p/.docs/dashboard/";
    /** directive -> its sources */
    const parsed = (csp: string) => new Map(csp.split(";").map((d) => d.trim().split(/\s+/)).map(([name, ...src]) => [name, src]));

    it("reaches nothing but its folder and the two font hosts", () => {
      const p = parsed(pageCsp(DIR));
      expect(p.get("default-src")).toEqual(["'none'"]);
      expect(p.get("form-action")).toEqual(["'none'"]);
      // what is not named falls under default-src: fetch and sockets, frames, workers, objects
      expect([...p.keys()].sort()).toEqual(["default-src", "font-src", "form-action", "img-src", "media-src", "script-src", "style-src", "webrtc"]);
      expect(p.get("webrtc")).toEqual(["'block'"]);
      const all = [...p.values()].flat();
      expect(all.filter((s) => /^(https?|wss?):/.test(s)).sort()).toEqual(["https://fonts.googleapis.com", "https://fonts.gstatic.com"]);
      expect(all).not.toContain("*");
      expect(all).not.toContain("'unsafe-eval'");
      expect(p.get("script-src")).toEqual(["'unsafe-inline'", DIR]);
      expect(all.filter((s) => s.startsWith("asset:")).every((s) => s === DIR)).toBe(true);
    });

    it("a folder that cannot be a source gives none", () => {
      for (const bad of ["asset://localhost//a b/", "asset://localhost//a;script-src *;/", "asset://localhost//a,b/"]) expect(pageCsp(bad), bad).not.toContain("asset:");
    });

    it("has the policy and Tether's colours before its own markup", () => {
      for (const own of ["<html lang=en><head></head><body>x</body></html>", "<p>x</p>"]) {
        const out = wrapHtml("<!DOCTYPE html>" + own, "light", DIR, "k-1", "page");
        expect(out.startsWith("<!DOCTYPE html>" + CSP)).toBe(true);
        expect(out).toContain("default-src &#39;none&#39;");
        expect(out).not.toContain("unsafe-eval");
        // a policy does not cover WebRTC everywhere
        expect(out.indexOf("RTCPeerConnection")).toBeGreaterThan(0);
        expect(out.indexOf("RTCPeerConnection")).toBeLessThan(out.indexOf(own));
        const theme = out.indexOf("setAttribute('data-theme','light')");
        expect(theme).toBeGreaterThan(0);
        expect(theme).toBeLessThan(out.indexOf(own));
      }
      expect(wrap("<html></html>")).not.toContain("setAttribute('data-theme'");
      expect(wrap("<html></html>")).not.toContain("RTCPeerConnection");
    });

    it("the script in front of it takes WebRTC away", () => {
      const out = wrapHtml("<html></html>", "light", DIR, "k-1", "page");
      const own = out.split("<script>")[2].split("</script>")[0];
      const win: Record<string, unknown> = { RTCPeerConnection: 1, webkitRTCPeerConnection: 1, fetch: 1 };
      new Function("window", "document", own)(win, { documentElement: { setAttribute: () => undefined } });
      expect(Object.keys(win)).toEqual(["fetch"]);
    });
  });
});

describe("parseDelimited", () => {
  const p = (t: string, d = ",", lim = 100) => parseDelimited(t, d, lim);
  const table: [string, string[][]][] = [
    ["a,b\n1,2\n", [["a", "b"], ["1", "2"]]],
    ["a,b\r\n1,2", [["a", "b"], ["1", "2"]]],
    ["a\rb\rc", [["a"], ["b"], ["c"]]],
    ['"a,b",c\n', [["a,b", "c"]]],
    ['"a ""q"" b",c', [['a "q" b', "c"]]],
    ['"multi\nline",x\n2,3', [["multi\nline", "x"], ["2", "3"]]],
    ['"",x', [["", "x"]]],
    ['x,""', [["x", ""]]],
    ["a,b,\n", [["a", "b", ""]]],
    ["a,b\n\n1,2\n", [["a", "b"], [""], ["1", "2"]]],
    ["", []],
    ["\n", [[""]]],
    ["﻿a,b\n", [["a", "b"]]],
    // a quote that does not open a quoted field is text
    ['x"y,z', [['x"y', "z"]]],
    ['a, "b",c', [["a", ' "b"', "c"]]],
    ['a,"b"x,c', [["a", '"b"x', "c"]]],
    // an unterminated quote does not swallow the rows after it
    ['"unterminated,x\n1,2', [['"unterminated', "x"], ["1", "2"]]],
    ['5" pipe,x\n6" pipe,y\n', [['5" pipe', "x"], ['6" pipe', "y"]]],
  ];
  it.each(table)("%j", (text, want) => {
    expect(p(text).rows).toEqual(want);
    expect(p(text).more).toBe(false);
  });

  it("a field that starts with an inch mark keeps the following rows (tab-separated)", () => {
    const text = 'size\tname\n"12 inch\tpizza\n"9 inch\tpie\nplain\trow\n';
    expect(parseDelimited(text, "\t", 100).rows).toEqual([
      ["size", "name"],
      ['"12 inch', "pizza"],
      ['"9 inch', "pie"],
      ["plain", "row"],
    ]);
  });

  it("stops at the limit and says whether more follows", () => {
    expect(p("a,b\n1,2\n3,4\n", ",", 2)).toEqual({ rows: [["a", "b"], ["1", "2"]], more: true });
    expect(p("a,b\n1,2\n", ",", 2)).toEqual({ rows: [["a", "b"], ["1", "2"]], more: false });
    expect(p("a,b\n1,2", ",", 2)).toEqual({ rows: [["a", "b"], ["1", "2"]], more: false });
  });

  it("many stray quotes do not make the parse quadratic", () => {
    const text = ('"x\ty\n').repeat(20000);
    const t0 = Date.now();
    const out = parseDelimited(text, "\t", 30000);
    expect(out.rows.length).toBe(20000);
    expect(out.rows[19999]).toEqual(['"x', "y"]);
    expect(Date.now() - t0).toBeLessThan(2000);
  });
});

describe("detectDelimiter", () => {
  const table: [string, string, string][] = [
    ["a;b;c\n1,5;2;3", "csv", ";"],
    ["a\tb", "csv", "\t"],
    ["a|b|c", "csv", "|"],
    ["name\n1", "csv", ","],
    ['"a,b";c;d', "csv", ";"],
    ['"x;y;z",b', "csv", ","],
    ["a,b", "tsv", "\t"],
    ["a,b,c\n1,2,3\n4,5,6", "csv", ","],
    // more semicolons on the first line, but only the comma is on every line
    ["a;b;c;d,e\n1,2\n3,4", "csv", ","],
    ["﻿a;b\n1;2", "csv", ";"],
    ["", "csv", ","],
  ];
  it.each(table)("%j (%s) -> %j", (text, ext, want) => {
    expect(detectDelimiter(text, ext)).toBe(want);
  });
});

describe("the KaTeX stylesheet", () => {
  const cssPath = require.resolve("katex/dist/katex.min.css");
  const css = readFileSync(cssPath, "utf8");

  it("has a rule for every class in the markup the Markdown plugin generates", () => {
    const MarkdownIt = require("markdown-it");
    const mod = require("@vscode/markdown-it-katex");
    const md = new MarkdownIt().use(typeof mod === "function" ? mod : mod.default, { throwOnError: false });
    const html: string = md.render("$\\frac{a^2}{b_1} + \\overline{y}$");
    expect(html).toContain('class="katex"');
    const classes = [...new Set([...html.matchAll(/class="([^"]+)"/g)].flatMap((m) => m[1].split(/\s+/)))];
    // Atom types are markers for KaTeX's own spacing logic; no version of the stylesheet has rules for them.
    const markers = new Set(["mord", "mbin", "mrel", "mopen", "mclose", "mpunct", "minner", "mop", "mtight"]);
    const hasRule = (c: string) => new RegExp("\\." + c.replace(/-/g, "\\-") + "(?![\\w-])").test(css);
    const missing = classes.filter((c) => !markers.has(c) && !hasRule(c));
    // A failure here means the stylesheet is of another KaTeX version than the generator.
    expect(missing).toEqual([]);
    for (const c of ["base", "strut", "sizing", "overline", "frac-line"]) expect(classes).toContain(c);
  });

  it("is self-contained after the fonts are inlined", () => {
    const urls = woff2Urls(css);
    expect(urls.length).toBeGreaterThan(10);
    expect(urls.some((u) => u.includes("KaTeX_Main-Regular"))).toBe(true);
    const out = inlineFontFaces(css, (u) => "data:font/woff2;base64,AAAA" + u.length);
    expect(out).toContain("KaTeX_Main");
    expect(out).not.toMatch(/url\((?!"data:)/);
    expect(out).not.toMatch(/\.(woff|ttf)\b/);
    expect(networkRefs("<style>" + out + "</style>")).toEqual([]);
    // every face kept exactly one source
    const faces = out.match(/@font-face\s*\{[^}]*\}/g) ?? [];
    expect(faces.length).toBe(urls.length);
    for (const f of faces) expect(f.match(/url\(/g)?.length).toBe(1);
  });
});

describe("inlineFontFaces", () => {
  const css =
    '@font-face{font-family:A;src:url(fonts/A.woff2) format("woff2"),url(fonts/A.woff) format("woff"),url(fonts/A.ttf) format("truetype");font-weight:400}' +
    "@font-face{font-family:B;src:url('/assets/B-1a2b.woff2') format('woff2'),url(/assets/B.ttf)}" +
    '@font-face{font-family:C;src:url("data:font/woff2;base64,QUJD") format("woff2"),url(C.woff)}' +
    "@font-face{font-family:D;src:url(D.ttf) format('truetype')}" +
    ".katex{font:normal 1.21em KaTeX_Main}";

  it("keeps one woff2 source per face", () => {
    const out = inlineFontFaces(css, (u) => (u.includes("A.woff2") ? "data:font/woff2;base64,AAA" : u.includes("B-1a2b") ? "data:font/woff2;base64,BBB" : undefined));
    expect(out).toBe(
      '@font-face{font-family:A;src:url("data:font/woff2;base64,AAA") format("woff2");font-weight:400}' +
        '@font-face{font-family:B;src:url("data:font/woff2;base64,BBB") format("woff2")}' +
        '@font-face{font-family:C;src:url("data:font/woff2;base64,QUJD") format("woff2")}' +
        ".katex{font:normal 1.21em KaTeX_Main}",
    );
  });

  it("drops a face whose font is not available, so nothing is fetched", () => {
    const out = inlineFontFaces(css, () => undefined);
    expect(out).toBe('@font-face{font-family:C;src:url("data:font/woff2;base64,QUJD") format("woff2")}.katex{font:normal 1.21em KaTeX_Main}');
  });

  it("woff2Urls lists what has to be fetched", () => {
    expect(woff2Urls(css)).toEqual(["fonts/A.woff2", "/assets/B-1a2b.woff2"]);
  });
});

describe("networkRefs", () => {
  it("finds resources, not links or namespaces", () => {
    const html =
      '<link rel="stylesheet" href="https://cdn.example/katex.css"><img src="http://x.example/a.png">' +
      '<a href="https://example.org">link</a><math xmlns="http://www.w3.org/1998/Math/MathML"></math>' +
      "<style>@font-face{src:url(https://cdn.example/f.woff2)}</style><img src=\"file:///a/b.png\">";
    expect(networkRefs(html)).toEqual(["https://cdn.example/katex.css", "http://x.example/a.png", "https://cdn.example/f.woff2"]);
  });
});
