import { expect, it } from "vitest";
import { startsWith, stepIn } from "./menu-pure";

it("the arrows go round, Home and End to the ends", () => {
  const table: [number, string, number | null][] = [
    [-1, "ArrowDown", 0],
    [-1, "ArrowUp", 2],
    [2, "ArrowDown", 0],
    [0, "ArrowUp", 2],
    [1, "Home", 0],
    [1, "End", 2],
    [1, "a", null],
  ];
  for (const [at, key, to] of table) expect(stepIn(3, at, key), at + " " + key).toBe(to);
  expect(stepIn(0, -1, "ArrowDown")).toBeNull();
});

it("letters lead to the line that begins with them", () => {
  const lines = ["Open", "Rename...", "Open folder in Files", "Østre", "Reload", "Åpne"];
  const table: [number, string, number | null][] = [
    [-1, "r", 1],
    [1, "r", 4],
    [4, "r", 1],
    [1, "rr", 4], // twice the same letter goes on
    [1, "re", 1], // the second letter of a word does not
    [1, "rel", 4],
    [0, "open f", 2],
    [-1, "O", 0],
    [-1, "ø", 3],
    [-1, "a", 5], // without the sign above it
    [2, "z", null],
  ];
  for (const [at, typed, to] of table) expect(startsWith(lines, at, typed), typed).toBe(to);
});
