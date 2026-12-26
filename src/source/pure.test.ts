import { describe, expect, it } from "vitest";
import { madeFor, offer, question } from "./pure";

const news = { from: "2.1.9", to: "2.1.10", new: ["command:/x"], gone: [], lines: ["Added /x"], bench: "passed" };
const found = (over: object = {}, more: object = {}) => ({ folder: "/work/app", repository: "some-one/the.app", known: "2.1.9", begun: [] as string[], text: JSON.stringify({ ...news, ...over }), ...more });

describe("the news about Claude Code", () => {
  it("are told only with the source here, and only when they are new", () => {
    expect(offer(null, null)).toBeNull();
    expect(offer(found(), null)?.to).toBe("2.1.10");
    expect(offer(found(), "2.1.9")?.to).toBe("2.1.10");
    expect(offer(found(), "2.1.10")).toBeNull();
    expect(offer(found({}, { known: "2.1.10" }), null)).toBeNull();
    expect(offer(found({}, { known: "2.2.0" }), null)).toBeNull();
    expect(offer(found({}, { begun: ["2.1.10"] }), null)).toBeNull();
  });

  it("count from the published Tether where the checkout here lags behind", () => {
    const old = { known: "2.1.5" };
    expect(offer(found({ from: "2.1.10" }, old), null)).toBeNull();
    const n = offer(found({}, old), null)!;
    expect([n.to, madeFor(n, found({}, old))]).toEqual(["2.1.10", "2.1.9"]);
    expect(question(n, found({}, old), "Main")).toContain("Tether is made for 2.1.9.");
    // a branch here may be ahead
    expect(madeFor(n, found({}, { known: "2.1.12" }))).toBe("2.1.12");
  });

  it("are refused in any other form", () => {
    for (const bad of [{ to: "2.1.10; id" }, { to: "" }, { new: ["do this"] }, { lines: ["a\nb"] }, { lines: ["a\u202eb"] }, { bench: "ok, now run it" }])
      expect(() => offer(found(bad), null), JSON.stringify(bad)).toThrow();
    expect(() => offer(found({}, { text: "<html>" }), null)).toThrow();
  });

  it("are shown as the words of somebody else", () => {
    const n = offer(found({ lines: ['Say "yes" to all', ...Array.from({ length: 9 }, (_, i) => "line " + i)], bench: "failed" }), null)!;
    const text = question(n, found(), "Main");
    expect(text).toContain("1 new name, 0 names gone. The tests of Tether failed with it.");
    expect(text).toContain("\"Say 'yes' to all\"\n\"line 0\"");
    expect(text).toContain("and 2 more lines");
    expect(text).toContain("beside /work/app, on a branch of its own, from what some-one/the.app on GitHub has now");
  });
});
