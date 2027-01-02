import { describe, expect, it } from "vitest";
import { isUnseen } from "./unseen";

describe("what no key is meant to write", () => {
  it("is the sign of End, Home, a page up or down, and of a key with a number", () => {
    for (const c of ["\u0004", "\u0001", "\u000b", "\u000c", "\u0010", "\uf72b"]) expect(isUnseen(c)).toBe(true);
  });
  it("is nothing that a person writes", () => {
    for (const c of ["a", "ø", " ", "\n", "\t", "–", "👍", "a\u0004", "", null]) expect(isUnseen(c)).toBe(false);
  });
});
