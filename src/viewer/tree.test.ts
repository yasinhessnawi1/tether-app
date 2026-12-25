import { describe, expect, it } from "vitest";
import { Exact, countOf, entries, isBranch, parseTree, summary } from "./tree";

const value = (text: string, ext = "json", truncated = false): any => {
  const got = parseTree(text, ext, truncated);
  if ("error" in got) throw new Error(got.error);
  return got.value;
};

describe("parseTree", () => {
  it("reads plain JSON, also behind a BOM", () => {
    expect(value('\uFEFF{"a":[1,"x",null,true]}')).toEqual({ a: [1, "x", null, true] });
  });

  it("keeps a number that JavaScript would change", () => {
    const v = value('{"id":12345678901234567890,"small":5,"e":1e400,"float":0.1234567890123456789}');
    expect(summary(v.id)).toBe("12345678901234567890");
    expect(summary(v.e)).toBe("1e400");
    expect(summary(v.float)).toBe("0.1234567890123456789");
    expect(v.small).toBe(5);
    // The same digits in a text stay a text.
    expect(value('{"id":"12345678901234567890"}').id).toBe("12345678901234567890");
  });

  it("says why it is not JSON", () => {
    expect(parseTree("{ // a comment\n}", "json", false)).toHaveProperty("error");
    expect(parseTree("", "json", false)).toHaveProperty("error");
  });

  it("jsonl: one entry a line, a bad line as its text, blank lines left out", () => {
    expect(value('{"a":1}\r\n\n{bad\n2\n', "jsonl")).toEqual([{ a: 1 }, "{bad", 2]);
    expect(value("", "ndjson")).toEqual([]);
  });

  it("jsonl: the line that was cut off is not shown", () => {
    expect(value('{"a":1}\n{"a":2}\n{"a', "jsonl", true)).toEqual([{ a: 1 }, { a: 2 }]);
  });

  it("__proto__ is a key like any other", () => {
    const v = value('{"__proto__":{"x":1},"b":2}');
    expect(entries(v, 0, 10)).toEqual([["__proto__", { x: 1 }], ["b", 2]]);
    expect(({} as any).x).toBeUndefined();
  });
});

describe("what a row shows", () => {
  it("summary", () => {
    expect([{ a: 1, b: 2 }, [1, 2, 3], {}, "a\n\"b\"", 1.5, null, false, new Exact("1e999")].map(summary)).toEqual([
      "{2}",
      "[3]",
      "{0}",
      '"a\\n\\"b\\""',
      "1.5",
      "null",
      "false",
      "1e999",
    ]);
  });
  it("only lists and objects open", () => {
    expect([{}, [], "x", 1, null, new Exact("1")].map(isBranch)).toEqual([true, true, false, false, false, false]);
  });
  it("entries come in parts", () => {
    const list = Array.from({ length: 250 }, (_, i) => i * 2);
    expect(countOf(list)).toBe(250);
    expect(entries(list, 200, 100).length).toBe(50);
    expect(entries(list, 200, 100)[0]).toEqual(["200", 400]);
    expect(entries({ a: 1, b: 2, c: 3 }, 1, 1)).toEqual([["b", 2]]);
  });
});
