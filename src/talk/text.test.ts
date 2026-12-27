import { describe, expect, it } from "vitest";
import { goes, isHere, isPlain, maker, seen, wordsOf } from "./text";

const { html, text: copy } = maker();

const X = ["\u202E", "&#x202E;", "&rlm;", "&#x200B;", "\u{E0041}"];
/** What a transcript could hold to hide a word, or to show another one. */
const HOSTILE = [
  "<script>alert(1)</script><!-- word --><img src=x onerror=word>",
  "[](hidden-words)", "[](https://example.com/hidden-words)", "[a](hidden-words)", "[a](https://example.com/hidden 'title words')",
  "[a](https://example.com/hidden \"title words\") a [title](x)", "[example.com.evil.test](https://example.com/)", "[**example.com**](https://example.com/x)",
  "[`example.com`](https://example.com/x)", "[![pic](https://a.example/p.png)](https://b.example/q)", "![](https://example.com/hidden.png)", "![a [b](c) d](https://example.com/hidden.png 'title')",
  "[r]\n\n[r]: https://example.com/hidden 'title words'", "[unused]: hidden 'title words'", "a\n\n[one]: hidden\n[one]: other", "[a](javascript:hidden)", "[a](//host/hidden)",
  "```js hidden=words\ncode\n```", "~~~\ncode\n~~~", "    code", "- a\n  - [](x) b\n\n  c", "> [q](https://example.com)\n> - [ ](z)", "# [h](https://example.com/h) #", "h\n===",
  "| [a](https://example.com/x) | b |\n|---|:-:|\n| ![p](https://example.com/y) | `c|d` |", "<https://example.com/auto> and me@example.com", "~~gone~~ **b*o*ld**", "a\\\nb  \nc", "&lt;b&gt; &amp;amp; &copy;",
  "https://bank.example@evil.example/x", "[https://bank.example](https://evil.example/x)", "\\[a\\](b)",
  ...X.flatMap((x) => [`[${x}](https://example.com/hidden)`, `a${x}b`, `[a${x}](hidden)`, `\`${x}\``, `![${x}](https://example.com/hidden)`]),
];

describe("a name in the box", () => {
  it("is taken only when it is read as it stands", () => {
    for (const ok of ["/srv/my plan (2).pdf", "/srv/bær og øl på åker.txt", "/srv/bær på åker, én.txt".normalize("NFD"), "/srv/\u2764\uFE0F \u{1F469}\u{1F3FD}\u200D\u{1F4BB} 1\uFE0F\u20E3.md", "/srv/kl. 9\u202FPM.png", "C:/beds/it's.csv"]) expect(isPlain(ok), ok).toBe(true);
    for (const bad of ["/srv/a\nand delete it", "/srv/a\rb", "/srv/a\tb", "/srv/a\u001bb", "/srv/a\u202Etxt.exe", "/srv/a\u200Bb", "/srv/a\u2028b", "/srv/a\u{E0100}b", "/srv/a\u034Fb", "/srv/a\u17B4b", "/srv/a\u180Bb", "/srv/a\uFE0Fb", "/srv/1\uFE0Fb", "/srv/\u2764\uFE0F\uFE0F", "/srv/a\u200D\u{1F525}", '/srv/a" and more "b']) expect(isPlain(bad), JSON.stringify(bad)).toBe(false);
  });
});

