import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  ID_PREFIX,
  MD_SANITIZE,
  detectDelimiter,
  detectEol,
  extOf,
  fileUrlOf,
  frontMatterToFence,
  hasMath,
  inlineFontFaces,
  isPdfMagic,
  kindOf,
  networkRefs,
  pageCsp,
  parseDelimited,
  hasFrames,
  pageFolder,
  previewCsp,
  sameStamp,
  slug,
  stripBom,
  toDiskText,
  toEditorText,
  woff2Urls,
  wrapHtml,
  isWebLink,
  linkOf,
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
    ["a\rb\rc", "\r"],
    ["a\rb\nc", "\n"],
    ["", "\n"],
    ["no newline", "\n"],
  ];
  it.each(eols)("detectEol(%j) -> %j", (text, want) => {
    expect(detectEol(text)).toBe(want);
  });

  it("the editor form has only \\n, whatever the file used", () => {
    expect(toEditorText("one\ntwo\r\nthree\rfour")).toBe("one\ntwo\nthree\nfour");
    expect(toEditorText("plain")).toBe("plain");
  });

  const roundTrips = ["a\nb\n", "a\r\nb\r\n", "a\r\nb", "a\rb\r", "", "x", "\r\n\r\n", "æøå\r\nκ\r\n"];
  it.each(roundTrips)("%j survives read, edit form, write", (text) => {
    expect(toDiskText(toEditorText(text), detectEol(text))).toBe(text);
  });

  it("text pasted with \\n into a CRLF file is written with CRLF", () => {
    const pasted = toEditorText("a\r\nb\r\n") + "x\ny\nz";
    expect(toDiskText(pasted, "\r\n")).toBe("a\r\nb\r\nx\r\ny\r\nz");
  });

  it("mixed endings become CRLF on save", () => {
    const text = "one\ntwo\r\nthree";
    expect(toDiskText(toEditorText(text), detectEol(text))).toBe("one\r\ntwo\r\nthree");
  });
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
  const wrap = (t: string) => wrapHtml(t, "dark", BASE, "k-1");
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
    const out = wrapHtml("<p>x</p>", "light", 'asset://localhost//a"b/', "k-1");
    expect(out).toContain('<base href="asset://localhost//a&quot;b/">');
    expect(out).toContain('data-theme="light"');
  });

  it("the policy allows asset files from the document's folder only", () => {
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
    const out = wrapHtml("<p>x</p>", "light", "asset://localhost//r/lcov/src/", "k-1", false, "asset://localhost//r/lcov/");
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
        const out = wrapHtml("<!DOCTYPE html>" + own, "light", DIR, "k-1", true);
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
      const out = wrapHtml("<html></html>", "light", DIR, "k-1", true);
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
