import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Can, Spoken, VoiceHands } from "./voice";

/** What went to Tether, and what it says back. */
const back = vi.hoisted(() => ({
  can: "hold" as string,
  own: true,
  looks: null as Promise<void> | null,
  said: [] as string[],
  dictated: [] as [string, number][],
  done: (_: unknown) => {},
  fail: (_: unknown) => {},
  news: (_: { payload: unknown }) => {},
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: (_: string, f: typeof back.news) => ((back.news = f), Promise.resolve(() => {})) }));
vi.mock("../api", () => ({
  api: {
    async talkVoice(_: string, act: string) {
      if (act === "can") return await back.looks, { can: back.can, own: back.own };
      back.said.push(act);
      if (act === "hold") return new Promise((yes, no) => ([back.done, back.fail] = [yes, no]));
      return act === "on" ? "sent" : true;
    },
    dictate: async (act: string, id: number) => void back.dictated.push([act, id]),
  },
}));

class El {
  hidden = false;
  textContent = "";
  title = "";
  className = "";
  readonly classList = { toggle: () => {} };
  private readonly on = new Map<string, ((e: unknown) => void)[]>();
  setAttribute() {}
  setPointerCapture() {}
  appendChild(c: El) { if (c.textContent) this.textContent += c.textContent; }
  addEventListener(what: string, f: (e: unknown) => void) { this.on.set(what, [...(this.on.get(what) ?? []), f]); }
  removeEventListener(what: string, f: (e: unknown) => void) { this.on.set(what, (this.on.get(what) ?? []).filter((x) => x !== f)); }
  fire(what: string, e: object = {}) { for (const f of this.on.get(what) ?? []) f({ isTrusted: true, button: 0, pointerId: 1, detail: 1, preventDefault() {}, ...e }); }
}
const [win, doc] = [new El(), Object.assign(new El(), { hidden: false })];

let front = true;
let footer: string | null = "";
let put: string[] = [];
let says: string[] = [];
let offers: string[] = [];
let acts: [string, () => void][] = [];
const flush = () => vi.advanceTimersByTimeAsync(0);
const pass = (ms: number) => vi.advanceTimersByTimeAsync(ms);

async function page(can: Can = "hold", own = true) {
  Object.assign(back, { can, own, looks: null, said: [], dictated: [] });
  [front, footer, put, says, offers] = [true, "", [], [], []];
  vi.resetModules();
  const { Voice } = await import("./voice");
  const hands: VoiceHands = {
    pty: "p", footer: () => footer, front: () => front, put: (t) => void put.push(t),
    say: (t, ...a) => { if (t) says.push(t); acts = a; offers = a.map(([w]) => w); },
    terminal: () => {}, stay: () => {},
  };
  const v = new Voice(hands);
  await v.look();
  return { v, b: (v as unknown as { button: El }).button };
}
const spoken = (more: Partial<Spoken> = {}): Spoken => ({ why: null, text: "water the beds", sent: false, ...more });

beforeEach(() => {
  vi.useFakeTimers({ now: 1_767_225_600_000 });
  vi.stubGlobal("window", Object.assign(win, { setInterval, clearInterval, setTimeout, clearTimeout }));
  vi.stubGlobal("document", Object.assign(doc, { createElement: () => new El(), createTextNode: (t: string) => Object.assign(new El(), { textContent: t }) }));
  vi.stubGlobal("Node", El);
});
afterEach(() => (vi.useRealTimers(), vi.unstubAllGlobals()));

