import { describe, expect, it } from "vitest";
import type { BridgeEntry, SessionInfo } from "../api";
import { remoteSessions, keepsUrl, keptPage, namedTitle, pageFor, pageTitle, webAddress, 
  PLACES,
  awayHost,
  accountKey,
  bridgeSuffix,
  claudeCodeUrl,
  findBridge,
  notFoundText,
  sameBridge,
  sessionIdFromUrl,
  signInState,
  teleportArgs,
  viewAccountFor,
} from "./pure";

describe("sessionIdFromUrl", () => {
  const table: [string | null, string | null][] = [
    ["https://claude.ai/code/session_01TestAbCdEfGhJkMnPqRsTu", "session_01TestAbCdEfGhJkMnPqRsTu"],
    ["https://claude.ai/code/session_01TestAbCdEfGhJkMnPqRsTu/", "session_01TestAbCdEfGhJkMnPqRsTu"],
    ["https://claude.ai/code/session_01G2?from=cli&m=0", "session_01G2"],
    ["https://claude.ai/code/session_01G2#bottom", "session_01G2"],
    ["https://claude.ai/code/session_01G2/files/x.ts", "session_01G2"],
    // no assumption about the id's shape
    ["https://claude.ai/code/cse_ABC", "cse_ABC"],
    ["https://claude.ai/code/0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c11", "0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c11"],
    ["https://claude.ai/code/x", "x"],
    ["https://CLAUDE.AI./Code/session_9", "session_9"],
    ["https://www.claude.ai/code/session_9", "session_9"],
    ["https://claude.ai/code/session%5F9", "session_9"],
    // not a session
    ["https://claude.ai/code", null],
    ["https://claude.ai/code/", null],
    ["https://claude.ai/code/new", null],
    ["https://claude.ai/code/settings", null],
    ["https://claude.ai/new", null],
    ["https://claude.ai/chat/0b0f6c1e-7a52-4d0e-9a51-3f0a8f0e1c11", null],
    ["https://claude.ai/login?returnTo=/code/session_9", null],
    // not claude.ai
    ["https://claude.ai.evil.example/code/session_9", null],
    ["https://evilclaude.ai/code/session_9", null],
    ["http://claude.ai/code/session_9", null],
    ["about:blank", null],
    ["not a url", null],
    ["", null],
    [null, null],
    // not a plain token
    ["https://claude.ai/code/a%20b", null],
    ["https://claude.ai/code/-rf", null],
    ["https://claude.ai/code/%E0%A4%A", null],
    ["https://claude.ai/code/" + "a".repeat(129), null],
  ];
  for (const [url, want] of table) it(String(url), () => expect(sessionIdFromUrl(url)).toBe(want));
});

it("an account's menu leads to claude.ai alone, and to no session", () => {
  for (const { url } of PLACES) {
    expect(new URL(url).origin).toBe("https://claude.ai");
    expect(sessionIdFromUrl(url)).toBeNull();
  }
  expect(new Set(PLACES.map((p) => p.url)).size).toBe(PLACES.length);
});

describe("bridge ids", () => {
  it("compares the registry's, the URL's and the transcript's form of one session", () => {
    expect(bridgeSuffix("session_01G2")).toBe("01G2");
    expect(bridgeSuffix("cse_01G2")).toBe("01G2");
    expect(bridgeSuffix("01G2")).toBe("01G2");
    expect(sameBridge("session_01G2", "cse_01G2")).toBe(true);
    expect(sameBridge("session_01G2", "session_01G3")).toBe(false);
    expect(sameBridge(null, "x")).toBe(false);
  });
  it("links a transcript's id under its session name", () => {
    expect(claudeCodeUrl("session_01G2")).toBe("https://claude.ai/code/session_01G2");
    expect(claudeCodeUrl("cse_01G2")).toBe("https://claude.ai/code/session_01G2");
  });
  it("keys an account's view by machine and config dir", () => {
    expect(accountKey("local", "/u/.claude")).toBe("local:/u/.claude");
  });
});

