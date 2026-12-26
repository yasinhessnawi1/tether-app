import { expect, it } from "vitest";
import { githubPlace, isNews, pageLabel, programLabel } from "./label";

it.each([
  ["https://github.com/", "", ""],
  ["https://github.com/acme", "acme", ""],
  ["https://github.com/acme/billing", "acme/billing", ""],
  ["https://github.com/acme/billing/pull/12/files", "acme/billing", "#12"],
  ["https://github.com/acme/billing/pulls?q=is%3Aopen", "acme/billing", "Pull requests"],
  ["https://github.com/acme/billing/actions/runs/123", "acme/billing", "Actions"],
  ["https://github.com/acme/billing/blob/main/src/a%20b.ts#L3", "acme/billing", "a b.ts"],
  ["https://github.com/acme/billing/tree/dev", "acme/billing", "dev"],
  ["https://github.com/acme/billing/commit/0123456789abcdef", "acme/billing", "0123456"],
  ["https://github.com/orgs/acme/repositories", "acme", "Repositories"],
  ["https://github.com/notifications", "", "Notifications"],
  ["https://github.com/pulls", "", "Pull requests"],
])("%s", (url, title, part) => expect(githubPlace(url)).toEqual({ title, part }));

it("only GitHub itself is read that way", () => {
  for (const url of ["https://github.com.evil.example/a/b", "https://gist.github.com/a/b", "http://github.com/a/b", "nonsense", "https://github.com/%E0%A4%A"]) expect(githubPlace(url), url).toBeNull();
});

it("a GitHub tab says repository, place and account, and follows both", () => {
  const p = { title: "whatever GitHub calls it", name: "GitHub School", home: "https://github.com/" };
  expect(pageLabel({ ...p, url: "https://github.com/acme/billing/issues/7" })).toEqual({ title: "acme/billing", sub: "#7 · School", badge: "" });
  expect(pageLabel({ ...p, name: "GitHub", url: "https://github.com/" })).toEqual({ title: "GitHub", sub: "", badge: "" });
});

it("a count in front of a page's title goes on the tab", () => {
  const p = { url: "https://teams.microsoft.com/v2/", name: "Teams", home: "x" };
  expect(pageLabel({ ...p, title: "(3) Teams" })).toEqual({ title: "Teams", sub: "", badge: "3" });
  expect(pageLabel({ ...p, title: "(0) Teams" }).badge).toBe("");
  expect(pageLabel({ url: "https://claude.ai/code", title: "My session", name: "Personal" })).toEqual({ title: "My session", sub: "Personal", badge: "" });
  expect([isNews("", "1"), isNews("3", "2"), isNews("3", "3"), isNews("9", "10"), isNews("99+", "")]).toEqual([true, false, false, true, false]);
});

it("a question takes the place of the account until it is answered", () => {
  expect(programLabel("Fix tests", "Personal", { state: "blocked", msg: "Run npm test?" })).toEqual({ title: "Fix tests", sub: "Run npm test?", badge: "Asks you" });
  expect(programLabel("Fix tests", "Personal", { state: "blocked", msg: "" }).sub).toBe("Personal");
  expect(programLabel("Fix tests", "Personal", { state: "working", msg: "Reading" })).toEqual({ title: "Fix tests", sub: "Personal", badge: "" });
  expect(programLabel("Fix tests", "Personal", null, true)).toEqual({ title: "Fix tests", sub: "ended · Personal", badge: "" });
  expect(programLabel("zsh", undefined, null, true).sub).toBe("ended");
});
