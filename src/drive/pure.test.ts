import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { byName, doSteps, findSessions, HEARD_MS, LATE, left, onShow, plain, sessionLine, tierOf, waitText } from "./pure";

const s = (sessionId: string, title: string) => ({ sessionId, title, profileName: "Work", cwd: "/h/me/shop", machine: "local", updatedAt: 1, live: null });

describe("what a session may use", () => {
  it("asks each time for what nobody marked", () => {
    expect(tierOf(undefined)).toBe("each");
    expect(tierOf("freee")).toBe("each");
    expect([tierOf("free"), tierOf("ask"), tierOf("never")]).toEqual(["free", "ask", "never"]);
  });

  it("knows when something private can be seen", () => {
    const box = { shown: true, width: 300, height: 200 };
    expect(onShow([])).toBe(false);
    expect(onShow([{ ...box, shown: false }, { ...box, width: 0 }, { ...box, height: 0 }])).toBe(false);
    expect(onShow([{ ...box, shown: false }, box])).toBe(true);
  });

  it("never reads a code that lets somebody in", () => {
    for (const [file, code] of [["src/devices/pair.ts", "dev-code"], ["src/devices/phone.ts", "phone-code ses-mono"]]) expect(readFileSync(file, "utf8")).toContain(`{ class: "${code}", "data-private": "" }`);
  });

  it("never presses in a card that stops a session", () => {
    const shelf = readFileSync("src/shelf/index.ts", "utf8");
    expect(shelf).toContain('card.dataset.agent = "never"');
    expect(shelf.match(/stopCard\(a\)/g)).toEqual(["stopCard(a)"]);
    expect(shelf).toContain("own(stopCard(a))");
  });

  it("never switches pages on, never restarts for them, and neither reads nor presses in one", () => {
    const setting = readFileSync("src/talk/setting.ts", "utf8");
    expect(setting.match(/openModal\(\{[^\n]*/g)).toEqual([expect.stringContaining('agent: "never"')]);
    expect(setting.match(/api\.talkSwitch\(/g)).toHaveLength(2);
    const page = readFileSync("src/talk/page.ts", "utf8");
    expect(page).toContain('{ class: "tk-blocks", "data-agent": "never", hidden: true }');
    expect(page).toContain("if (e.isTrusted) void this.restart(go);");
    expect(page.match(/this\.restart\(/g)).toHaveLength(1);
    // What opens over the box counts only a press of the person's own.
    const panels = readFileSync("src/talk/panels.ts", "utf8");
    expect(panels).toContain('{ class: "tk-sheet", role: "dialog", tabIndex: -1, "data-agent": "never", hidden: true }');
    expect(panels.match(/addEventListener\("click"[^\n]*/g)!.filter((l) => !l.includes("e.isTrusted")), "only the one that closes it").toEqual(['addEventListener("click", () => this.shut());']);
    expect(panels.match(/addEventListener\("change"[^\n]*/g)!.every((l) => l.includes("e.isTrusted"))).toBe(true);
    const work = readFileSync("src/talk/work.ts", "utf8");
    expect(work).toContain('"aria-label": "Work", "data-agent": "never", hidden: true }');
    expect(work.match(/addEventListener\("click"[^\n]*/g)!.every((l) => l.includes("e.isTrusted"))).toBe(true);
    expect(work.match(/act: "(stop|tell)"/g)).toHaveLength(2);
    // The page and the button to it lie in the pane of a terminal, which is closed to them.
    expect(readFileSync("src/drive/screen.ts", "utf8")).toMatch(/const CLOSED = .*\.term-body/);
    expect(readFileSync("src/terminal/tabs.ts", "utf8")).toContain('this.body = h("div", { class: "term-body" }');
  });

  it("tells of what waits only the number and the asker's own question", () => {
    expect(waitText(1, null)).toBe("1 session needs the person.");
    expect(waitText(3, "May I push?")).toBe("3 sessions need the person. You ask: May I push?");
    // The queue itself is closed: neither read nor pressed.
    expect(readFileSync("src/drive/screen.ts", "utf8")).toMatch(/const CLOSED = PRIVATE \+ ", " \+ QUEUE/);
    expect(readFileSync("src/waits/index.ts", "utf8")).toContain('"aria-label": "Needs you", "data-agent": "never"');
  });

  it("reads no card in the tab Questions", () => {
    const screen = readFileSync("src/drive/screen.ts", "utf8");
    expect(screen).toMatch(/const CLOSED = .* CARDS \+/);
    expect(screen).toContain('const CARDS = ".shf-list";');
    expect(readFileSync("src/shelf/index.ts", "utf8")).toContain('const list = h("div", { class: "shf-list", "data-agent": "never" });');
  });

  it("leaves the steps after that", async () => {
    let now = 1000;
    const did: unknown[] = [];
    const run = async (s: unknown) => {
      did.push(s);
      if (s === "bad") throw new Error("no");
      now += s === "slow" ? HEARD_MS : 1;
      return "did " + s;
    };
    const all = (...steps: string[]) => doSteps(steps, 1000, () => now, run, String);
    expect(await all("a", "b")).toEqual({ out: ["1. did a", "2. did b"], wrong: false });
    expect(await all("a", "bad", "c")).toEqual({ out: ["1. did a", "2. Error: no The step after this was not done."], wrong: true });
    did.length = 0;
    expect(await all("slow", "x", "y", "z")).toEqual({ out: ["1. did slow", "2. " + LATE + " The 2 steps after this were not done."], wrong: true });
    expect(did).toEqual(["slow"]);
    // It waited too long behind the steps of another session.
    expect(await all("x")).toEqual({ out: [LATE], wrong: true });
    expect(did).toEqual(["slow"]);
  });

  it("does nothing once the session has heard that time is up", () => {
    expect(left(1000, 1000)).toBe(HEARD_MS);
    expect(left(1000, 1000 + HEARD_MS - 1)).toBe(1);
    expect(left(1000, 1000 + HEARD_MS)).toBe(0);
    const waits = /DONE_WITHIN: Duration = Duration::from_secs\((\d+)\)/.exec(readFileSync("src-tauri/src/drive.rs", "utf8"));
    expect(Number(waits![1]) * 1000 - HEARD_MS).toBeGreaterThanOrEqual(5000);
  });

  it("asks before a closed session is started", () => {
    expect(readFileSync("src/sessions/index.ts", "utf8")).toContain('ctx.showPage(s), { agent: s.live ? undefined : "each" }');
    expect(readFileSync("src/sessions/index.ts", "utf8")).toContain('"data-agent": s.live ? "free" : "each"');
  });

  it("lets no key through with a text", () => {
    expect(plain("a\tb\r\nc\rd\u001b[201~\u0003\u009b1~e")).toBe("a\tb\nc\nd[201~1~e");
  });

  it("finds things by name, the closest first", () => {
    const all = ["Move", "Move to Server...", "Fix login · shop · 3m", "Fix login page · web"].map((name) => ({ name }));
    expect(byName(all, "move")).toEqual([all[0]]);
    expect(byName(all, "move to")).toEqual([all[1]]);
    expect(byName(all, "Fix  login")).toEqual([all[2]]);
    expect(byName(all, "fix")).toHaveLength(2);
    expect(byName(all, " ")).toEqual([]);
    expect(byName(all, "nothing")).toEqual([]);
  });

  it("finds sessions by id or title", () => {
    const all = [s("abcdef12-1", "Fix login"), s("abcdef99-2", "abcdef12 is a colour"), s("00000000-3", "Fix login page")];
    expect(findSessions(all, "abcdef12")).toEqual([all[0]]);
    expect(findSessions(all, "fix login")).toEqual([all[0]]);
    expect(findSessions(all, "login page")).toEqual([all[2]]);
    expect(findSessions(all, "")).toEqual([]);
    expect(sessionLine(all[0], "This Mac", "/h/me")).toBe('abcdef12  "Fix login"  Work  This Mac  ~/shop  closed');
  });
});
