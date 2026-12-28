import { expect, test } from "vitest";
import type { Profile } from "../api";
import { writeNote } from "../terminal/util";
import { agree, checkText, codeReady, describe as list, noteFrom, osName, placeAccounts, recentFolders, terminalOf } from "./pure";

const note = {
  pane: "claude" as const, key: "k", title: "Fix the build",
  spec: { machine: "local", kind: "claude" as const, cwd: "/srv/app" },
  extra: { machine: "local", cwd: "/srv/app", session: { machine: "local", sessionId: "s" } },
};

test("terminals are listed by what they run, an unreadable one too", () => {
  const [a, b] = list([{ id: "1", note: writeNote(note), shown: true }, { id: "2", note: "?", shown: false }]);
  expect([a.title, a.sub]).toEqual(["Fix the build", "Claude · /srv/app"]);
  expect([b.title, b.sub, b.note]).toEqual(["Terminal", "Unknown", null]);
});

test("a note from another device points at the machine the program runs on", () => {
  const n = noteFrom(note, "peer:x", "7");
  expect(n.spec.machine).toBe("peer:x");
  expect(n.extra).toEqual({ machine: "peer:x", cwd: "/srv/app", session: { machine: "peer:x", sessionId: "s" } });
  expect(n.key).not.toBe(noteFrom(note, "peer:y", "7").key);
  expect(note.spec.machine).toBe("local");
  expect(noteFrom({ ...note, extra: undefined }, "peer:x", "7").extra).toBeUndefined();
});

test("a live session is found in the terminal that runs it", () => {
  const at = (id: string, n: object, pid?: number) => ({ id, note: writeNote({ ...note, ...n }), shown: false, pid });
  const other = { extra: { session: { sessionId: "other" } } };
  const s = { sessionId: "s", pid: 7 };
  // the process decides, also when the tab was opened for another session
  expect(terminalOf([at("1", {}, 6), at("2", other, 7)], s)?.id).toBe("2");
  expect(terminalOf([at("1", {}, 6)], s)).toBeNull();
  // an older Tether tells no process
  expect(terminalOf([at("1", other), at("2", {})], s)?.id).toBe("2");
  const resumed = { extra: undefined, spec: { ...note.spec, args: ["--resume", "s"] } };
  expect(terminalOf([at("1", resumed)], s)?.id).toBe("1");
  expect(terminalOf([at("1", { ...resumed, spec: note.spec }), { id: "3", note: "?", shown: false }], s)).toBeNull();
  // two that could be it: neither is guessed
  expect(terminalOf([at("1", {}), at("2", {})], s)).toBeNull();
  expect(terminalOf([at("1", { pane: "shell" })], s)).toBeNull();
});

test("folders come newest first, once, without deleted ones", () => {
  expect(recentFolders([
    { cwd: "/a", updatedAt: 1 }, { cwd: "/b", updatedAt: 3 }, { cwd: "/a", updatedAt: 4 }, { cwd: "/gone", updatedAt: 9, cwdMissing: true },
  ])).toEqual(["/a", "/b"]);
});

test("small things", () => {
  expect([codeReady("ABCD-EFGH-JKMN"), codeReady("abcd efgh jkmn "), codeReady("ABCD")]).toEqual([true, true, false]);
  expect([codeReady("ABCD–EFGH\r\nJKMN\u200b"), codeReady("\u00a0ABCD—EFGH-JKMN."), codeReady("ABCD-EFGH-JKM—")]).toEqual([true, true, false]);
  expect([osName("macos"), osName("freebsd")]).toEqual(["macOS", "freebsd"]);
});

test("a check is copied as the terminal shows it", () => {
  expect(checkText([
    { ok: true, text: "A relay answers.", help: null }, { ok: false, text: "pc is not online.", help: "Open Tether there." }, { ok: null, text: "Not checked.", help: null },
  ])).toBe("  ok  A relay answers.\n  NO  pc is not online.\n      Open Tether there.\n   -  Not checked.\n1 thing needs attention.\n");
  expect(checkText([])).toBe("Everything that was checked works.\n");
});

const acc = (name: string, dir: string, env: boolean, email: string | null): Profile => ({
  machine: "m", name, configDir: "/h/" + dir, envConfigDir: env ? "/h/" + dir : null, loggedIn: email !== null, email,
  org: null, plan: null, removable: false, active: false, remoteControl: true,
});

test("each account gets a place of its own, and none that somebody else uses", () => {
  const here = [acc("Main", ".claude", false, "a@x.test"), acc("My Work", "w", true, "b@x.test"), acc("Old", "o", true, null)];
  expect(placeAccounts(here, [])).toEqual([
    { name: "Main", email: "a@x.test", done: false, envConfigDir: null, add: null },
    { name: "My Work", email: "b@x.test", done: false, envConfigDir: null, add: "~/.claude-my-work" },
  ]);
  // The default place there belongs to another account.
  const other = placeAccounts(here, [acc("Main", ".claude", false, "z@x.test"), acc("x", ".claude-main", true, null)]);
  expect(other.map((p) => p.add)).toEqual(["~/.claude-main-2", "~/.claude-my-work"]);
  // Signed in there already, and a place left from last time.
  const again = placeAccounts(here, [acc("Main", ".claude", false, "A@x.test"), acc("my work", ".claude-my-work", true, null)]);
  expect(again.map((p) => [p.done, p.envConfigDir, p.add])).toEqual([[true, null, null], [false, "/h/.claude-my-work", null]]);
});

test("closing the dialog after Add is a no, and takes back what was agreed meanwhile", async () => {
  const here = { id: "local", kind: "local", label: "Here" };
  const pc = { id: "peer:1", kind: "peer", label: "Desk" };
  const run = async (open: boolean, known: boolean, broken = false) => {
    const removed: string[] = [];
    const remove = async (id: string) => {
      if (broken) throw new Error("no room on the disk");
      removed.push(id);
    };
    const got = await agree("Desk", known, { list: async () => (known ? [here, pc] : [here]), answer: async () => [here, pc], remove, open: () => open });
    return { got, removed };
  };
  expect(await run(true, false)).toEqual({ got: { all: [here, pc], added: pc }, removed: [] });
  expect(await run(false, false)).toEqual({ got: { takenBack: true, why: "" }, removed: ["peer:1"] });
  expect(await run(false, false, true)).toEqual({ got: { takenBack: false, why: "no room on the disk" }, removed: [] });
  // An older pairing is not thrown away for it.
  expect(await run(false, true)).toMatchObject({ got: { takenBack: false }, removed: [] });
});
