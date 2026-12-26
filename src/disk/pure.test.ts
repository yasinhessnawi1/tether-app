import { describe, expect, it } from "vitest";
import { parseSeen, Said, warning } from "./pure";

const GB = 1024 ** 3;
const disk = (level: number, gb = 3) => ({ free: gb * GB, total: 500 * GB, level });

describe("a disk that fills up", () => {
  it("is told calmly first, and clearly when it is nearly full", () => {
    expect(warning(disk(0), "this Mac")).toBeNull();
    expect(warning(null, "this Mac")).toBeNull();
    expect(warning(disk(7), "this Mac")).toBeNull();
    expect(warning(disk(1), "this Mac")?.text).toBe("The disk of this Mac is getting full: 3.0 GB left");
    expect(warning(disk(2, 0.5), "build")?.text).toBe("The disk of build is nearly full: 512 MB left");
  });

  it("is told once for each level, and with the same words while it stands", () => {
    const s = new Said();
    const level = (l: number, gb?: number) => s.look("local", disk(l, gb), "x")?.text.split(": ")[1] ?? null;
    expect([level(0), level(1, 4), level(1, 3.5)]).toEqual([null, "4.0 GB left", "4.0 GB left"]);
    s.close("local");
    expect([level(1), level(1)]).toEqual([null, null]);
    expect(level(2, 0.5)).toBe("512 MB left");
    s.close("local");
    // a little room is no news
    expect([level(2), level(1)]).toEqual([null, null]);
    // it fills up once more
    expect(level(2, 0.25)).toBe("256 MB left");
    expect([level(0), level(1, 4)]).toEqual([null, "4.0 GB left"]);
  });

  it("goes away by itself with more room, and keeps machines apart", () => {
    const s = new Said({ a: 1 });
    expect([s.look("a", disk(1), "a"), s.look("b", disk(1), "b")?.level]).toEqual([null, 1]);
    expect(s.look("b", disk(0), "b")).toBeNull();
    expect(s.seen).toEqual({ a: 1 });
    s.look("a", disk(0), "a");
    expect(s.seen).toEqual({});
  });

  it("takes only what it has kept itself", () => {
    expect(parseSeen('{"local":2,"x":1,"y":9,"z":"1"}')).toEqual({ local: 2, x: 1 });
    for (const odd of [null, "", "[", "null", "3"]) expect(parseSeen(odd)).toEqual({});
  });
});
