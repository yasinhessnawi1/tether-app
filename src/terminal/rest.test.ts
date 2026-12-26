import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { restHidden } from "./rest";

const made = (paused: boolean) => {
  const drawn: unknown[][] = [];
  const d = {
    _isPaused: paused, _needsFullRefresh: false, _needsSelectionRefresh: false,
    _selectionState: { start: undefined as unknown, end: undefined as unknown, columnSelectMode: false },
    handleSelectionChanged: (...a: unknown[]) => void drawn.push(a),
  };
  restHidden({ _core: { _renderService: d } });
  return { d, drawn };
};

test("a terminal on screen draws its selection at once", () => {
  const { d, drawn } = made(false);
  d.handleSelectionChanged([0, 1], [4, 1], false);
  expect(drawn).toEqual([[[0, 1], [4, 1], false]]);
});

test("a hidden one notes it for the moment it is shown", () => {
  const { d, drawn } = made(true);
  d.handleSelectionChanged([0, 1], [4, 1], true);
  expect(drawn).toEqual([]);
  expect(d._selectionState).toEqual({ start: [0, 1], end: [4, 1], columnSelectMode: true });
  expect([d._needsSelectionRefresh, d._needsFullRefresh]).toEqual([true, true]);
  d._isPaused = false;
  d.handleSelectionChanged(undefined, undefined, false);
  expect(drawn.length).toBe(1);
});

test("an xterm with another inside is left alone", () => {
  expect(() => restHidden({})).not.toThrow();
  const other = { handleSelectionChanged: () => {} }, was = other.handleSelectionChanged;
  restHidden({ _core: { _renderService: other } });
  expect(other.handleSelectionChanged).toBe(was);
});

test("the xterm in use has these names inside", () => {
  const code = readFileSync("node_modules/@xterm/xterm/lib/xterm.mjs", "utf8");
  for (const name of ["_renderService", "_isPaused=", "_needsFullRefresh=", "_needsSelectionRefresh=", "_selectionState=", "handleSelectionChanged("]) expect(code).toContain(name);
});
