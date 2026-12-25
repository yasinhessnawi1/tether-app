import { describe, expect, it } from "vitest";
import type { Profile, SessionInfo } from "../api";
import { mates, nextAccount, parseCombos, Stops, STUCK_MS } from "./combos";

const p = (configDir: string, loggedIn = true) => ({ configDir, loggedIn, name: configDir }) as Profile;
const s = (o: object = {}) => ({ machine: "local", sessionId: "s", configDir: "/a", limit: { label: "5-hour limit", accountWide: true, resetsAt: 1000, hitAt: 10, configDir: "/a" }, ...o }) as unknown as SessionInfo;

describe("switching at a limit", () => {
  const c = { local: [["/a", "/b"], ["/c", "/a", "/d"], ["/e", "/f"]] };
  it("goes only where a combination allows it", () => {
    expect(mates(c, "local", "/a")).toEqual(["/b", "/c", "/d"]);
    expect(mates(c, "local", "/b")).toEqual(["/a"]);
    expect(mates(c, "peer:x", "/a")).toEqual([]);
    expect(mates({}, "local", "/a")).toEqual([]);
  });
  it("takes the first that is signed in and free", () => {
    const all = [p("/a"), p("/b"), p("/c", false), p("/d"), p("/e")];
    expect(nextAccount(c, s(), all, () => false)?.configDir).toBe("/b");
    expect(nextAccount(c, s(), all, (d) => d === "/b")?.configDir).toBe("/d");
    expect(nextAccount(c, s(), all, () => true)).toBeNull();
  });
  it("reads only what it knows", () => {
    expect(parseCombos('{"local":[["/a","/a",3],"x"],"b":7}')).toEqual({ local: [["/a"]] });
    for (const raw of [null, "", "[]", "7", "{"]) expect(parseCombos(raw)).toEqual({});
  });
  it("acts once for each limit, and only on one it is sure of", () => {
    const t = new Stops();
    expect(t.look(s(), 20)).toBe("switch");
    expect(t.look(s(), 30)).toBe("switch"); // it was not possible yet
    expect(t.isFull("local", "/a", 30) && !t.isFull("local", "/a", 1000) && !t.isFull("local", "/b", 30)).toBe(true);
    t.settled(s(), "switch");
    expect(t.look(s(), 40)).toBeNull();
    // under the new account the old limit still stands at the end of the conversation
    expect(t.look(s({ configDir: "/b" }), 50)).toBeNull();
    expect(t.look(s({ limit: { ...s().limit!, configDir: null } }), 50)).toBeNull();
    expect(t.look(s({ limit: { ...s().limit!, hitAt: 60 } }), 70)).toBe("switch");
  });
  it("starts again after the reset only what it saw stopping", () => {
    const t = new Stops();
    expect(t.look(s(), 1000 + STUCK_MS)).toBeNull();
    t.look(s(), 20);
    expect(t.look(s(), 999 + STUCK_MS)).toBeNull();
    expect(t.look(s(), 1000 + STUCK_MS)).toBe("again");
    t.settled(s(), "again");
    expect(t.look(s(), 2000 + STUCK_MS)).toBeNull();
  });
});
