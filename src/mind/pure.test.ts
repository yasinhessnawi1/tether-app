import { describe, expect, it } from "vitest";
import type { MindNote } from "../api";
import { counts, matches, picture, short } from "./pure";

const note = (name: string, links: string[] = [], made = 1): MindNote => ({ name, path: `/m/${name}-file.md`, about: "About " + name, kind: "project", links, indexed: true, made, changed: made });
const mind = {
  account: "a",
  projects: [
    { name: "shop", notes: [note("tax", ["prices", "prices-file", "later", "tax"], 5), note("prices", ["tax"], 9), ...Array.from({ length: 40 }, (_, i) => note("n" + i, i % 3 ? ["tax"] : []))] },
    { name: "home", notes: [note("tax")] },
  ],
};

describe("picture", () => {
  const p = picture(mind);
  const dot = (name: string) => p.dots.find((d) => d.name === name && d.project === "shop")!;

  it("links by name and by file, once, inside the project", () => {
    const of = p.lines.filter((l) => l.from === dot("tax")).map((l) => l.to.name);
    expect(of).toEqual(["prices", "later"]);
    expect(dot("later").note).toBeNull();
    expect(dot("later").made).toBe(5);
    expect(p.rings.map((r) => [r.name, r.count])).toEqual([["shop", 42], ["home", 1]]);
  });

  it("keeps everything in its circle, and nothing on top of each other", () => {
    for (const d of p.dots) {
      const ring = p.rings.find((r) => r.name === d.project)!;
      expect(Math.hypot(d.x - ring.x, d.y - ring.y) + d.r).toBeLessThanOrEqual(ring.r);
      expect(d.x > 0 && d.x < p.width && d.y > 0 && d.y < p.height).toBe(true);
      for (const o of p.dots) if (o !== d) expect(Math.hypot(d.x - o.x, d.y - o.y)).toBeGreaterThan(d.r + o.r);
    }
    const [a, b] = p.rings;
    expect(Math.hypot(a.x - b.x, a.y - b.y)).toBeGreaterThan(a.r + b.r);
  });

  it("is the same picture each time", () => expect(picture(mind)).toEqual(p));

  it("shortens a name to what fits", () => {
    expect([short("shop", 4), short("shop-of-mine", 6), short("shop-of-mine", 3)]).toEqual(["shop", "shop-…", ""]);
  });

  it("counts what was there at a time", () => {
    expect(counts(p, 4)).toBe("41 notes, 0 links");
    expect(counts(p, 5)).toContain("42 notes");
  });

  it("finds by all words", () => {
    expect(matches(dot("tax"), "SHOP about")).toBe(true);
    expect(matches(dot("tax"), "shop nothing")).toBe(false);
    expect(matches(dot("later"), "")).toBe(true);
  });
});
