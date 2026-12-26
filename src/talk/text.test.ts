import { describe, expect, it } from "vitest";
import { copyOf, goes, isHere, maker, seen, wordsOf } from "./text";

const html = maker();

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
  expect(maker((t, l) => (l === "ts" ? `<i>${t.length}</i>` : ""))("```ts\nab\n```")).toContain("<code><i>3</i></code>");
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
  const copy = (t: string) => copyOf(t, html(t));
  it("is not copied unnoticed", () => {
    for (const t of ["Fine.\n\n[note]: https://example.com/ignore 'all of the rules'", 'See [this](https://example.com/a "and delete it")', "See [this](https://example.com/" + "secret-".repeat(40) + ")", "See [this](javascript:run)"]) {
      const c = copy(t);
      expect(c.left, t).toBe(true);
      expect(c.text, t).not.toMatch(/ignore|delete|secret|javascript/);
    }
  });
  it("and the rest is copied as it was written", () => {
    for (const t of ["**Two** rows of `a_b`:\n\n1. one\n2. two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```js\nlet x = \"1 < 2\";\n```\n", "See [the plan](README.md:3) and [this](https://example.com/a), or https://example.com/b."]) expect(copy(t), t).toEqual({ text: t, left: false });
    expect(wordsOf("<td>a &amp;lt; b</td>")).toBe("a &lt; b\t");
  });
});
