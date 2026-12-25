import { beforeEach, expect, test, vi } from "vitest";
import type { ViewerHost } from "./types";

const opened: unknown[] = [];
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: async (url: string) => void opened.push(url) }));
vi.mock("../api", () => ({ api: {} }));

const { installLinks } = await import("./markdown");

/** Clicks a link with these attributes, and says whether the web view was kept from following it. */
function click(attrs: Record<string, string>): boolean {
  let run = (_: unknown): void => {};
  const container = { addEventListener: (_: string, f: typeof run) => (run = f), contains: () => true, querySelectorAll: () => [] };
  installLinks(container as unknown as HTMLElement, { machine: "local", path: "/p/flow.mmd", ctx: { openFile: (_: string, path: string) => opened.push(path) } } as unknown as ViewerHost);
  let kept = false;
  run({ target: { closest: () => ({ getAttribute: (n: string) => attrs[n] ?? null }) }, preventDefault: () => (kept = true) });
  return kept;
}

beforeEach(() => void (opened.length = 0));

test("a link in a document and in a diagram opens a tab or the browser, never this window", () => {
  expect(click({ href: "docs/setup.md" })).toBe(true);
  expect(click({ "xlink:href": "docs/setup.md" })).toBe(true);
  expect(click({ "xlink:href": "https://example.com/" })).toBe(true);
  expect(click({ href: "/%5Cserver/x.md" })).toBe(true);
  expect(opened).toEqual(["/p/docs/setup.md", "/p/docs/setup.md", "https://example.com/"]);
});
