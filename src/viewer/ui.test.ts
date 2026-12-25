import { expect, test } from "vitest";
import { refInside } from "./ui";

test("a link in a page opens files of its own folder only", () => {
  const at = (ref: string) => refInside("/p/.docs", "/p/.docs/dashboard", ref);
  expect(at("../STATE.md")).toBe("/p/.docs/STATE.md");
  expect(at("../specs/a%20b.md?x=1#goal")).toBe("/p/.docs/specs/a b.md");
  expect(at("other.html")).toBe("/p/.docs/dashboard/other.html");
  for (const out of ["../../README.md", "../..", "..", "/etc/passwd", "file:///etc/passwd", "%2e%2e/%2e%2e/x", "../../.docs-old/x.md", "..\\..\\x", "a%0Ab", "a%00b"]) {
    expect(at(out), out).toBeNull();
  }
  expect(refInside("C:/p/.docs", "C:/p/.docs/dashboard", "../STATE.md")).toBe("C:/p/.docs/STATE.md");
  expect(refInside("C:/p/.docs", "C:/p/.docs/dashboard", "D:/x")).toBeNull();
});
