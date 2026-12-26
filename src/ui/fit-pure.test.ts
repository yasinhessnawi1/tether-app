import { expect, it } from "vitest";
import { fits } from "./fit-pure";

it("tells how many stand in one line", () => {
  for (const [widths, room, want] of [
    [[], 100, 0],
    [[50, 40], 94, 2],
    [[50, 40], 93, 1],
    [[50, 40, 10], 94, 2],
    [[120, 10], 100, 0],
    [[30.2, 30.2], 64, 2],
  ] as const) expect(fits(widths, 4, room), widths.join()).toBe(want);
});
