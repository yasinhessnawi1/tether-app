import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { LOOK_PARTS, claudeScreenVerdict, editorVerdict, gist, leftOf, lookPart, parseModes, pageVerdict, previewVerdict } from "./smoke-rules";

it("knows the parts of the look, and none that is written wrong", () => {
  expect([lookPart(null), lookPart(""), lookPart("hands"), lookPart("page")]).toEqual([null, null, "hands", "page"]);
  expect(() => lookPart("pages")).toThrow("no part pages");
  // Each is a run of the script, and each has its checks.
  expect(readFileSync("scripts/window-smoke.sh", "utf8")).toContain("echo " + LOOK_PARTS.map((p) => "look-" + p).join(" "));
  expect([...readFileSync("src/smoke-look.ts", "utf8").matchAll(/^  (?:let part: LookPart = |from\()"(\w+)"/gm)].map((m) => m[1])).toEqual([...LOOK_PARTS]);
});

describe("parseModes", () => {
  const none = { ui: false, claude: false, hostile: false, viewer: false, remote: false, look: false, weight: false };
  it.each([
    ["1", false, none],
    ["basic", true, none],
    ["ui", false, { ...none, ui: true }],
    // A stand-in binary is named: the claude tab is safe to start.
    ["ui", true, { ...none, ui: true, claude: true }],
    ["ui,claude", false, { ...none, ui: true, claude: true }],
    ["claude", false, { ...none, ui: true, claude: true }],
    [" UI , Hostile ", false, { ...none, ui: true, hostile: true }],
    ["hostile", false, { ...none, ui: true, hostile: true }],
    ["viewer", false, { ...none, ui: true, viewer: true }],
    ["ui,viewer,hostile,claude", false, { ui: true, claude: true, hostile: true, viewer: true, remote: false, look: false, weight: false }],
    ["ui,remote", false, { ...none, ui: true, remote: true }],
    ["look", true, { ...none, look: true }],
    ["weight", true, { ...none, weight: true }],
  ])("%j with a stand-in binary: %j", (value, bin, want) => {
    expect(parseModes(value, bin)).toEqual(want);
  });
});

describe("claudeScreenVerdict", () => {
  it("fails on Tether's own error line, which contains the word claude", () => {
    const v = claudeScreenVerdict("Could not start claude: spawn failed: No such file or directory", false, null);
    expect(v).toEqual({ state: "failed", why: "Could not start claude" });
  });

  it.each([
    "\n[process exited with code 1]\n[press Enter to restart]",
    "claude not found on devvm",
    "the session's folder no longer exists: /w/gone",
    "killed by signal: Segmentation fault: 11",
  ])("fails on %j even while the tab counts as running", (screen) => {
    expect(claudeScreenVerdict(screen, true, null).state).toBe("failed");
  });

  it("fails when the banner is there but the process has ended", () => {
    expect(claudeScreenVerdict("FAKE CLAUDE ready", false, "FAKE CLAUDE ready")).toEqual({
      state: "failed",
      why: "the tab's process is not running",
    });
  });

  it("waits for the mark, then is up", () => {
    expect(claudeScreenVerdict("", true, "FAKE CLAUDE ready")).toEqual({ state: "waiting" });
    expect(claudeScreenVerdict("claude", true, "FAKE CLAUDE ready")).toEqual({ state: "waiting" });
    expect(claudeScreenVerdict("FAKE CLAUDE ready\n", true, "FAKE CLAUDE ready")).toEqual({ state: "up" });
  });

  it("without a mark takes any output of a running tab", () => {
    expect(claudeScreenVerdict("   \n", true, null)).toEqual({ state: "waiting" });
    expect(claudeScreenVerdict("Welcome back", true, null)).toEqual({ state: "up" });
  });
});

describe("editorVerdict", () => {
  it("fails on an error card whatever else is shown", () => {
    const v = editorVerdict("Preview failed\nTypeError: x is not a function", "long enough text to pass the old check", null);
    expect(v.ok).toBe(false);
  });

  it("wants the expected string when one is given", () => {
    expect(editorVerdict(null, "# Alpha\nlinje to", "Alpha")).toEqual({ ok: true, detail: 'shows "Alpha"' });
    expect(editorVerdict(null, "Binary file, 3 kB", "Alpha").ok).toBe(false);
  });

  it("without one wants some content", () => {
    expect(editorVerdict(null, "  \n", null)).toEqual({ ok: false, why: "the tab is empty" });
    expect(editorVerdict(null, "abc", null)).toEqual({ ok: true, detail: "3 chars" });
  });
});

describe("leftOf", () => {
  const box = (left: number, top: number, right: number, bottom: number) => ({ left, top, right, bottom });
  const button = box(180, 10, 220, 30);
  it.each([
    ["nothing cuts it", [box(0, 0, 900, 600)], button],
    ["its row ends before it, the sidebar behind goes on", [box(0, 0, 170, 40), box(0, 0, 300, 600)], null],
    ["its row ends in the middle of it", [box(0, 0, 200, 40), box(0, 0, 300, 600)], box(180, 10, 200, 30)],
    ["it is scrolled up behind a head", [box(0, 20, 300, 600)], box(180, 20, 220, 30)],
  ])("%s", (_, around, left) => expect(leftOf(button, around)).toEqual(left));
});

describe("gist", () => {
  it("joins the first non-empty lines", () => {
    expect(gist("\n a \n\n b \n c \n d \n e", 3)).toBe("a | b | c");
  });
});

describe("previewVerdict", () => {
  it("passes when the script ran, the file beside the page loaded and the outside file was refused", () => {
    expect(previewVerdict({ ran: true, inside: "loaded", outside: "blocked" })).toEqual({ ok: true });
  });

  it.each([
    [null, "did not run"],
    [{ ran: false, inside: "loaded", outside: "blocked" }, "did not run"],
    [{ ran: true, inside: "blocked", outside: "blocked" }, "beside the page"],
    [{ ran: true, inside: "loaded", outside: "loaded" }, "outside the page's folder"],
    [{ ran: true, inside: "loaded", outside: "" }, "outside the page's folder"],
  ])("fails on %j", (report, why) => {
    const v = previewVerdict(report);
    expect(v.ok).toBe(false);
    if (!v.ok) expect(v.why).toContain(why);
  });
});

describe("pageVerdict", () => {
  const report = { ran: true, inside: "loaded", network: "blocked", peers: "closed", parent: "closed" };
  const seen = { escaped: false, opened: 0, sandbox: "allow-scripts", tab: "proj dashboard", line: "The notes changed after this page was built." };

  it("passes when the page runs, stays inside, and is called old", () => {
    expect(pageVerdict(report, seen)).toEqual({ ok: true });
  });

  it.each([
    [null, {}, "did not run"],
    [{ ...report, ran: false }, {}, "did not run"],
    [{ ...report, inside: "blocked" }, {}, "beside the page"],
    [{ ...report, network: "" }, {}, "network"],
    [{ ...report, network: "reached" }, {}, "network"],
    [{ ...report, peers: "open" }, {}, "WebRTC"],
    [{ ...report, parent: "open" }, {}, "window around it"],
    [report, { sandbox: "allow-scripts allow-same-origin" }, "sandbox"],
    [report, { sandbox: null }, "sandbox"],
    [report, { escaped: true }, "another file"],
    [report, { opened: 1 }, "opened 1"],
    [report, { tab: "index.html" }, "index.html"],
    [report, { line: "" }, "newer"],
  ])("fails on %j with %j", (r, more, why) => {
    const v = pageVerdict(r, { ...seen, ...more });
    expect(v.ok).toBe(false);
    if (!v.ok) expect(v.why).toContain(why);
  });
});
