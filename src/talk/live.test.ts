import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { blocks, grown, isLive, liveRows, type Row } from "./pure";

describe("what Claude writes now", () => {
  it("grows by its parts, and goes when the transcript has it", () => {
    let l = grown([], [{ id: 1, from: 0, to: 5, text: "Hello" }]);
    l = grown(l, [{ id: 1, from: 5, to: 9, text: " ü!" }, { id: 2, from: 0, to: 1, text: "M" }]);
    expect(l.map((t) => t.text)).toEqual(["Hello ü!", "M"]);
    expect(grown(l, [{ id: 2, from: 1, to: 2, text: "o" }])).toEqual([{ id: 2, to: 2, text: "Mo" }]);
    expect(grown(l, [])).toEqual([]);
  });

  it("stands at the end as Claude's words", () => {
    const rows: Row[] = [{ id: "a", at: 0, kind: "person", text: "Hi" }];
    const all = blocks([...rows, ...liveRows([{ id: 3, to: 2, text: "Yo" }, { id: 4, to: 1, text: " " }])]);
    expect(all.map((b) => [b.kind, isLive(b.id)])).toEqual([["said", false], ["text", true]]);
  });
});

// The mod itself, with a Claude Code and a Tether made up here.
describe("the mod", () => {
  type Hook = (...a: any[]) => any;
  const load = async (env: Record<string, string>, tether: (path: string, init: any, url: string) => any) => {
    vi.resetModules();
    const { register } = (await import("../../src-tauri/mod/hooks/register.js" as string)) as { register: (on: (e: string, f: Hook) => void) => void };
    const hooks = new Map<string, Hook>();
    register((e, f) => void hooks.set(e, f));
    const filled: unknown[] = [];
    const $ = {
      env: { get: async (k: string) => env[k] },
      fs: { read: async () => JSON.stringify({ port: 7, key: "k" }) },
      clock: { after: (ms: number, f: () => void) => void setTimeout(f, ms) },
      http: { fetch: async (url: string, init: any) => tether(new URL(url).pathname, init, url) },
      prompt: { fill: async (a: unknown) => (filled.push(a), { isFilled: true }), read: async () => ({ text: "", cursor: 0 }) },
    };
    const run = (e: string, input: object) => hooks.get(e)!($, input, async (x: unknown) => x);
    const step = async (pieces: any[], input: object = { index: 0 }) => {
      const out: any[] = [];
      const beneath = Object.assign((async function* () { yield* pieces; })(), { result: Promise.resolve("the result") });
      const it = hooks.get("turn.step")!($, input, () => beneath);
      for (;;) {
        const { value, done } = await it.next();
        if (done) return { out, result: value };
        out.push(value);
      }
    };
    return { run, step, filled };
  };
  const text = (t: string, index = 0) => ({ kind: "text", index, text: t });
  const never = () => new Promise(() => {});

  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it("passes every piece on unchanged, whatever becomes of Tether", async () => {
    const pieces = [{ kind: "engine", index: 0 }, text("a"), text("b"), { kind: "tool", index: 1, name: "Bash" }, text("c", 2), { kind: "stop" }];
    for (const tether of [never, () => { throw new Error("gone"); }, () => ({ ok: false }), () => ({ ok: true, text: "" })]) {
      const m = await load({ TETHER_VIEW: "/t/1.sock" }, tether);
      expect(await m.run("session.start", { cwd: "/" })).toEqual({ cwd: "/" });
      const got = await m.step(pieces);
      expect(got.out).toEqual(pieces);
      expect(got.out.every((p, i) => p === pieces[i])).toBe(true);
      expect(got.result).toBe("the result");
      await vi.advanceTimersByTimeAsync(20000);
    }
  });

  it("says what is written, in order, joined, and nothing of an agent", async () => {
    const said: any[] = [];
    let slow = 200;
    const m = await load({ TETHER_VIEW: "/t/1.sock" }, async (path, init) => {
      if (path !== "/in") return never();
      expect(init.socketPath).toBe("/t/1.sock");
      const items = JSON.parse(init.body);
      await new Promise((r) => setTimeout(r, slow));
      slow = 0;
      said.push(...items);
      return { ok: true, text: "" };
    });
    await m.run("session.start", {});
    await m.step([text("a"), text("b"), { kind: "tool", index: 1 }, text("c", 2)]);
    await vi.advanceTimersByTimeAsync(60);
    // while the first is on its way
    await m.step([text("d")], { index: 1 });
    await m.step([text("not mine")], { index: 0, agentId: "x" });
    await m.run("prompt.submit", { text: "next" });
    await m.run("turn.complete", {});
    await vi.advanceTimersByTimeAsync(1000);
    expect(said).toEqual([
      { what: "piece", block: "0.0", text: "ab" }, { what: "end" }, { what: "piece", block: "0.2", text: "c" }, { what: "end" },
      { what: "piece", block: "1.0", text: "d" }, { what: "end" }, { what: "submit", text: "next" }, { what: "over" },
    ]);
  });

  it("keeps little while nobody listens, and says that something is missing", async () => {
    const said: any[] = [];
    let there = false;
    const m = await load({ TETHER_VIEW: "/t/1.sock" }, (path, init) => {
      if (!there) throw new Error("gone");
      if (path !== "/in") return never();
      said.push(...JSON.parse(init.body));
      return { ok: true };
    });
    await m.run("session.start", {});
    for (let i = 0; i < 40; i++) await m.step([text("x".repeat(20000))], { index: i });
    await m.run("prompt.submit", { text: "kept" });
    there = true;
    await vi.advanceTimersByTimeAsync(10000);
    expect(said[0]).toEqual({ what: "gap" });
    expect(said.filter((n) => n.what === "submit")).toEqual([{ what: "submit", text: "kept" }]);
    expect(JSON.stringify(said).length).toBeLessThan(300000);
  });

  it("does what it is told and nothing else, over a port with its key too", async () => {
    const orders = [{ id: 1, do: "fill", text: "hey" }, { id: 2, do: "press" }];
    const said: any[] = [];
    const m = await load({ TETHER_VIEW: "/t/1.json" }, (path, init, url) => {
      expect([new URL(url).host, init.headers["x-key"], init.socketPath]).toEqual(["127.0.0.1:7", "k", undefined]);
      if (path === "/in") return said.push(...JSON.parse(init.body)), { ok: true };
      const o = orders.shift();
      return o ? { ok: true, text: JSON.stringify(o) } : never();
    });
    await m.run("session.start", {});
    await vi.advanceTimersByTimeAsync(100);
    expect(m.filled).toEqual([{ text: "hey", mode: "replace" }]);
    expect(said).toEqual([{ what: "answer", id: 1, value: { isFilled: true } }, { what: "answer", id: 2, value: { error: "unknown order" } }]);
  });

  it("is silent where no page is wanted", async () => {
    const tether = vi.fn();
    const m = await load({}, tether);
    await m.run("session.start", {});
    await m.step([text("a")]);
    await m.run("prompt.submit", { text: "x" });
    await vi.advanceTimersByTimeAsync(20000);
    expect(tether).not.toHaveBeenCalled();
  });
});
