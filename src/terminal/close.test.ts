import { beforeEach, expect, it, vi } from "vitest";

const calls = vi.hoisted(() => [] as string[]);
vi.mock("../api", () => ({
  api: {
    ptyKill: async (id: string) => void calls.push("kill " + id),
    ptyLetGo: async (id: string) => void calls.push("let go " + id),
  },
}));
vi.mock("@xterm/xterm", () => ({ Terminal: class {} }));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: class {} }));
vi.mock("@xterm/addon-search", () => ({ SearchAddon: class {} }));
vi.mock("@xterm/addon-unicode11", () => ({ Unicode11Addon: class {} }));
vi.mock("@xterm/addon-web-links", () => ({ WebLinksAddon: class {} }));

import { TermTabs } from "./tabs";
import { TermView } from "./term";
import { UNSEEN } from "./util";

/** One tab, without a page to stand in. */
function strip(ids: { id: string | null; takenId: string | null }) {
  const el = () => ({ remove() {}, style: {} });
  const view = Object.assign(Object.create(TermView.prototype), { gen: 0, resizeTimer: null, term: { dispose() {} }, ...ids });
  const tab = { key: "k", view, titleTimer: null, tabEl: el(), paneEl: el(), spec: {}, meta: {} };
  return Object.assign(Object.create(TermTabs.prototype), { tabs: [tab], doing: new Map(), ctx: { emit() {} }, opts: {}, active: null, fixed: [], fixedOn: null, empty: el(), line: { classList: { toggle() {} } } }) as TermTabs;
}

beforeEach(() => void (calls.length = 0));

it("ending a session ends it, also while another device shows it", async () => {
  strip({ id: "pty-1", takenId: null }).closeKey("k");
  strip({ id: null, takenId: "pty-2" }).closeKey("k");
  strip({ id: null, takenId: "far-3" }).closeKey("k");
  expect(calls).toEqual(["kill pty-1", "kill pty-2", "kill far-3"]);
});

it("closing the tab of a terminal that another device shows leaves it to that one", async () => {
  const s = strip({ id: null, takenId: "pty-2" });
  (s as unknown as { active: unknown }).active = (s as unknown as { tabs: unknown[] }).tabs[0];
  expect(await s.requestCloseActive()).toBe(true);
  expect(calls).toEqual(["let go pty-2"]);
});

it("a session that moves to another account ends also on the device that shows it, once the person agrees", async () => {
  const asked: string[] = [];
  const move = (yes: boolean) => {
    const s = strip({ id: null, takenId: "far-3" });
    const ctx = { emit() {}, confirm: async (text: string) => (asked.push(text), yes) };
    const tab = (s as unknown as { tabs: object[] }).tabs[0];
    Object.assign(s, { active: tab, asking: new Set(), activate() {}, ctx, opts: { confirmText: "Close this tab?" } });
    Object.assign((tab as { view: object }).view, { focus() {} });
    expect(s.about("k")?.taken).toBe(true);
    return s.requestCloseActive(true);
  };
  expect(await move(false)).toBe(false);
  expect(calls).toEqual([]);
  expect(await move(true)).toBe(true);
  expect(calls).toEqual(["kill far-3"]);
  expect(asked[1]).toMatch(/^Another device shows this terminal now\.\n\nClose this tab\?/);
});

it("an end nobody saw is told apart from a code", () => {
  const ends: unknown[] = [];
  const texts: string[] = [];
  const view = Object.assign(Object.create(TermView.prototype), {
    term: { write: (t: string) => void texts.push(t) },
    hooks: { onExit: (code: number | null, unseen: boolean) => void ends.push([code, unseen]) },
  }) as { onExit(code: number | null): void };
  for (const code of [UNSEEN, null, 1]) view.onExit(code);
  expect(ends).toEqual([[null, true], [null, false], [1, false]]);
  expect(texts[0]).toContain("[process exited -");
});
