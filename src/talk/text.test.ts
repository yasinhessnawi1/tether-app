import { describe, expect, it } from "vitest";
import { goes, maker } from "./text";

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
