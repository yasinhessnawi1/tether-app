import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { basename, dirname, h, joinPath, shortPath } from "./dom";

// h() needs only createElement and createTextNode; a small stand-in keeps the test free of a DOM package.
class FakeEl {
  className = "";
  spellcheck = true;
  draggable = false;
  disabled = false;
  title = "";
  style: Record<string, string> = {};
  dataset: Record<string, string> = {};
  attrs: Record<string, string> = {};
  children: unknown[] = [];
  listeners: string[] = [];
  setAttribute(k: string, v: string) { this.attrs[k] = v; }
  addEventListener(name: string) { this.listeners.push(name); }
  appendChild(c: unknown) { this.children.push(c); return c; }
}
class FakeText {
  text: string;
  constructor(text: string) { this.text = text; }
}

const g = globalThis as Record<string, unknown>;
const saved = { document: g.document, Node: g.Node };

beforeAll(() => {
  g.Node = FakeEl;
  g.document = { createElement: () => new FakeEl(), createTextNode: (t: string) => new FakeText(t) };
});
afterAll(() => {
  g.document = saved.document;
  g.Node = saved.Node;
});

const make = (props: Record<string, unknown>, ...children: unknown[]) =>
  h("input", props, ...(children as never[])) as unknown as FakeEl;

describe("h", () => {
  it("sets a boolean DOM property to false", () => {
    const el = make({ spellcheck: false, disabled: false, draggable: true });
    expect(el.spellcheck).toBe(false);
    expect(el.disabled).toBe(false);
    expect(el.draggable).toBe(true);
  });
  it("leaves out a false value for anything that is not a boolean property", () => {
    const el = make({ class: false, title: false, "data-x": false, onClick: false });
    expect(el.className).toBe("");
    expect(el.title).toBe("");
    expect(el.attrs).toEqual({ autocorrect: "off" });
    expect(el.listeners).toEqual([]);
  });
  it("lets no field correct what is typed into it", () => {
    for (const tag of ["input", "textarea"] as const) expect((h(tag) as unknown as FakeEl).attrs).toEqual({ autocorrect: "off" });
    expect((h("div") as unknown as FakeEl).attrs).toEqual({});
  });
  it("leaves out null and undefined", () => {
    const el = make({ title: null, spellcheck: undefined });
    expect(el.title).toBe("");
    expect(el.spellcheck).toBe(true);
  });
  it("applies class, style, dataset, listeners and unknown attributes", () => {
    const el = make({ class: "a b", style: { width: "3px" }, dataset: { key: "k" }, onClick: () => {}, "aria-label": "x" });
    expect(el.className).toBe("a b");
    expect(el.style.width).toBe("3px");
    expect(el.dataset.key).toBe("k");
    expect(el.listeners).toEqual(["click"]);
    expect(el.attrs["aria-label"]).toBe("x");
  });
  it("skips false, null and nested empties among children", () => {
    const el = make({}, "a", false, null, [undefined, 2]);
    expect(el.children.map((c) => (c as FakeText).text)).toEqual(["a", "2"]);
  });
});

describe("basename", () => {
  const table: [string, string][] = [
    ["/a/b/c.txt", "c.txt"],
    ["/a/b/", "b"],
    ["/a/b///", "b"],
    ["c.txt", "c.txt"],
    ["/", ""],
    ["", ""],
    ["/a", "a"],
  ];
  for (const [input, want] of table) it(JSON.stringify(input), () => expect(basename(input)).toBe(want));
});

describe("dirname", () => {
  const table: [string, string][] = [
    ["/a/b/c.txt", "/a/b"],
    ["/a/b/", "/a"],
    ["/a", "/"],
    ["/", "."],
    ["c.txt", "."],
    ["a/b", "a"],
  ];
  for (const [input, want] of table) it(JSON.stringify(input), () => expect(dirname(input)).toBe(want));
});

describe("joinPath and shortPath", () => {
  it("joins with one slash and keeps an absolute name", () => {
    expect(joinPath("/a", "b")).toBe("/a/b");
    expect(joinPath("/a/", "b")).toBe("/a/b");
    expect(joinPath("/a", "/b")).toBe("/b");
  });
  it("shortens only a real home prefix", () => {
    expect(shortPath("/Users/u/dev", "/Users/u")).toBe("~/dev");
    expect(shortPath("/Users/u", "/Users/u")).toBe("~");
    expect(shortPath("/Users/u2/dev", "/Users/u")).toBe("/Users/u2/dev");
    expect(shortPath("/x", null)).toBe("/x");
  });
});
