import { describe as group, expect, it } from "vitest";
import { danger, describe, size, type Memory } from "./pure";

const GB = 1024 ** 3;
const mac = (level: number, gb: number): Memory => ({ total: 8 * GB, level, sessions: {}, top: [{ pid: 1, name: "python3.11", bytes: gb * GB, session: null, folder: null }] });

group("when to warn, on a Mac with 8 GB", () => {
  it.each([
    [1, 1, 0], [1, 4, 0], [2, 1, 0],
    [2, 3, 1], [1, 5, 1],
    [1, 7.5, 2], [2, 13.8, 2], [4, 1, 2],
  ])("level %i, largest program %d GB: %i", (level, gb, want) => expect(danger(mac(level, gb))).toBe(want));
  it("says nothing where nothing is known", () => expect(danger({ total: 0, level: 0, sessions: {}, top: [] })).toBe(0));
});

it("names the program and where it came from", () => {
  const p = { pid: 5, name: "python3.11", bytes: 11.3 * GB, session: 9, folder: "/h/dev/shop" };
  expect(describe(p, () => "Fix tests")).toBe('python3.11 uses 11.3 GB in "Fix tests"');
  expect(describe(p, () => null)).toBe("python3.11 uses 11.3 GB in the folder shop");
  expect(describe({ ...p, session: null, folder: null }, () => "x")).toBe("python3.11 uses 11.3 GB");
  expect(size(300 * 1024 ** 2)).toBe("300 MB");
});