describe("findBridge", () => {
  const e = (over: Partial<BridgeEntry>): BridgeEntry => ({
    bridgeSessionId: "session_01A",
    machine: "local",
    profileName: "Main",
    configDir: "/u/.claude",
    envConfigDir: null,
    sessionId: "s",
    cwd: "/w",
    pid: null,
    live: false,
    source: "registry",
    updatedAt: 0,
    ...over,
  });
  it("prefers a live host, then the registry, then the newest", () => {
    const stale = e({ machine: "local", live: true, updatedAt: 1, pid: 1 });
    const fresh = e({ machine: "vm", live: true, updatedAt: 5, pid: 2 });
    const tr = e({ bridgeSessionId: "cse_01A", source: "transcript", updatedAt: 9 });
    expect(findBridge([tr, stale, fresh], "session_01A")).toBe(fresh);
    expect(findBridge([tr], "session_01A")).toBe(tr);
    expect(findBridge([tr, stale], "session_01B")).toBeNull();
    expect(findBridge([tr], null)).toBeNull();
  });
});

describe("signInState", () => {
  it.each([
    ["https://claude.ai/code", "in"],
    ["https://claude.ai/code/session_9", "in"],
    ["https://claude.ai/login?returnTo=%2Fcode", "out"],
    ["https://claude.ai/magic-link", "out"],
    ["https://accounts.google.com/o/oauth2/v2/auth", "out"],
    ["https://appleid.apple.com/auth/authorize", "out"],
    ["https://claude.ai/new", "unknown"],
    ["https://claude.ai/codex", "unknown"],
    ["about:blank", "unknown"],
    ["https://evilgoogle.com/", "unknown"],
    [null, "unknown"],
  ] as const)("%j -> %s", (url, want) => {
    expect(signInState(url)).toBe(want);
  });
});

describe("viewAccountFor", () => {
  const a = { configDir: "/u/a", email: "a@example.com" };
  const b = { configDir: "/u/b", email: "B@example.com" };
  it("takes a local session's own account", () => {
    expect(viewAccountFor({ machine: "local", configDir: "/u/b" }, [a, b], [a, b])).toBe(b);
    expect(viewAccountFor({ machine: "local", configDir: "/u/c" }, [a, b], [a, b])).toBeNull();
  });
  it("matches another machine's account by email only", () => {
    const there = [{ configDir: "/home/r/.claude", email: "b@example.com" }, { configDir: "/home/r/x", email: null }];
    expect(viewAccountFor({ machine: "vm", configDir: "/home/r/.claude" }, [a, b], there)).toBe(b);
    expect(viewAccountFor({ machine: "vm", configDir: "/home/r/x" }, [{ configDir: "/u/z", email: null }], there)).toBeNull();
    expect(viewAccountFor({ machine: "vm", configDir: "/u/a" }, [a], [])).toBeNull();
  });
});

describe("a session on no known machine", () => {
  it("says so and names the machines that did not answer", () => {
    expect(notFoundText([])).toContain("not connected");
    expect(notFoundText([])).not.toContain("Could not be asked");
    expect(notFoundText(["vm"])).toContain("Could not be asked: vm.");
  });
  it("teleports with the id from the URL", () => {
    expect(teleportArgs("session_01X")).toEqual(["--teleport", "session_01X"]);
  });
});

describe("awayHost", () => {
  it("is null on claude.ai, Anthropic and the sign-in providers", () => {
    for (const u of [
      "https://claude.ai/code",
      "https://claude.ai/login",
      "https://www.anthropic.com/legal",
      "https://x1.claudeusercontent.com/a",
      "https://accounts.google.com/o/oauth2",
      "https://appleid.apple.com/auth",
      null,
      "",
      "about:blank",
      "not a url",
    ])
      expect(awayHost(u)).toBeNull();
  });
  it("names any other host", () => {
    expect(awayHost("https://login.example-sso.com/saml?x=1")).toBe("login.example-sso.com");
    expect(awayHost("https://claude.ai.evil.example/")).toBe("claude.ai.evil.example");
    expect(awayHost("http://example.com/")).toBe("example.com");
  });
});

