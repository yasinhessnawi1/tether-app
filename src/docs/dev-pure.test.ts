import { describe, expect, it } from "vitest";
import { devServer, foundServer, guessServer, localPort, parseServers } from "./dev-pure";

describe("dev server", () => {
  it.each([
    ["http://localhost:5173/", 5173],
    ["http://localhost/", 80],
    ["https://localhost/", 443],
    ["http://app.localhost:3000/x", 3000],
    ["https://example.com/", null],
    ["http://192.168.1.2:3000/", null],
    ["nonsense here", null],
  ])("port of %s", (u, p) => expect(localPort(u)).toBe(p));

  it("takes one plain line and an address on this Mac", () => {
    expect(devServer(" npm run dev ", "localhost:3000")).toEqual({ command: "npm run dev", url: "http://localhost:3000/" });
    expect(devServer("npm run tauri dev", "")).toEqual({ command: "npm run tauri dev", url: null });
    for (const [c, a] of [["", "localhost:1"], ["a\nb", ""], ["a\rb", ""], ["a\u202eb", ""], ["x", "https://example.com"], ["x".repeat(1001), ""]]) expect(typeof devServer(c, a), c).toBe("string");
  });

  it("reads Claude's answer, and nothing that is none", () => {
    expect(foundServer('{"command":"make run","url":"http://localhost:8000"}')).toEqual({ command: "make run", url: "http://localhost:8000/" });
    expect(foundServer('{"command":"make app","url":null}')).toEqual({ command: "make app", url: null });
    for (const bad of ["", "null", "{}", '{"command":3}', '{"command":"a\\nb"}', '{"command":"a","url":"https://example.com"}', '{"command":']) expect(foundServer(bad), bad).toBeNull();
  });

  it("guesses from package.json", () => {
    const p = (scripts: object) => JSON.stringify({ scripts });
    expect(guessServer(p({ dev: "vite" }), ["pnpm-lock.yaml"])).toEqual({ command: "pnpm run dev", address: "localhost:5173" });
    expect(guessServer(p({ dev: "cross-env A=1 next dev" }), ["package-lock.json"])).toEqual({ command: "npm run dev", address: "localhost:3000" });
    expect(guessServer(p({ start: "next dev -p 4000" }), ["yarn.lock"])).toEqual({ command: "yarn run start", address: "localhost:4000" });
    expect(guessServer(p({ start: "node server.js" }), [])).toEqual({ command: "npm run start", address: "" });
    expect(guessServer(p({ build: "tsc" }), [])).toBeNull();
    expect(guessServer("nonsense", [])).toBeNull();
  });

  it("reads what it wrote", () => {
    const s = { p: { command: "npm run dev", url: "http://localhost:3000/" }, q: { command: "make app", url: null } };
    expect(parseServers(JSON.stringify(s))).toEqual(s);
    expect(parseServers(JSON.stringify({ p: null, q: { url: "x" }, r: { command: "a\nb", url: null } }))).toEqual({});
    for (const bad of [null, "[]", "nonsense"]) expect(parseServers(bad)).toEqual({});
  });
});
