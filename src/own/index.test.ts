import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Change, Entries, Old } from "./pure";

// The backend of these tests: a file, and calls that can be held back.
const back = vi.hoisted(() => ({
  file: [] as [string, string, unknown][],
  puts: [] as unknown[][],
  opened: [] as unknown[],
  fail: null as string | null,
  hold: null as Promise<void> | null,
  news: () => {},
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: (_: string, f: () => void) => ((back.news = f), Promise.resolve(() => {})) }));
vi.mock("../api", () => ({
  api: {
    log: () => Promise.resolve(),
    async ownOpen(old: Old[] | null) {
      back.opened.push(old);
      await back.hold;
      if (back.fail) throw back.fail;
      const { changed } = await import("./pure");
      const there = new Set(back.file.map((e) => e[0] + e[1]));
      if (old) back.file = changed(back.file, old.filter((o) => !there.has(o.kind + o.key)));
      return { all: back.file.slice(), damaged: null };
    },
    async ownPut(changes: Change[]) {
      if (back.fail) throw back.fail;
      const { changed } = await import("./pure");
      back.puts.push(changes);
      back.file = changed(back.file, changes);
    },
  },
}));

const store = new Map<string, string>();
const settle = () => new Promise((r) => setTimeout(r, 5));
const name = (key: string, value: string | null): Change => ({ kind: "name", key, value });

async function fresh() {
  vi.resetModules();
  return import("./index");
}

beforeEach(() => {
  store.clear();
  Object.assign(back, { file: [] as Entries, puts: [], opened: [], fail: null, hold: null });
  vi.stubGlobal("window", globalThis);
  vi.stubGlobal("localStorage", { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v) });
});

describe("the settings in the page", () => {
  it("come from the old storage once, and the old keys stay", async () => {
    store.set("tether.ses.names", JSON.stringify({ s1: "One" }));
    const own = await fresh();
    await own.loadOwn();
    expect(own.mine().names.get("s1")).toBe("One");
    own.putOwn([name("s1", null), name("s2", "Two")]);
    expect([...own.mine().names]).toEqual([["s2", "Two"]]);
    await settle();
    expect(back.file).toEqual([["name", "s2", "Two"]]);
    expect(store.get("tether.ses.names")).toBe(JSON.stringify({ s1: "One" }));
  });

  it("never send half a character", async () => {
    const own = await fresh();
    await own.loadOwn();
    own.putOwn([name("s1", "One\ud83d")]);
    await settle();
    expect(back.puts).toEqual([[name("s1", "One")]]);
    expect(own.mine().names.get("s1")).toBe("One");
  });

  it("take what an older Tether changed meanwhile", async () => {
    store.set("tether.ses.names", JSON.stringify({ s1: "One" }));
    await (await fresh()).loadOwn();
    expect(back.puts).toEqual([]);
    store.set("tether.ses.names", JSON.stringify({ s1: "Changed there" }));
    const own = await fresh();
    await own.loadOwn();
    expect(own.mine().names.get("s1")).toBe("Changed there");
    await (await fresh()).loadOwn();
    expect(back.puts).toEqual([[name("s1", "Changed there")]]);
  });

  it("stand as they were when the file cannot be read, and it is said", async () => {
    store.set("tether.ses.names", JSON.stringify({ s1: "One" }));
    back.fail = "no access";
    const own = await fresh();
    await own.loadOwn();
    expect(own.mine().names.get("s1")).toBe("One");
    const said: string[] = [];
    own.followOwn((t) => said.push(t));
    expect(said).toEqual([expect.stringContaining("no access")]);
    own.putOwn([name("s1", "Two")]);
    await settle();
    expect(said[1]).toContain("could not be saved");
    expect(store.has("tether.own.before")).toBe(false);
  });

  it("open the window also when the file does not answer, and arrive later", async () => {
    vi.useFakeTimers();
    store.set("tether.ses.names", JSON.stringify({ s1: "One" }));
    back.file = [["name", "s1", "Newer"]];
    let go = () => {};
    back.hold = new Promise((r) => (go = r));
    const own = await fresh();
    const heard = vi.fn();
    own.onOwn(heard);
    const loaded = own.loadOwn();
    await vi.advanceTimersByTimeAsync(5000);
    await loaded;
    expect(own.mine().names.get("s1")).toBe("One");
    go();
    await vi.advanceTimersByTimeAsync(10);
    vi.useRealTimers();
    await settle();
    expect(own.mine().names.get("s1")).toBe("Newer");
    expect(heard).toHaveBeenCalledTimes(1);
  });

  it("of this device alone move to the file once, and the page keeps a copy for the first moment", async () => {
    store.set("tether.look.size", "125");
    store.set("tether.look.contrast", "more");
    store.set("tether.own.theme", "dark");
    let own = await fresh();
    await own.loadOwn();
    expect([own.mine().here.size, own.mine().here.contrast, own.mine().theme]).toEqual([125, true, null]);
    expect(store.get("tether.own.theme")).toBe("system");
    own.putOwn([{ kind: "here", key: "size", value: 90 }, { kind: "choice", key: "theme", value: "light" }]);
    await settle();
    expect(back.file.find((e) => e[1] === "size")).toEqual(["here", "size", 90]);
    expect([JSON.parse(store.get("tether.own.here")!).size, store.get("tether.own.theme"), store.get("tether.look.size")]).toEqual([90, "light", "125"]);
    // Changed in a terminal while the window was closed.
    back.file = back.file.map((e) => (e[1] === "size" ? ["here", "size", 150] : e));
    own = await fresh();
    await own.loadOwn();
    expect([own.mine().here.size, own.mine().here.contrast, own.mine().theme]).toEqual([150, true, "light"]);
    // The file cannot be read: as it was last.
    back.fail = "no access";
    own = await fresh();
    await own.loadOwn();
    expect([own.mine().here.size, own.mine().here.contrast, own.mine().theme]).toEqual([150, true, "light"]);
  });

  it("say when another computer changed something, and only then", async () => {
    const own = await fresh();
    await own.loadOwn();
    const heard = vi.fn();
    own.onOwn(heard);
    own.followOwn(() => {});
    await settle();
    own.putOwn([name("s1", "Mine")]);
    await settle();
    back.news();
    await settle();
    expect(heard).not.toHaveBeenCalled();
    back.file = [...back.file, ["name", "s2", "Theirs"]];
    back.news();
    await settle();
    expect(heard).toHaveBeenCalledTimes(1);
    expect([...own.mine().names.keys()]).toEqual(["s1", "s2"]);
  });

  it("do not go back to an older state while a change is being written", async () => {
    const own = await fresh();
    await own.loadOwn();
    own.followOwn(() => {});
    await settle();
    back.file = [["name", "s2", "Theirs"]];
    let go = () => {};
    back.hold = new Promise((r) => (go = r));
    back.news();
    await settle();
    own.putOwn([name("s1", "Mine")]);
    go();
    back.hold = null;
    expect(own.mine().names.get("s1")).toBe("Mine");
    await settle();
    await settle();
    expect(own.mine().names.get("s1")).toBe("Mine");
    expect(own.mine().names.get("s2")).toBe("Theirs");
  });
});
