import { describe, expect, it } from "vitest";
import type { SessionInfo } from "../api";
import { join, projectGroups, readByHand, setApart, unjoin, type ByHand } from "./projects";

let at = 100;
const s = (machine: string, cwd: string, more: Partial<SessionInfo> = {}) => ({ machine, cwd, sessionId: `${machine}:${cwd}`, updatedAt: at--, ...more }) as SessionInfo;
const none: ByHand = { joined: {}, apart: [] };
const of = (all: SessionInfo[], hand = none) => projectGroups(all, (m) => (m === "pc" ? "C:\\Users\\me" : "/home/me"), hand);
const shape = (all: SessionInfo[], hand = none) => of(all, hand).map((g) => [g.name, g.places.map((p) => p.machine).join("+"), g.sessions.length]);

const repo = "github.com/me/garden";
const garden = [s("local", "/home/me/dev/garden", { repo }), s("pc", "C:\\src\\plants", { repo }), s("local", "/home/me/night/blue", { repo, project: "/home/me/dev/garden" })];
const bread = [s("local", "/home/me/Bread"), s("pc", "D:\\bread\\")];

describe("one entry for each project", () => {
  it("joins by the address first, and by the name of the folder without one", () => {
    expect(shape([...garden, ...bread])).toEqual([["garden", "local+pc", 3], ["Bread", "local+pc", 2]]);
    // No address there: the same name is enough when only one project has it.
    expect(shape([garden[0], s("server", "/srv/garden")])).toEqual([["garden", "local+server", 2]]);
    expect(shape([garden[0], s("pc", "D:\\garden", { repo: "github.com/you/garden" }), s("server", "/srv/garden")]).length).toBe(3);
  });
  it("keeps the home folders together, and apart from a project", () => {
    expect(shape([s("local", "/home/me/"), s("pc", "C:\\Users\\me"), s("server", "/srv/me"), s("server", "")])).toEqual([["Home folder", "local+pc", 2], ["me", "server", 1], ["(no folder)", "server", 1]]);
  });
  it("does what the person says", () => {
    const [g, b] = of([...garden, ...bread]);
    const joined = join(none, b.key, g.key);
    expect(shape([...garden, ...bread], joined)).toEqual([["garden", "local+pc+local+pc", 5]]);
    expect(of([...garden, ...bread], joined)[0].joined).toEqual([{ key: b.key, name: "Bread" }]);
    // The other way round, and back.
    expect(of([...garden, ...bread], join(joined, g.key, b.key))).toHaveLength(1);
    expect(of([...garden, ...bread], unjoin(joined, b.key))).toHaveLength(2);
    const apart = setApart(none, b.places[1], true);
    expect(shape(bread, apart)).toEqual([["Bread", "local", 1], ["bread", "pc", 1]]);
    expect(shape(bread, setApart(apart, b.places[1], false))).toEqual([["Bread", "local+pc", 2]]);
  });
  it("takes nothing broken from what was kept", () => {
    for (const bad of [null, "{", "3", '{"joined":[1],"apart":{}}']) expect(readByHand(bad)).toEqual(none);
    expect(of(garden, { joined: { a: "b", b: "a", ["r:" + repo]: "r:" + repo }, apart: [] })).toHaveLength(1);
  });
});
