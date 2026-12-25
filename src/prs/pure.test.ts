import { expect, it } from "vitest";
import { NO_FILTER, canMerge, checksWords, counted, isReady, obstacle, parseRepos, parseUnfinished, repoName, shown, unfinishedWords, withRepo, withoutRepo, type Pr } from "./pure";

const pr = (o: Partial<Pr>): Pr => ({
  id: "1", repo: "Org/shop", number: 1, title: "Add a cart", url: "https://github.com/Org/shop/pull/1", author: "ann", branch: "cart", base: "main", head: "a".repeat(40),
  draft: false, created: "", updated: "", added: 1, removed: 0, comments: 0, state: "CLEAN", checks: "SUCCESS", review: "", asked: [], method: "MERGE", account: "me", ...o,
});

it("only what GitHub calls mergeable, and what this person may merge, gets the button", () => {
  expect(canMerge(pr({}))).toBe(true);
  expect(canMerge(pr({ state: "UNSTABLE" }))).toBe(true);
  expect(isReady(pr({ state: "UNSTABLE" }))).toBe(false);
  for (const o of [{ draft: true }, { account: "" }, { state: "BLOCKED" }, { state: "DIRTY" }, { state: "BEHIND" }, { state: "UNKNOWN" }, { state: "" }]) {
    expect(canMerge(pr(o)), JSON.stringify(o)).toBe(false);
  }
});

it("says what stands in the way", () => {
  expect(obstacle(pr({}))).toBe("");
  expect(obstacle(pr({ draft: true, state: "DIRTY" }))).toBe("Draft");
  expect(obstacle(pr({ state: "BLOCKED", review: "REVIEW_REQUIRED", checks: "FAILURE" }))).toBe("Needs a review");
  expect(obstacle(pr({ state: "BLOCKED", checks: "PENDING" }))).toBe("Checks running");
  expect(obstacle(pr({ state: "BEHIND", base: "dev" }))).toBe("Behind dev");
  expect(checksWords("").kind).toBe("none");
});

it("filters by view, repository, author and words together", () => {
  const all = [
    pr({ id: "a", author: "Me" }),
    pr({ id: "b", asked: ["me"], repo: "Org/blog", number: 7 }),
    pr({ id: "c", asked: ["me"], draft: true }),
    pr({ id: "d", state: "DIRTY", author: "bob", title: "Fix the footer" }),
  ];
  const ids = (f: object) => shown(all, { ...NO_FILTER, ...f }, ["me"]).map((p) => p.id).join("");
  expect(ids({})).toBe("abcd");
  expect(ids({ view: "mine" })).toBe("a");
  expect(ids({ view: "review" })).toBe("b");
  expect(ids({ view: "ready" })).toBe("ab");
  expect(ids({ repo: "org/shop", author: "ann" })).toBe("c");
  expect(ids({ text: "blog#7" })).toBe("b");
  expect(ids({ text: "FOOTER bob" })).toBe("d");
  expect(counted(["x", "y", "y"])).toEqual([["y", 2], ["x", 1]]);
});

it("reads a repository from what a person pastes", () => {
  expect(repoName("https://github.com/Org/shop/pull/3")).toBe("Org/shop");
  expect(repoName(" Org/.docs ")).toBe("Org/.docs");
  expect(repoName("github.com/a/b.git")).toBe("a/b");
  for (const bad of ["", "shop", "https://example.com/a/b", "a/..", "a b/c", "-a/b"]) expect(repoName(bad), bad).toBeNull();
  expect(withRepo(["a/b"], "A/B")).toEqual(["a/b"]);
  expect(withoutRepo(["a/b", "c/d"], "A/b")).toEqual(["c/d"]);
  expect(parseRepos('{"x":["a/b",3,"c d/e"],"y":"no","z":[]}')).toEqual({ x: ["a/b"] });
  expect(parseRepos("nonsense")).toEqual({});
});

it("the next start tells a merge that never went out from one whose answer did not come", () => {
  expect(parseUnfinished('{"waiting":["Org/.docs#12",3,"<b>"],"asked":["a/b#1"]}')).toEqual({ waiting: ["Org/.docs#12"], asked: ["a/b#1"] });
  for (const none of [null, "null", "nonsense", "{}", "[]", '{"asked":3}']) {
    expect(parseUnfinished(none)).toEqual({ waiting: [], asked: [] });
    expect(unfinishedWords(parseUnfinished(none))).toBe("");
  }
  expect(unfinishedWords({ waiting: ["a/b#1", "a/b#2"], asked: [] })).toBe("Not merged, because Tether closed first: a/b#1, a/b#2.");
  expect(unfinishedWords({ waiting: [], asked: ["a/b#3"] })).toMatch(/^Whether it was merged is not known.* a\/b#3\. Look/);
});
