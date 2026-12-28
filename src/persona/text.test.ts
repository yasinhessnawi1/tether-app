import { describe, expect, it } from "vitest";
import { answers, fullName, held, parts, shortName, spoken, whereOf, type Look } from "./text";

const { html } = answers();
const look: Look = {
  at: 5,
  since: 1,
  known: { "s-41c0": { name: "Draw the map" }, "q-12ab": { name: "Which colour do the beds get, now that all of them are on the map?" }, "d-1111": { name: "docs/STATE.md in garden" } },
  where: { "s-41c0": { project: "garden" }, "q-12ab": { project: "garden", called: "Q3" } },
};
const of = (t: string, l = look) => html(t, l);
/** The page's own words for a reference. */
const short = (t: string) => t.replace(/<span class="psn-ref-in[^"]*"><span class="psn-ref[^"]*" data-ref="([^"]+)" title="[^"]*">([^<]*)<\/span>([^<]*)<\/span>/g, "{$1|$2}$3");
const refs = (t: string) => (t.match(/data-ref="/g) ?? []).length;

describe("a reference in an answer", () => {
  it("is a short name, and its brackets go", () => {
    expect(short(of("It rests [s-41c0]. See q-12ab, too."))).toBe("<p>It rests {s-41c0|Draw the map in garden}. See {q-12ab|Q3 in garden}, too.</p>\n");
    expect(short(of("Both wait [q-12ab, d-1111]."))).toBe("<p>Both wait {q-12ab|Q3 in garden} {d-1111|STATE.md in garden}.</p>\n");
  });

  it("is found in each kind of block", () => {
    for (const [t, tag] of [["**[s-41c0]**", "strong"], ["# On [s-41c0]", "h1"], ["- one [s-41c0]\n- two", "li"], ["1. one [s-41c0]", "li"], ["> so [s-41c0]", "p"], ["| a | b |\n|---|---|\n| [s-41c0] | x |", "td"], ["*see [s-41c0]*", "em"], ["~~[s-41c0]~~", "s"]]) {
      expect(of(t), t).toMatch(new RegExp(`<${tag}[^>]*>(?:(?!</${tag}>)[\\s\\S])*data-ref="s-41c0"`));
    }
  });

  it("is none in code, in a link or in its address", () => {
    for (const t of ["`[s-41c0]`", "```\n[s-41c0]\n```", "    [s-41c0]", "[see s-41c0](https://example.com/x)", "[a](https://example.com/s-41c0)", "https://example.com/q-12ab", "![s-41c0](https://example.com/a.png)", "[s-41c0](https://example.com/)", "[q-12ab]\n\n[q-12ab]: https://example.com/"]) expect(refs(of(t)), t).toBe(0);
  });

  it("stays text when nothing is known of it", () => {
    expect(of("[s-9999] and xs-41c0 and s-41c0x")).toBe("<p>[s-9999] and xs-41c0 and s-41c0x</p>\n");
    expect(short(of("[s-9999, q-12ab]"))).toBe("<p>[s-9999, {q-12ab|Q3 in garden}]</p>\n");
    // one from before this start of Tether meant something else
    expect(of("[s-41c0]", { ...look, since: 6 })).toBe("<p>[s-41c0]</p>\n");
    expect(of("[s-41c0]", { ...look, since: 6, then: { "s-41c0": "Another one" } })).toContain('class="psn-ref is-gone"');
  });

  it("says all of itself to who asks", () => {
    const [q] = parts("q-12ab", look);
    const [d] = parts("d-1111", { ...look, since: 6, then: { "d-1111": "docs/STATE.md in garden" } });
    if (!("ref" in q) || !("ref" in d)) throw new Error("no reference");
    expect(fullName(q, look.where)).toBe("A question in garden, q-12ab. It says: Which colour do the beds get, now that all of them are on the map?");
    expect(fullName(d, {})).toBe("A note, d-1111. docs/STATE.md in garden. It cannot be opened from here any more");
    expect([shortName(q, {}), shortName({ ...q, name: "" }, {}), shortName({ ref: "s-1111", name: "", opens: true }, {}), shortName({ ref: "d-1111", name: "", opens: true }, {})]).toEqual(["Which colour do the beds get,…", "a question", "a session", "a note"]);
  });

  it("knows where things are", () => {
    const projects = [{ id: "p", name: "garden", sessions: [{ id: "s-41c0" }], waits: [{ id: "q-12ab", called: "Q3" }] }] as never;
    expect(whereOf({ projects })).toEqual({ "s-41c0": { project: "garden" }, "q-12ab": { project: "garden", called: "Q3" } });
  });
});

describe("an answer is foreign text", () => {
  const bad = '"><img src=x onerror=alert(1)>\u202E';
  it("also where a title of a session is shown", () => {
    const out = of("See [s-41c0].", { ...look, known: { "s-41c0": { name: bad } }, where: { "s-41c0": { project: bad } } });
    expect(out).not.toMatch(/<img|\u202E/);
    expect(out.replace(/"[^"]*"/g, '""')).not.toMatch(/onerror=(?!alert\(1\)&gt;)/);
    expect(out).toContain("&lt;U+202E&gt;");
  });
  it("and none of it is HTML, loads or runs", () => {
    for (const t of ["<script>alert(1)</script> [s-41c0]", `<span class="psn-ref" data-ref="s-41c0">x</span>`, "<b onclick=x>s-41c0</b>", "![a](https://example.com/a.png) s-41c0", "[a](javascript:alert(1)) s-41c0"]) {
      const out = of(t);
      expect(refs(out), t).toBe(1);
      expect(out, t).not.toMatch(/<(?:script|img|b|iframe)\b|javascript:/);
    }
    expect(of("a\u200Bb")).toContain("a&lt;U+200B&gt;b");
  });
});

it("a voice says no marks", () => {
  expect(spoken(of("## Now\n\n- **North:** the `map` [s-41c0]\n- [docs](https://example.com/x)\n\n```ts\nlet a\n```"))).toBe("Now\nNorth: the map Draw the map in garden\ndocs example.com\nlet a");
});

describe("an answer that grows", () => {
  const ALL = [
    "## The beds",
    "",
    "They lie **north and south**, and `beds.csv` has them [s-41c0]. *Two* wait [q-12ab, d-1111]:",
    "",
    "- **North:** all of the map",
    "- **South:** the [table](https://example.com/table) and ``a ` b``",
    "  - one more **`bold code`** inside",
    "- plain",
    "",
    "1. First",
    "2. Second, at https://example.com/a",
    "",
    "| Bed | Plant |",
    "|---|---|",
    "| 1 | **Beans** |",
    "| 2 | Kale [s-41c0] |",
    "",
    "```ts",
    "- let a = `x`;",
    "```",
    "",
    "> So it is.",
    "",
    "---",
    "",
    "The end.",
  ].join("\n");
  /** The kinds of the blocks, in their order. */
  const kinds = (out: string) => {
    const all: string[] = [];
    let deep = 0;
    for (const [, end, tag] of out.matchAll(/<(\/?)(h\d|p|ul|ol|table|pre|blockquote|hr)\b/g)) {
      if (tag === "hr") all.push(tag);
      else if (end) deep--;
      else if (!deep++) all.push(tag);
    }
    return all;
  };
  const words = (out: string) => out.replace(/<pre>[\s\S]*?<\/pre>/g, "").replace(/<code>.*?<\/code>/g, "").replace(/<[^>]*>/g, "");

  it("has no block that turns into another one, and shows no half marks", () => {
    const whole = kinds(of(ALL));
    expect(whole).toEqual(["h2", "p", "ul", "ol", "table", "pre", "blockquote", "hr", "p"]);
    for (let n = 1; n <= ALL.length; n++) {
      const out = of(held(ALL.slice(0, n)));
      const now = kinds(out);
      expect(now, JSON.stringify(ALL.slice(Math.max(0, n - 40), n))).toEqual(whole.slice(0, now.length));
      expect(words(out), JSON.stringify(ALL.slice(Math.max(0, n - 40), n))).not.toMatch(/\*\*|`|\||\[|\]|#|https:\/\/example.com\/tab|[sqd]-[0-9a-f]/);
    }
  });

  it("loses no word that was there, and no reference", () => {
    let [was, had] = ["", 0];
    for (let n = 1; n <= ALL.length; n++) {
      const out = of(held(ALL.slice(0, n)));
      const now = words(out).replace(/[\s*]+/g, " ").trim();
      // An address beside a link comes when the link is whole.
      if (!/example\.com/.test(now)) expect(now.startsWith(was), `${was}\n${now}`).toBe(true);
      expect(refs(out)).toBeGreaterThanOrEqual(had);
      [was, had] = [/example\.com/.test(now) ? "" : now, refs(out)];
    }
  });

  it("is itself when it is whole", () => {
    expect(of(held(ALL))).toBe(of(ALL));
    for (const t of ["Yes.", "a * b", "2 ** 3 ** 4", "x\n", "", "- one\n- two\n"]) expect(of(held(t)), t).toBe(of(t));
  });

  it("holds back only what may still become something", () => {
    expect([held("Beds\n-"), held("Beds\n1."), held("Beds\n##"), held("Beds\n```t"), held("a **"), held("a **b"), held("a `b"), held("a [q-12"), held("a [b"), held("a [b](htt"), held("a q-12"), held("| a |\n|--"), held("| a |\n")]).toEqual(["Beds\n", "Beds\n", "Beds\n", "Beds\n", "a ", "a **b**", "a `b`", "a ", "a b", "a b", "a ", "", ""]);
    expect(held("```\n- a\n-")).toBe("```\n- a\n-");
    expect(held("```\na\n``")).toBe("```\na\n");
  });
});

describe("two in one bracket", () => {
  it("stand apart, and one alone has no room of its own", () => {
    const pairs = (t: string) => (of(t).match(/is-pair/g) ?? []).length;
    expect([pairs("Both wait [q-12ab, s-41c0]."), pairs("It waits [q-12ab]."), pairs("It waits [q-12ab] and rests [s-41c0].")]).toEqual([1, 0, 0]);
  });
});
