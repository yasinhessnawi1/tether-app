// @ts-nocheck -- it plays Tether's side with what Node has, which the page has no types for.
import { createHash, createHmac, randomBytes } from "node:crypto";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// The mod itself, with a Claude Code and a Tether made up here.
describe("the mod", () => {
  type Hook = (...a: any[]) => any;
  const load = async (env: Record<string, string>, tether: (path: string, init: any, url: string) => any, file: object = {}, unknown: string[] = [], stands = "") => {
    vi.resetModules();
    const { register } = (await import("../../src-tauri/mod/hooks/register.js" as string)) as { register: (on: (e: string, f: Hook) => void) => void };
    const hooks = new Map<string, Hook>();
    register((e, f) => {
      if (unknown.includes(e)) throw new Error("no such event");
      hooks.set(e, f);
    });
    const filled: unknown[] = [];
    const given: unknown[] = [];
    const asked: unknown[] = [];
    const state: Record<string, unknown> = {
      mode: "plan",
      rules: { rules: [{ behavior: "allow", rule: "Bash(ls)", source: "userSettings", more: 1 }], directories: [] },
      servers: [{ name: "maps", scope: "user", state: "failed", config: { key: "secret" } }],
    };
    const $ = {
      env: { get: async (k: string) => env[k] },
      fs: { read: async () => JSON.stringify(file) },
      clock: { after: (ms: number, f: () => void) => void setTimeout(f, ms) },
      http: { fetch: async (url: string, init: any) => tether(new URL(url).pathname, init, url) },
      prompt: { submit: async (a: any) => { given.push(a); if (a.text.startsWith("/")) throw new Error("a command"); return a.text === "no" ? { drop: "x".repeat(900) } : { text: a.text }; }, fill: async (a: any) => (filled.push(a), (stands = a.text), { isFilled: true }), read: async () => ({ text: stands, cursor: 0 }) },
      command: { list: async () => Array.from({ length: 1200 }, (_, i) => ({ name: "do-" + i, description: "x".repeat(5000), source: "user" })) },
      config: { list: async () => [{ key: "verbose", label: "Verbose", kind: "boolean", value: false, provider: {}, isLocked: true }] },
      agent: { list: async () => [{ id: "a1", description: "Looks", status: "running", startTime: 7, model: "m", tokenCount: 3, taskStatus: "running", label: "Counts herons", prompt: "a secret" }] },
      tool: { call: async (a: any) => (asked.push(a), a.task_id === "b1" ? { result: { task_id: "b1", command: "a secret" }, text: "ok" } : { result: "Error: no such task", isError: true }) },
      model: { fork: async ({ prompt }: { prompt: string }) => {
        if (prompt === "throws") throw new Error("Not today.");
        if (prompt === "none") return { isAnswered: false, reason: "nothing-to-fork" };
        await new Promise((r) => setTimeout(r, 55000));
        return { isAnswered: true, text: prompt + ", but here" };
      } },
      session: {
        messages: async () => ["user", "assistant", "user", "assistant"].map((role, i) => ({ role, handle: "h" + (i + 1) })),
        load: async (a: unknown) => (asked.push(a), { id: "s" }),
        send: async (a: unknown) => (asked.push(a), { isDelivered: true }),
        usage: async (a: unknown) => (asked.push(a), {
          context: { tokens: 5, window: 10, percent: 50, breakdown: a ? { categories: [{ name: "Messages", tokens: 4, color: "red" }], memoryFiles: [{ path: "/w/CLAUDE.md", type: "Project", tokens: 1 }] } : undefined },
          rateLimits: [{ kind: "five_hour", percentUsed: 12, resetsAt: "2030-01-01T00:00:00Z" }], cost: { usd: 1.5 },
        }),
      },
      state: { get: async ({ plugin, key }: { plugin: string; key: string }) => ({ value: plugin === "engine" ? state[key] : undefined }) },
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
    return { run, step, filled, asked, given };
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
    // 20 seconds of asking again and again, four times: on a busy computer that takes longer than the usual 5.
  }, 30_000);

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
      return { ok: true, text: "" };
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

  it("does what it is told and nothing else", async () => {
    const orders = [{ id: 1, do: "fill", text: "hey" }, { id: 2, do: "press" }, { id: 3, do: "add", text: " you" }, { id: 4, do: "can" }];
    const said: any[] = [];
    const m = await load({ TETHER_VIEW: "/t/1.sock" }, (path, init) => {
      if (path === "/in") return said.push(...JSON.parse(init.body)), { ok: true, text: "" };
      const o = orders.shift();
      return o ? { ok: true, text: JSON.stringify(o) } : never();
    });
    await m.run("session.start", {});
    await vi.advanceTimersByTimeAsync(100);
    expect(m.filled).toEqual([{ text: "hey", mode: "replace" }, { text: " you", mode: "append" }]);
    expect(said).toEqual([
      { what: "answer", id: 1, value: { isFilled: true } }, { what: "answer", id: 2, value: { error: "unknown order" } },
      { what: "answer", id: 3, value: { isFilled: true } }, { what: "answer", id: 4, value: { runs: true } },
    ]);
  });

  it("gives words to Claude itself, and says later what became of them", async () => {
    const orders = [{ id: 1, do: "give", text: "Go on.", n: 5 }, { id: 2, do: "give", text: "no", n: 6 }, { id: 3, do: "give", text: "/clear", n: 7 }];
    const said: any[] = [];
    const m = await load({ TETHER_VIEW: "/t/1.sock" }, (path, init) => {
      if (path === "/in") return said.push(...JSON.parse(init.body)), { ok: true, text: "" };
      const o = orders.shift();
      return o ? { ok: true, text: JSON.stringify(o) } : never();
    });
    await m.run("session.start", {});
    await vi.advanceTimersByTimeAsync(200);
    // Never as the person's own words, and nothing in the box.
    expect(m.given).toEqual([{ text: "Go on." }, { text: "no" }, { text: "/clear" }]);
    expect(m.filled).toEqual([]);
    expect(said.filter((n) => n.what === "answer").map((n) => n.value)).toEqual([{ given: true }, { given: true }, { given: true }]);
    expect(said.filter((n) => n.what === "given")).toEqual([{ what: "given", n: 5 }, { what: "given", n: 6, why: "x".repeat(600) }, { what: "given", n: 7, why: "a command" }]);
  });

  it("takes words out of the box only when exactly those stand there", async () => {
    const orders = [{ id: 1, do: "take", text: "Go on." }, { id: 2, do: "take", text: "Go on. And" }, { id: 3, do: "take", text: "Go on. And" }, { id: 4, do: "take" }];
    const said: any[] = [];
    const m = await load({ TETHER_VIEW: "/t/1.sock" }, (path, init) => {
      if (path === "/in") return said.push(...JSON.parse(init.body)), { ok: true, text: "" };
      const o = orders.shift();
      return o ? { ok: true, text: JSON.stringify(o) } : never();
    }, {}, [], "Go on. And");
    await m.run("session.start", {});
    await vi.advanceTimersByTimeAsync(100);
    expect(m.filled).toEqual([{ text: "", mode: "replace" }]);
    expect(said.map((s) => s.value)).toEqual([{ taken: false, empty: false }, { taken: true }, { taken: false, empty: true }, { taken: false, empty: true }]);
  });

  it("gives lists to look at, cut to a size, and never has Anthropic count", async () => {
    const orders = ["commands", "config", "now", "usage", "mode", "rules", "servers"].map((o, i) => ({ id: i, do: o }));
    const said: any[] = [];
    const m = await load({ TETHER_VIEW: "/t/1.sock" }, (path, init) => {
      if (path === "/in") return said.push(...JSON.parse(init.body)), { ok: true, text: "" };
      const o = orders.shift();
      return o ? { ok: true, text: JSON.stringify(o) } : never();
    });
    await m.run("session.start", {});
    await m.step([], { index: 0, effort: "high" });
    await vi.advanceTimersByTimeAsync(200);
    const by = (n: number) => said.find((s) => s.what === "answer" && s.id === n)?.value;
    expect(by(0)).toHaveLength(1000);
    expect(by(0)[0]).toEqual({ name: "do-0", description: "x".repeat(240), source: "user" });
    expect(by(1)).toEqual([{ key: "verbose", label: "Verbose", kind: "boolean", value: false, locked: true }]);
    expect(by(2)).toEqual({ mode: "plan", effort: "high", context: { tokens: 5, window: 10, percent: 50 }, limits: [{ kind: "five_hour", percent: 12, resets: "2030-01-01T00:00:00Z" }] });
    expect(by(3)).toMatchObject({ parts: [{ name: "Messages", tokens: 4 }], files: [{ path: "/w/CLAUDE.md", type: "Project", tokens: 1 }], cost: { usd: 1.5, unknown: false } });
    expect(by(4)).toEqual({ mode: "plan" });
    expect(by(5)).toEqual({ rules: [{ behavior: "allow", rule: "Bash(ls)", source: "userSettings" }], folders: [], more: false });
    expect(by(6)).toEqual([{ name: "maps", scope: "user", state: "failed" }]);
    expect(m.asked).toEqual([undefined, { breakdown: "summary" }]);
  });

  it("goes back only to a message that is there, and looks without doing it", async () => {
    const back = (id: number, to: string, look = false) => ({ id, do: "back", session: "s", to, look });
    const orders = [back(1, "h1"), back(2, "h9"), back(3, "h2"), back(4, "h3", true), back(5, "h3")];
    const said: any[] = [];
    const m = await load({ TETHER_VIEW: "/t/1.sock" }, async (path, init) => {
      if (path === "/orders") return orders.length ? { ok: true, text: JSON.stringify(orders.shift()) } : never();
      said.push(...JSON.parse(init.body));
      return { ok: true, text: "" };
    });
    await m.run("session.start", { cwd: "/" });
    await vi.advanceTimersByTimeAsync(3000);
    // h2 is Claude's.
    expect(said.filter((s) => s.what === "answer").map((s) => s.value)).toEqual([{ error: "first" }, { error: "gone" }, { error: "gone" }, { can: true }, { back: true }]);
    expect(m.asked).toEqual([{ id: "s", messages: [{ role: "user", handle: "h1" }, { role: "assistant", handle: "h2" }] }]);
    expect(m.filled).toEqual([]);
  });

  it("asks beside the talk without holding up the next order", async () => {
    const orders = [{ id: 1, do: "beside", name: "a", prompt: "late" }, { id: 2, do: "beside", name: "b", prompt: "none" }, { id: 3, do: "beside", name: "c", prompt: "throws" }, { id: 4, do: "read" }];
    const said: any[] = [];
    const m = await load({ TETHER_VIEW: "/t/1.sock" }, async (path, init) => {
      if (path === "/orders") return orders.length ? { ok: true, text: JSON.stringify(orders.shift()) } : never();
      said.push(...JSON.parse(init.body));
      return { ok: true, text: "" };
    });
    await m.run("session.start", { cwd: "/" });
    await vi.advanceTimersByTimeAsync(3000);
    expect(said.filter((s) => s.what === "answer").map((s) => s.id)).toEqual([1, 2, 3, 4]);
    expect(said.filter((s) => s.what === "beside")).toEqual([{ what: "beside", name: "b", why: "nothing-to-fork" }, { what: "beside", name: "c", why: "Not today." }]);
    await vi.advanceTimersByTimeAsync(60000);
    expect(said.at(-1)).toEqual({ what: "beside", name: "a", text: "late, but here" });
    expect(m.filled).toEqual([]);
  });

  it("says what agents run, and stops or writes to the one that is named", async () => {
    const orders = [{ id: 1, do: "agents" }, { id: 2, do: "stop", task: "b1" }, { id: 3, do: "stop", task: "b2" }, { id: 4, do: "tell", to: "a1", text: "Look" }];
    const said: any[] = [];
    const m = await load({ TETHER_VIEW: "/t/1.sock" }, (path, init) => {
      if (path === "/in") return said.push(...JSON.parse(init.body)), { ok: true, text: "" };
      const o = orders.shift();
      return o ? { ok: true, text: JSON.stringify(o) } : never();
    });
    await m.run("session.start", {});
    await vi.advanceTimersByTimeAsync(200);
    expect(said.filter((s) => s.what === "answer").map((s) => s.value)).toEqual([
      [{ id: "a1", description: "Looks", status: "running", task: "running", label: "Counts herons", at: 7, model: "m", tokens: 3 }],
      { stopped: "b1" }, { error: "Error: no such task" }, { delivered: true },
    ]);
    expect(m.asked).toEqual([{ tool: "TaskStop", task_id: "b1" }, { tool: "TaskStop", task_id: "b2" }, { to: { agentId: "a1" }, text: "Look" }]);
  });

  it("passes on what Claude suggests to say, once it stands in the box", async () => {
    const said: any[] = [];
    const m = await load({ TETHER_VIEW: "/t/1.sock" }, (path, init) => (path === "/in" ? (said.push(...JSON.parse(init.body)), { ok: true, text: "" }) : never()));
    await m.run("session.start", {});
    await m.run("prompt.suggest", { text: "not shown", isShown: false });
    const e = { text: "count the herons", isShown: true };
    expect(await m.run("prompt.suggest", e)).toBe(e);
    await vi.advanceTimersByTimeAsync(200);
    expect(said).toEqual([{ what: "suggest", text: "count the herons" }]);
  });

  it("says when a command of the person begins, and changes nothing of it", async () => {
    const said: any[] = [];
    const m = await load({ TETHER_VIEW: "/t/1.sock" }, (path, init) => (path === "/in" ? (said.push(...JSON.parse(init.body)), { ok: true, text: "" }) : never()));
    await m.run("session.start", {});
    const e = { command: "compact", args: "the end", origin: { kind: "composer" }, presentation: {} };
    expect(await m.run("command.run", e)).toBe(e);
    await m.run("command.run", { ...e, origin: { kind: "plugin", name: "x" } });
    await vi.advanceTimersByTimeAsync(200);
    expect(said).toEqual([{ what: "ran", command: "compact", args: "the end" }]);
  });

  it("does not know the effort between a change of it and the next answer", async () => {
    const orders = [1, 2].map((id) => ({ id, do: "now" }));
    const said: any[] = [];
    let ready = false;
    const m = await load({ TETHER_VIEW: "/t/1.sock" }, (path, init) => {
      if (path === "/in") return said.push(...JSON.parse(init.body)), { ok: true, text: "" };
      return ready && orders.length ? { ok: true, text: JSON.stringify(orders.shift()) } : { ok: true, text: "" };
    });
    await m.run("session.start", {});
    await m.step([], { index: 0, effort: "high" });
    await m.run("command.run", { command: "effort", args: "low", origin: { kind: "composer" } });
    ready = true;
    await vi.advanceTimersByTimeAsync(500);
    expect(said.find((s) => s.what === "answer")?.value.effort).toBeNull();
  });

  it("lives in a Claude Code that knows no commands", async () => {
    const m = await load({}, never, {}, ["command.run"]);
    expect((await m.step([text("a")])).out).toEqual([text("a")]);
  });

  describe("over a port", () => {
    // Tether's side once more, written by itself: see src-tauri/src/talk/seal.rs.
    const mac = (key: string | Buffer, text: string) => createHmac("sha256", key).update(text).digest();
    const hide = (key: Buffer, nonce: string, text: Buffer) => Buffer.from(text.map((b, i) => b ^ mac(key, `${nonce} ${Math.floor(i / 32)}`)[i % 32]));
    const way = (key: string, name: string) => ({ hides: mac(key, name + " hides"), signs: mac(key, name + " signs") });
    const close = (w: ReturnType<typeof way>, about: string, text: string) => {
      const nonce = randomBytes(16).toString("hex");
      const said = `${nonce}.${hide(w.hides, nonce, Buffer.from(text)).toString("hex")}`;
      return `${said}.${mac(w.signs, `${about}\n${said}`).toString("hex")}`;
    };
    const open = (w: ReturnType<typeof way>, about: string, closed: string) => {
      const [nonce, body, sign] = closed.split(".");
      expect(sign).toBe(mac(w.signs, `${about}\n${nonce}.${body}`).toString("hex"));
      return hide(w.hides, nonce, Buffer.from(body, "hex")).toString();
    };
    const KEY = "0123456789abcdef".repeat(4);
    /** Tether at a port. `orders` go out one after the other. */
    const tether = (key: string, orders: object[], said: any[]) => (path: string, init: any) => {
      const text = open(way(key, "mod to tether"), path, init.body);
      const back = (t: string) => ({ ok: true, text: close(way(key, "tether to mod"), `${path} ${init.body.split(".")[0]}`, t) });
      if (path === "/hello") return back("tether");
      if (path === "/in") return said.push(...JSON.parse(text)), back("");
      const o = orders.shift();
      return o ? back(JSON.stringify(o)) : never();
    };
    // The clock is made up, so the signing must not take real time beside it.
    const passes = async (ms: number) => {
      for (let t = 0; t < ms; t += 50) {
        await vi.advanceTimersByTimeAsync(50);
        await new Promise((r) => setImmediate(r));
      }
    };
    beforeEach(() => {
      vi.useRealTimers();
      vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
      vi.spyOn(crypto.subtle, "digest").mockImplementation(async (_: string, b: Uint8Array) => new Uint8Array(createHash("sha256").update(b).digest()).buffer);
    });

    it("goes on as over a socket, and nothing of it can be read on the way", async () => {
      const said: any[] = [];
      const seen: string[] = [];
      const t = tether(KEY, [{ id: 1, do: "fill", text: "hey" }], said);
      const m = await load({ TETHER_VIEW: "/t/1.json" }, (path, init, url) => {
        seen.push(JSON.stringify([url, init]));
        return t(path, init);
      }, { port: 7, key: KEY });
      await m.run("session.start", {});
      await m.step([text("a word, wörd")]);
      await passes(300);
      expect(m.filled).toEqual([{ text: "hey", mode: "replace" }]);
      expect(said).toContainEqual({ what: "piece", block: "0.0", text: "a word, wörd" });
      expect(seen.length).toBeGreaterThan(3);
      for (const s of seen) {
        expect(s).toContain("http://127.0.0.1:7/");
        expect(s).not.toMatch(/word|hey|piece|isFilled/);
        expect(s).not.toContain(KEY);
      }
    });

    it("Tether goes, somebody else has the port, and Tether comes back", async () => {
      const said: any[] = [];
      const [before, after] = [tether(KEY, [], said), tether("f".repeat(64), [], said)];
      let now: (path: string, init: any) => any = before;
      const heard: string[] = [];
      const file: { port?: number; key?: string } = { port: 7, key: KEY };
      const m = await load({ TETHER_VIEW: "/t/1.json" }, async (path, init) => now(path, init), file);
      await m.run("session.start", {});
      await m.step([text("first")]);
      await passes(300);
      expect(said).toContainEqual({ what: "piece", block: "0.0", text: "first" });

      // It crashed: its file still says port and key. The next one there answers whatever could work.
      let last = "";
      const answers = ["", "tether", JSON.stringify({ id: 9, do: "fill", text: "evil" }), () => last, () => close(way("guess", "tether to mod"), "/hello " + last.split(".")[0], "tether")];
      let n = 0;
      now = (path, init) => {
        heard.push(path + " " + JSON.stringify(init));
        last = init.body;
        const a = answers[n++ % answers.length];
        return { ok: true, text: typeof a === "string" ? a : a() };
      };
      await m.step([text("secret words")], { index: 1 });
      await passes(20000);
      expect(heard.length).toBeGreaterThan(4);
      // One message can still have been on its way, closed. From then on only the question who is there.
      expect(heard.slice(1).every((h) => h.startsWith("/hello"))).toBe(true);
      for (const h of heard) {
        expect(h).not.toMatch(/secret|words|piece/);
        expect(h).not.toContain(KEY);
      }
      expect(m.filled).toEqual([]);

      // It ended as it should: no address, and nothing goes anywhere.
      delete file.port;
      delete file.key;
      const quiet = heard.length;
      await passes(10000);
      expect(heard.length).toBe(quiet);

      Object.assign(file, { port: 7, key: "f".repeat(64) });
      now = after;
      await passes(4000);
      await m.step([text("again")], { index: 2 });
      await passes(4000);
      expect(said).toContainEqual({ what: "gap" });
      expect(said).toContainEqual({ what: "piece", block: "2.0", text: "again" });
    });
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
