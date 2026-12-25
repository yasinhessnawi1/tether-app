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

/** One tab, without a page to stand in. */
function strip(ids: { id: string | null; takenId: string | null }) {
  const el = () => ({ remove() {}, style: {} });
  const view = Object.assign(Object.create(TermView.prototype), { gen: 0, resizeTimer: null, term: { dispose() {} }, ...ids });
  const tab = { key: "k", view, titleTimer: null, tabEl: el(), paneEl: el(), spec: {} };
  return Object.assign(Object.create(TermTabs.prototype), { tabs: [tab], opts: {}, active: null, fixedOn: false, empty: el(), waiting: el() }) as TermTabs;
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