describe("speaking through Claude's voice", () => {
  it("holds until the person lets go, and puts the words into the box", async () => {
    const { b } = await page();
    expect(b.textContent).toBe("Speak (Claude)");
    b.fire("pointerdown");
    await flush();
    expect([back.said[0], b.textContent]).toEqual(["hold", "Keep holding"]);
    footer = "listening…";
    await pass(900);
    expect(b.textContent).toBe("Listening");
    expect(back.said.filter((s) => s === "held").length).toBeGreaterThanOrEqual(2);
    b.fire("pointerup");
    expect([back.said.at(-1), b.textContent]).toEqual(["go", "Writing"]);
    footer = "Transcribing…";
    await pass(2000);
    expect(back.said).not.toContain("quiet");
    footer = "";
    await pass(600);
    expect(back.said).toContain("quiet");
    back.done(spoken());
    await flush();
    expect([put, says, b.textContent]).toEqual([["water the beds"], [], "Speak (Claude)"]);
    const n = back.said.length;
    await pass(2000);
    expect(back.said.length, "nothing goes on after it").toBe(n);
  });

  it("lets go when the page is not in front, is left, or closes", async () => {
    for (const leave of [() => void (front = false), () => win.fire("blur"), () => doc.fire("visibilitychange"), (v: { close(): void }) => v.close()]) {
      const { v, b } = await page();
      footer = "listening…";
      b.fire("pointerdown");
      await pass(500);
      leave(v);
      await pass(100);
      expect(back.said).toContain("go");
      const at = back.said.indexOf("go");
      expect(back.said.slice(at)).not.toContain("held");
      back.done(spoken({ text: null }));
      await flush();
    }
  });

  it("says so when nothing listens, and why it ended", async () => {
    const { b } = await page();
    b.fire("pointerdown");
    await pass(4200);
    expect([back.said.includes("go"), says.at(-1)]).toEqual([false, "Claude Code does not say that it listens."]);
    // In other words than the known ones it may have listened: the box tells then.
    b.fire("pointerup");
    await pass(700);
    expect([back.said.includes("unsure"), back.said.includes("quiet")]).toEqual([true, false]);
    back.done(spoken({ text: "" }));
    await flush();
    expect(says.at(-1)).toMatch(/does not say that it listens\. It may say why/);
    for (const [got, want] of [[{ why: "asks", text: "" }, /asks something/], [{ text: null }, /stands in Claude's own box/], [{ text: "", sent: true }, /sent it by itself/]] as const) {
      b.fire("pointerdown");
      await flush();
      back.done(spoken(got));
      await flush();
      expect(says.at(-1)).toMatch(want);
      b.fire("pointerup");
    }
    expect(put).toEqual([]);
  });

  it("is held by the one who has pressed, and by nobody's script", async () => {
    const { b } = await page();
    b.fire("pointerdown", { isTrusted: false });
    b.fire("click", { isTrusted: false, detail: 0 });
    await flush();
    expect(back.said).toEqual([]);
    b.fire("click", { detail: 0 });
    await flush();
    b.fire("click", { detail: 0 });
    expect(back.said).toEqual(["hold", "go"]);
  });

  it("changes no mode, and turns it on only when asked", async () => {
    const { b } = await page("tap", false);
    b.fire("pointerdown");
    await flush();
    expect([back.said, says.at(-1), offers]).toEqual([[], expect.stringMatching(/set to tap/), ["Go to the terminal"]]);
    const off = await page("off");
    off.b.fire("pointerdown");
    await flush();
    off.b.fire("pointerup");
    expect([back.said, back.dictated, offers]).toEqual([[], [], ["Turn it on", "Use Tether's own"]]);
    back.can = "hold";
    acts[0][1]();
    await pass(1000);
    expect([back.said, off.b.textContent]).toEqual([["on"], "Speak (Claude)"]);
  });
});

describe("a microphone that never stays on", () => {
  it("does not begin when the person let go while it was looked up", async () => {
    for (const leave of [(b: El) => b.fire("pointerup"), () => win.fire("blur"), () => void (front = false)]) {
      const { b } = await page("off", false);
      let go = () => {};
      back.looks = new Promise((r) => (go = r));
      back.can = "hold";
      b.fire("pointerdown");
      await flush();
      leave(b);
      go();
      await pass(1000);
      expect([back.said, back.dictated]).toEqual([[], []]);
      // Held anew meanwhile: the first one is not taken for it.
      front = true;
      b.fire("pointerdown");
      await flush();
      expect(back.said).toEqual(["hold"]);
      back.done(spoken({ text: "" }));
      await flush();
    }
  });

  it("says again and again that it is held, and stops with the person", async () => {
    const { b } = await page("far");
    expect(b.textContent).toBe("Speak (Tether)");
    b.fire("pointerdown");
    await pass(1000);
    const id = back.dictated[0][1];
    expect(back.dictated).toEqual([["start", id], ["held", id], ["held", id], ["held", id]]);
    back.news({ payload: { id, stage: "words", text: "water", done: false } });
    b.fire("pointerup");
    await pass(1000);
    expect(back.dictated.at(-1)).toEqual(["stop", id]);
    back.news({ payload: { id: id - 1, stage: "words", text: "of another one", done: true } });
    expect(put).toEqual([]);
    back.news({ payload: { id, stage: "words", text: "water the beds", done: true } });
    expect(put).toEqual(["water the beds"]);
    await pass(5000);
    expect(put.length).toBe(1);
  });

  it("keeps what it has when the last words never come or Tether turned it off", async () => {
    const { b } = await page("account");
    b.fire("pointerdown");
    await flush();
    const first = back.dictated[0][1];
    back.news({ payload: { id: first, stage: "words", text: "water", done: false } });
    b.fire("pointerup");
    await pass(3100);
    expect(put).toEqual(["water"]);
    b.fire("pointerdown");
    await flush();
    const second = back.dictated.filter(([a]) => a === "start")[1][1];
    expect(second).toBeGreaterThan(first);
    back.news({ payload: { id: second, stage: "failed", text: "", done: true } });
    expect([says.at(-1), b.textContent]).toEqual(["Nothing was understood.", "Speak (Tether)"]);
  });
});