it("page tabs: titles, what is kept, and which open page answers a request", () => {
  expect(pageTitle("My session | Claude")).toBe("My session");
  expect(pageTitle("Claude")).toBe("Claude");
  expect(pageTitle(" \n")).toBe("Claude");
  expect(keepsUrl("https://claude.ai/artifact/abc")).toBe(true);
  expect(keepsUrl("https://claude.ai/login?x=1")).toBe(false);
  expect(keepsUrl("https://accounts.google.com/x")).toBe(false);
  const a = { configDir: "/a", url: "https://claude.ai/code" };
  const a2 = { configDir: "/a", url: "https://claude.ai/artifact/x?y=1" };
  const b = { configDir: "/b", url: "https://claude.ai/artifact/z" };
  expect(pageFor([a, a2, b], { configDir: "/a" })).toBe(a2);
  expect(pageFor([a, a2, b], { configDir: "/a", url: "https://claude.ai/artifact/x/" })).toBe(a2);
  expect(pageFor([a, a2, b], { configDir: "/a", url: "https://claude.ai/artifact/z" })).toBeNull();
  expect(pageFor([a, a2, b], { configDir: "/b", fresh: true })).toBeNull();
});

describe("web pages of a project", () => {
  it.each([
    ["example.com", "https://example.com/"],
    [" https://example.com:8443/x?y=1 ", "https://example.com:8443/x?y=1"],
    ["localhost:5173", "http://localhost:5173/"],
    ["http://127.0.0.1:3000/a", "http://127.0.0.1:3000/a"],
    ["app.localhost:3000", "http://app.localhost:3000/"],
    [":3000", "http://localhost:3000/"],
    ["3000/admin", "http://localhost:3000/admin"],
    ["http://example.com/", null],
    ["http://localhost.example.com/", null],
    ["https://user:pw@example.com/", null],
    ["file:///etc/passwd", null],
    ["javascript:alert(1)", null],
    ["two words", null],
    ["", null],
  ])("address %s", (typed, want) => expect(webAddress(typed)).toBe(want));

  it("keeps the button's address, and never a query of another page", () => {
    const p = { url: "https://example.com/cb?code=1#t", site: "project:x" };
    expect(keptPage(p)?.url).toBe("https://example.com/cb");
    expect(keptPage({ ...p, home: "https://example.com/start?a=1" })?.url).toBe("https://example.com/start?a=1");
    expect(keptPage({ ...p, url: "about:blank" })).toBeNull();
    expect(keptPage({ url: "https://example.com/" })).toBeNull();
  });

  it("a button's tab shows its name and the page's own count", () => {
    expect(namedTitle("Teams", "(3) Chat | Someone")).toBe("(3) Teams");
    expect(namedTitle("Teams", "(99+) Chat")).toBe("(99+) Teams");
    expect(namedTitle("Outlook", "Mail (3)")).toBe("Outlook");
    expect(namedTitle("Outlook", "(new) Mail")).toBe("Outlook");
  });

  it("a button finds its own tab, and never an account's or another project's", () => {
    const home = "https://example.com/";
    const mine = { configDir: "", site: "project:x", home, url: "https://example.com/deep" };
    const claude = { configDir: "", url: "https://claude.ai/code" };
    expect(pageFor([claude, mine], { configDir: "", site: "project:x", url: home })).toBe(mine);
    expect(pageFor([mine], { configDir: "", site: "project:y", url: home })).toBeNull();
    expect(pageFor([mine], { configDir: "" })).toBeNull();
  });
});

describe("remoteSessions", () => {
  it("lists what runs with Remote Control on, and of a session that was taken over the one that has it now", () => {
    const s = (sessionId: string, updatedAt: number, bridgeSessionId: string | null, live = true) => ({ sessionId, updatedAt, bridgeSessionId: "cse_old", live: live ? { bridgeSessionId } : null }) as SessionInfo;
    const all = [s("a", 1, "session_1"), s("b", 5, "session_1"), s("off", 9, null), s("ended", 9, null, false), s("c", 2, "session_2")];
    expect(remoteSessions(all).map((x) => [x.session.sessionId, x.bridge])).toEqual([["b", "session_1"], ["c", "session_2"]]);
  });
});
