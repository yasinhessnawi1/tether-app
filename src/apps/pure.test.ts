import { expect, it } from "vitest";
import { webAddress } from "../remote/pure";
import { APPS, APP_IDS, entryName, entrySite, githubPage, parseApps } from "./pure";

it("every app has an address a tab may open", () => {
  for (const id of APP_IDS) expect(webAddress(APPS[id].url), id).toBe(APPS[id].url);
});
it("Outlook and Teams of one account share a sign-in, two accounts do not", () => {
  expect(entrySite({ app: "outlook", account: "" })).toBe(entrySite({ app: "teams", account: "" }));
  expect(entrySite({ app: "outlook", account: "" })).not.toBe(entrySite({ app: "outlook", account: "School" }));
  expect(entrySite({ app: "gmail", account: "" })).toBeNull();
  expect(entryName({ app: "outlook", account: "School" })).toBe("Outlook School");
});
it.each([
  ["https://github.com/some-org/repo.name.git", "https://github.com/some-org/repo.name"],
  ["https://user@github.com/a/b", "https://github.com/a/b"],
  ["git@github.com:a/b.git", "https://github.com/a/b"],
  ["git@github.com-work:a/b.git", "https://github.com/a/b"],
  ["ssh://git@github.com/a/b", "https://github.com/a/b"],
  ["https://github.com.evil.example/a/b", null],
  ["https://gitlab.com/a/b", null],
  ["https://github.com/a/..", null],
  ["/some/folder", null],
])("the GitHub page of %s", (url, want) => {
  expect(githubPage(`[core]\n\tbare = false\n[remote "origin"]\n\turl = ${url}\n\tfetch = x\n`)).toBe(want);
  expect(githubPage(`[remote "other"]\n\turl = ${url}\n`)).toBeNull();
});
it("reads what it wrote; an empty list stays empty", () => {
  const some = [{ app: "teams", account: "School" }];
  expect(parseApps(JSON.stringify(some))).toEqual(some);
  expect(parseApps("[]")).toEqual([]);
  expect(parseApps(JSON.stringify([...some, ...some, null, { app: "x", account: "" }, { app: "teams" }]))).toEqual(some);
  for (const bad of [null, "{}", "nonsense"]) expect(parseApps(bad)).toHaveLength(APP_IDS.length);
});