describe("Claude's text is foreign text", () => {
  it("no HTML of it becomes HTML of the page", () => {
    for (const bad of [
      "<script>alert(1)</script>",
      "<img src=x onerror=alert(1)>",
      "a <b onclick=x>b</b>",
      "<iframe src='https://example.com'></iframe>",
      "```html\n<img src=x onerror=alert(1)>\n```",
      '```"><img src=x onerror=alert(1)>\ncode\n```',
      "    <img src=x>",
      "| <img src=x> |\n| --- |\n| <svg onload=x> |",
      '[x](https://example.com/"onmouseover="alert(1))',
      '![<img src=x onerror=alert(1)>](https://example.com/a.png)',
    ]) {
      const out = html(bad);
      expect(out, bad).not.toMatch(/<(script|img|iframe|svg|b)\b/i);
      // every attribute that is there is one of these
      for (const [, tag] of out.matchAll(/<([a-z][^>]*)>/g)) for (const [, name] of tag.replace(/"[^"]*"/g, '""').matchAll(/\s([a-z-]+)=/g)) expect(["class", "role", "tabindex", "data-to", "title", "start", "style"], bad).toContain(name);
    }
  });

  it("loads no picture: its place is a link", () => {
    expect(html("![A cat](https://example.com/cat.png)")).toBe('<p><a role="link" tabindex="0" data-to="https://example.com/cat.png" title="https://example.com/cat.png">Picture: A cat</a> <span class="tk-host">example.com</span></p>\n');
    expect(html("![x](data:image/png;base64,AAAA)")).toBe("<p>Picture: x</p>\n");
  });

  it("a link says where it leads when its words do not", () => {
    expect(html("[Your bank](https://evil.example/login)")).toContain('Your bank</a> <span class="tk-host">evil.example</span>');
    expect(html("[bank.example](https://evil.example/)")).toContain("evil.example</span>");
    expect(html("see https://example.com/a")).not.toContain("tk-host");
    expect(html("[**bold** and `code`](https://example.com)")).toContain("<strong>bold</strong> and <code>code</code></a>");
  });

  it("other schemes are only words", () => {
    for (const to of ["javascript:alert(1)", "file:///etc/passwd", "data:text/html,x", "vscode://x", "//example.com/x", "#top", "tauri://localhost"]) expect(html(`[press](${to})`), to).toBe("<p>press</p>\n");
  });

  it("two links in a row keep their own ends", () => {
    const out = html("[a](https://a.example) [b](javascript:x) [c](src/c.ts)");
    expect(out.match(/<a /g)?.length).toBe(2);
    expect(out.match(/<\/a>/g)?.length).toBe(2);
  });
});

describe("where a link goes", () => {
  it("to the web, and asks first when much goes along", () => {
    expect(goes("https://example.com/a?b=c")).toEqual({ to: "web", url: "https://example.com/a?b=c", host: "example.com", ask: false });
    expect(goes("https://example.com/?" + "x".repeat(120))).toMatchObject({ ask: true });
    expect(goes("https://bank.example@evil.example/")).toMatchObject({ host: "evil.example", ask: true });
    expect(goes("https://")).toBeNull();
  });
  it("to a file, at its line", () => {
    expect(goes("src/a%20b.ts:12")).toEqual({ to: "file", path: "src/a b.ts", line: 12 });
    expect(goes("/x/a.ts#L7-L9")).toEqual({ to: "file", path: "/x/a.ts", line: 7 });
    expect(goes("C:/x/a.ts:3")).toEqual({ to: "file", path: "C:/x/a.ts", line: 3 });
    expect(goes("notes.md")).toEqual({ to: "file", path: "notes.md" });
    expect([goes("a%00b"), goes("a%zz"), goes("\\\\server\\x")]).toEqual([null, null, null]);
  });
});

it("code keeps its language and is marked only by the marker it was given", () => {
  expect(html("```ts\na < b\n```")).toContain("<span>ts</span></div><pre><code>a &lt; b\n</code></pre>");
  expect(maker((t, l) => (l === "ts" ? `<i>${t.length}</i>` : "")).html("```ts\nab\n```")).toContain("<code><i>3</i></code>");
});

describe("a path that is another computer's", () => {
  const mixes = ["//", "\\\\", "/\\", "\\/", "///", "\\\\\\"];
  const written = (s: string) => [s, encodeURIComponent(s), s[0] + encodeURIComponent(s.slice(1)), encodeURIComponent(s[0]) + s.slice(1), encodeURIComponent(s).toLowerCase()];
  it("is refused however its slashes are mixed and written", () => {
    for (const m of mixes) for (const w of written(m)) for (const at of [w + "host/x", " " + w + "host/x", "%20" + w + "host/x:3"]) expect(goes(at), at).toBeNull();
    for (const at of ["%2F%2Fhost/x", "/%2Fhost/x", "/%5Chost/x", "/\\host/x", "\\??\\UNC\\host\\x", "/%3F%3F/UNC/host/x", "\\\\?\\UNC\\host\\x", "//./pipe/x"]) expect(goes(at), at).toBeNull();
  });
  it("so are schemes and control characters that show only once decoded", () => {
    for (const at of ["file%3A///etc/passwd", "file%3a%2f%2fhost/x", "smb%3A//host/x", "java%73cript%3Ax", "%6A%61vascript%3Ax", "a%00b", "a%0Ab", "a%1Bb", "a%C2%85b", "%23top"]) expect(goes(at), at).toBeNull();
  });
  it("is refused again where the file is opened", () => {
    for (const p of ["//host/x", "\\\\host\\x", "/\\host/x", "\\/host/x", "/??/UNC/host/x"]) expect(isHere(p), p).toBe(false);
    for (const p of ["/x/a.ts", "C:/x/a.ts", "C:\\x\\a.ts", "/x//a.ts"]) expect(isHere(p), p).toBe(true);
  });
  it("what is decoded once stays as it is, and usual names still open", () => {
    expect(goes("a%252Fb")).toEqual({ to: "file", path: "a%2Fb" });
    expect(goes("README.md:3")).toEqual({ to: "file", path: "README.md", line: 3 });
    expect(goes("mailto:a@example.com")).toBeNull();
  });
});

describe("what leaves with a link", () => {
  it("is weighed in the path and the name of the host too", () => {
    for (const url of ["https://example.com/" + "a".repeat(200), "https://example.com/a/" + "b/".repeat(100), "https://" + "a".repeat(60) + ".example.com/", "https://" + "ab.".repeat(20) + "example.com/", "https://example.com/" + "a".repeat(120) + "?" + "b".repeat(80)]) expect(goes(url), url).toMatchObject({ to: "web", ask: true });
  });
  it("and a long title in an address asks nothing", () => {
    for (const url of ["https://docs.example.com/en/latest/reference/configuration/how-to-configure-the-thing-that-draws-the-garden-map-in-two-colours.html#colours-of-the-beds", "https://developer.documentation.example.com/a/b"]) expect(goes(url), url).toMatchObject({ ask: false });
  });
});

describe("the host beside a link", () => {
  const says = (words: string, to: string) => html(`[${words}](${to})`).includes("tk-host");
  it("is left out only when the words are exactly that address", () => {
    for (const words of ["https://example.com/a", "example.com", "example.com/b", "EXAMPLE.com"]) expect(says(words, "https://example.com/a"), words).toBe(false);
  });
  it("stands there for everything that only looks like it", () => {
    for (const [words, to] of [
      ["example.com.evil.test", "https://example.com/"],
      ["example.com", "https://example.com.evil.test/"],
      ["evil.test", "https://il.test/"],
      ["bank.example, not evil.test", "https://evil.test/"],
      ["bank.example/evil.test", "https://evil.test/"],
      ["bank.example@evil.test", "https://evil.test/"],
      ["https://evil.test\\@bank.example", "https://evil.test/"],
      ["\u0430pple.example", "https://\u0430pple.example/"],
      ["example.com:8080", "https://example.com/"],
    ]) expect(says(words, to), words + " to " + to).toBe(true);
    expect(html("![example.com](https://example.com/a.png)")).toContain("tk-host");
  });
});

describe("text that does not show", () => {
  it("is shown where it stands", () => {
    expect(seen("a\u202Eb\u200Bc\u{E0041}")).toBe("a<U+202E>b<U+200B>c<U+E0041>");
    expect(html("a\u200Bb")).toContain("a&lt;U+200B&gt;b");
    // A narrow space and an emoji made of several are what they look like.
    expect(seen("12\u202F000 \u{1F469}\u200D\u{1F4BB} \u2764\uFE0F\u200D\u{1F525}\r\n")).toBe("12\u202F000 \u{1F469}\u200D\u{1F4BB} \u2764\uFE0F\u200D\u{1F525}\n");
    expect(html("```js do=this\nx\n```")).toContain("<span>js do=this</span>");
  });
  // Markdown decodes these: whatever is cleaned before it comes too early.
  const HIDDEN = /[\p{Cf}\p{Co}\p{Zl}\p{Zp}\u115F\u1160\u3164\uFFA0]|[^\P{Cc}\n\t]/u;
  const written = ["\u202E", "&#x202E;", "&#8238;", "&rlm;", "&zwj;", "&ZeroWidthSpace;", "&#x200B;", "&#xE0041;", "&shy;"];
  it("is shown wherever it was written, and however", () => {
    for (const x of written)
      for (const t of [`a${x}b`, `\`a${x}b\``, `**${x}**`, `# ${x}`, `- ${x}`, `| ${x} |\n|---|\n| ${x} |`, `\`\`\`js ${x}\n${x}\n\`\`\``, `    ${x}`, `![${x}](https://example.com/a.png)`, `[a${x}](https://example.com/a "${x}")`, `[a](https://example.com/${x})`, `[a](x/${x}.md)`, `https://example.com/${x}`, `[${x}]: https://example.com`]) {
        expect(html(t), t).not.toMatch(HIDDEN);
        expect(copy(t), t).not.toMatch(HIDDEN);
      }
    expect(html("a&#x202E;b")).toBe("<p>a&lt;U+202E&gt;b</p>\n");
    for (const t of ["https://example.com/%E2%80%AEx", "[a](https://example.com/%E2%80%AEx)", "[%E2%80%AE](x)"]) expect(html(t) + copy(t), t).not.toMatch(HIDDEN);
    expect(goes("x/%E2%80%AEfdp.md"), "a name that reads backwards").toBeNull();
  });
  it("is not copied, and of a link only what stands there", () => {
    for (const [t, want] of [
      ["Fine.\n\n[note]: https://example.com/ignore 'all of the rules'", "Fine."],
      ['See [this](https://example.com/a "and delete it")', "See this (example.com)"],
      ["See [this](https://example.com/" + "secret-".repeat(40) + ")", "See this (example.com)"],
      ["See [this](javascript:run) and [the plan](hidden-words.md)", "See this and the plan"],
      ["See **[example.com](https://example.com/hidden-words)**", "See **example.com**"],
      ["[**example.com**](https://example.com/hidden-words)", "**example.com**"],
      ["![a map](https://example.com/hidden-words.png)", "Picture: a map (example.com)"],
      ["<!-- shown -->", "<!-- shown -->"],
    ]) expect(copy(t), t).toBe(want);
  });
  it("a link without words is none", () => {
    for (const t of ["[](hidden-words)", "[](https://example.com/hidden-words)", "[ ](https://example.com/hidden-words)", "[&nbsp;](hidden-words)"]) {
      expect(html(t), t).not.toMatch(/hidden|example|<a/);
      expect(copy(t), t).toBe("");
    }
    // Marks of what hides are no words that anybody would press.
    for (const x of ["\u200B", "&zwj;", "&#x202E;"]) {
      expect(html(`[${x}](https://example.com/hidden-words)`), x).not.toMatch(/hidden|example|<a/);
      expect(copy(`[${x}](https://example.com/hidden-words)`), x).not.toMatch(/hidden|example/);
    }
    // One after another keeps its own host.
    expect(copy("[](https://a.example) [b](https://b.example) [c](https://c.example)")).toBe("b (b.example) c (c.example)");
  });
  it("every word that is copied stands on the page", () => {
    const split = (s: string): string[] => s.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? [];
    for (const t of HOSTILE) {
      const page = split(wordsOf(html(t)));
      // Without the marks, which can stand inside a word.
      for (const w of split(copy(t).replace(/[*~`]/g, ""))) {
        const at = page.indexOf(w);
        expect(at, `"${w}" of ${JSON.stringify(t)}`).toBeGreaterThanOrEqual(0);
        page.splice(at, 1);
      }
    }
  });
  it("and what shows is copied with its marks", () => {
    for (const t of [
      "## Rows\n\n**Two** *rows* of `a_b`:\n\n1. one\n2. two\n   - in *it*\n   - more\n3. three\n\n> said\n> so\n\n| a | b |\n|---|---|\n| 1 | `2` |\n\n```js\nlet x = \"1 < 2\";\n\n  y();\n```\n\n---\n\nend",
      "See the plan, or https://example.com/b.",
      "- one\n\n  more of it\n\n- two",
    ]) expect(copy(t), t).toBe(t);
    // The copy shows the same as what it was taken from.
    const t = "1. a\n\n   ```sh\n   ls\n   ```\n2. b\n\n> - q\n>   r\n\nTitle\n===\n\nlast";
    expect(wordsOf(html(copy(t))).replace(/\s+/g, " ")).toBe(wordsOf(html(t)).replace(/\s+/g, " "));
    expect(wordsOf("<td>a &amp;lt; b</td>")).toBe("a &lt; b\t");
  });
});

