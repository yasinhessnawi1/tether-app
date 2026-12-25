import { describe, expect, it } from "vitest";
import { asksAccounts, closeOrder, elsewhereText, isBackground, isSubcommand, openPlan, quitQuestion, rowIsAll, runBy, tabSubtitle } from "./launch";

const id = "0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c11";

describe("openPlan", () => {
  it("resumes a session nobody runs with the same id, never a fork", () => {
    const p = openPlan({ sessionId: id, live: null });
    expect(p).toEqual({ kind: "resume", args: ["--resume", id] });
    if (p.kind === "resume") expect(p.args).not.toContain("--fork-session");
  });
  it("starts nothing for a session that is live in another process", () => {
    for (const kind of ["interactive", "", "sdk", "bg", "background"]) {
      const p = openPlan({ sessionId: id, live: { pid: 4242, kind, bridgeSessionId: "session_01X" } });
      expect(p.kind).toBe("elsewhere");
      expect(p).not.toHaveProperty("args");
      if (p.kind === "elsewhere") {
        expect(p.pid).toBe(4242);
        expect(p.bridgeSessionId).toBe("session_01X");
        expect(p.background).toBe(kind === "bg" || kind === "background");
      }
    }
  });
  it("says so when that terminal has no Remote Control", () => {
    const p = openPlan({ sessionId: id, live: { pid: 7, kind: "interactive" } });
    expect(p).toEqual({ kind: "elsewhere", pid: 7, bridgeSessionId: null, background: false });
  });
});

describe("a session that is opened", () => {
  it("is looked for once more where no Tether would refuse a second copy", () => {
    expect(["devvm", "local", "peer:abc"].map(rowIsAll)).toEqual([true, false, false]);
  });
  it("runs when anybody runs it, also under another account", () => {
    const live = { pid: 7 };
    const rows = [{ sessionId: "a", live: null }, { sessionId: "b", live: { pid: 1 } }, { sessionId: "a", live }];
    expect(runBy(rows, { sessionId: "a" })).toBe(live);
    expect(runBy(rows.slice(0, 2), { sessionId: "a" })).toBeNull();
  });
});

describe("asksAccounts", () => {
  it("asks after a sign-in, and after an end that may have been /logout", () => {
    expect(asksAccounts({ login: true, closed: true, code: null })).toBe(true);
    expect(asksAccounts({ login: false, closed: false, code: 0 })).toBe(true);
    expect(asksAccounts({ login: false, closed: false, code: null })).toBe(true);
  });
  it("does not start Claude for every account because a tab was closed or a session broke down", () => {
    expect(asksAccounts({ login: false, closed: true, code: null })).toBe(false);
    expect(asksAccounts({ login: false, closed: false, code: 137 })).toBe(false);
  });
});

describe("elsewhereText", () => {
  it("offers claude.ai only with a Remote Control id, and always explains moving it", () => {
    const on = elsewhereText({ pid: 7, bridgeSessionId: "session_01X", background: false }, "local");
    expect(on).toContain("Open on claude.ai");
    expect(on).toContain("End it there and continue here");
    expect(elsewhereText({ pid: 7, bridgeSessionId: null, background: true }, "local")).not.toContain("End it there");
    expect(on).toContain("/exit");
    expect(on).toContain("new claude.ai link");
    const off = elsewhereText({ pid: 7, bridgeSessionId: null, background: false }, "vm");
    expect(off).toContain("Remote Control is off in that terminal");
    expect(off).toContain("/remote-control");
    expect(off).toContain("on vm");
  });
});

describe("isBackground", () => {
  it("knows the registry's kind and the old alias", () => {
    expect(isBackground({ pid: 1, kind: "bg" })).toBe(true);
    expect(isBackground({ pid: 1, kind: "background" })).toBe(true);
    expect(isBackground({ pid: 1, kind: "interactive" })).toBe(false);
    expect(isBackground(null)).toBe(false);
  });
});

describe("isSubcommand", () => {
  const table: [string[] | undefined, boolean][] = [
    [undefined, false],
    [[], false],
    [["--model", "opus"], false],
    [["--resume", id], false],
    [["auth", "login"], true],
    [["attach", "1a2b3c4d"], true],
  ];
  for (const [args, want] of table) it(JSON.stringify(args ?? null), () => expect(isSubcommand(args)).toBe(want));
});

describe("tabSubtitle", () => {
  it("shows the account, and the folder only when no account is known", () => {
    expect(tabSubtitle("local", "personal", "project")).toBe("personal");
    expect(tabSubtitle("local", undefined, "project")).toBe("project");
    expect(tabSubtitle("vm", "Main", "project")).toBe("vm · Main");
  });
});

describe("closeOrder", () => {
  it("closes only in the focused pane", () => {
    expect(closeOrder("editor")).toEqual(["editor"]);
    expect(closeOrder("shell")).toEqual(["shell"]);
  });
  it("tries Claude, editor, shell when no pane has the focus", () => {
    expect(closeOrder(null)).toEqual(["claude", "editor", "shell"]);
  });
});

describe("quitQuestion", () => {
  it("is null when nothing runs and nothing is unsaved", () => {
    expect(quitQuestion({ claude: 0, shell: 0, dirty: 0 })).toBeNull();
    expect(quitQuestion({ claude: 0, shell: 0, dirty: 0, elsewhere: 1 })?.text).toMatch(/^1 terminal in use from another device is running\./);
    expect(quitQuestion({ claude: 1, shell: 0, dirty: 0, elsewhere: 2 })?.text).toMatch(/^1 Claude session and 2 terminals in use from another device are running\./);
  });
  it("names what runs, and says what each answer does", () => {
    expect(quitQuestion({ claude: 2, shell: 1, dirty: 0 })).toEqual({
      running: true,
      text:
        "2 Claude sessions and 1 shell are running.\n\n" +
        "Keep running: work goes on in the background, and Tether shows them again when you open it.\n" +
        "Stop: work under way is interrupted. Claude sessions can be resumed later.",
    });
    const one = quitQuestion({ claude: 0, shell: 1, dirty: 0 });
    expect(one?.text).toContain("1 shell is running.\n");
    expect(one?.text).toContain("shows it again");
    expect(one?.text).not.toContain("resumed");
  });
  it("names what the persona would lose, and only then asks for it", () => {
    const quit = (answers: boolean, draft: boolean, claude = 0) => quitQuestion({ claude, shell: 0, dirty: 0, persona: { name: "Ada", answers, draft } });
    expect(quit(false, false)).toBeNull();
    expect(quit(false, true)).toEqual({ running: false, text: "What you have written to Ada and not sent will be lost." });
    expect(quit(true, false)?.text).toMatch(/^Ada is not kept running/);
    expect(quit(true, true, 1)).toMatchObject({ running: true, text: expect.stringMatching(/resumed later\.\n\nAda is not kept running.*\nWhat you have written to Ada/) as string });
  });
  it("names unsaved files", () => {
    expect(quitQuestion({ claude: 0, shell: 0, dirty: 1 })).toEqual({ running: false, text: "1 file has unsaved changes that will be lost." });
    expect(quitQuestion({ claude: 1, shell: 0, dirty: 3 })?.text).toMatch(/resumed later\.\n\n3 files have unsaved changes that will be lost\.$/);
  });
});
