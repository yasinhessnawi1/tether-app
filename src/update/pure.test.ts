import { describe, expect, it } from "vitest";
import { mayRestart, parseReopen, type Moment } from "./pure";

const away: Moment = { dirty: 0, asking: false, pages: 0, focused: false, fullscreen: false, here: true, idleS: 0, awayS: 200 };

describe("when a new version takes over by itself", () => {
  const cases: [string, Partial<Moment>, boolean][] = [
    ["the person works in another app", {}, true],
    ["only just left", { awayS: 60 }, false],
    ["in use", { focused: true }, false],
    ["in front, but nobody is there", { focused: true, idleS: 400 }, true],
    ["unsaved edits", { dirty: 1, idleS: 9999 }, false],
    ["a question is open", { asking: true, idleS: 9999 }, false],
    ["full screen", { fullscreen: true, idleS: 9999 }, false],
    ["on another desktop", { here: false, idleS: 9999 }, false],
    ["a web page may hold a draft", { pages: 1 }, false],
    ["a web page, for long", { pages: 1, awayS: 1900 }, true],
    ["a web page, nobody there for long", { pages: 1, focused: true, idleS: 1900 }, true],
  ];
  it.each(cases)("%s", (_, m, want) => expect(mayRestart({ ...away, ...m })).toBe(want));
});

describe("files to open again", () => {
  it("reads its own note", () => {
    const files = [{ machine: "local", path: "/a" }, { machine: "peer:x", path: "/b" }];
    expect(parseReopen(JSON.stringify({ files, active: 0 }))).toEqual({ files, active: 0 });
    expect(parseReopen(JSON.stringify({ files, active: 7 })).active).toBe(1);
    const part = [{ machine: "local", path: "/r/a/b.html", root: "/r" }];
    expect(parseReopen(JSON.stringify({ files: part, active: 0 })).files).toEqual(part);
    expect(parseReopen(JSON.stringify({ files: [{ ...part[0], root: 7 }], active: 0 })).files).toEqual([{ machine: "local", path: "/r/a/b.html" }]);
  });
  it.each([null, "", "{", "[]", "null", '{"files":[{"path":1}]}', '{"files":[{"machine":"local","path":""}]}'])("opens nothing for %s", (raw) =>
    expect(parseReopen(raw)).toEqual({ files: [], active: -1 }),
  );
});
