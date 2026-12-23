import { describe, expect, it } from "vitest";
import { moveButton, parseButtons, putButton } from "./buttons";

const a = { id: "a", name: "Prod", url: "https://example.com/" };
const b = { id: "b", name: "Dev", url: "http://localhost:5173/" };

describe("project buttons", () => {
  it("reads what it wrote, and drops what is no button", () => {
    expect(parseButtons(JSON.stringify({ p: [a, b] }))).toEqual({ p: [a, b] });
    expect(parseButtons(JSON.stringify({ p: [a, null, { id: "x" }, { ...b, name: "" }], q: 3, r: [] }))).toEqual({ p: [a] });
    for (const bad of [null, "", "[]", "nonsense", "3"]) expect(parseButtons(bad)).toEqual({});
  });
  it("adds and changes", () => {
    expect(putButton([a], b)).toEqual([a, b]);
    expect(putButton([a, b], { ...a, name: "Live" })).toEqual([{ ...a, name: "Live" }, b]);
  });
  it("moves within the edges", () => {
    expect(moveButton([a, b], "b", -1)).toEqual([b, a]);
    expect(moveButton([a, b], "a", -1)).toEqual([a, b]);
    expect(moveButton([a, b], "b", 1)).toEqual([a, b]);
    expect(moveButton([a, b], "x", 1)).toEqual([a, b]);
  });
});
