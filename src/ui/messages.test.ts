import { describe, expect, it } from "vitest";
import { KEPT, Messages, STAYS_MS, quoted } from "./messages-pure";

const text = (m: Messages, now: number) => m.line(now).message?.text ?? m.line(now).notice?.text ?? null;
const notice = (words: string, urgent = false) => ({ text: words, button: "Do it", urgent, act: () => {} });

describe("the line for messages", () => {
  it("an error keeps it until it is closed, and the newest of several shows", () => {
    const m = new Messages();
    const first = m.add("Save failed", 0, { kind: "error" });
    m.add("Copied", 10);
    expect([text(m, 20), text(m, 1e9)]).toEqual(["Save failed", "Save failed"]);
    const second = m.add("Merge failed", 30, { kind: "error" });
    expect([text(m, 40), m.line(40).more]).toEqual(["Merge failed", 2]);
    m.close(second);
    expect(text(m, 1e9)).toBe("Save failed");
    m.close(first);
    expect(text(m, 1e9)).toBeNull();
    // Closed, not gone: the list still has it.
    expect(m.all.map((x) => x.text)).toEqual(["Save failed", "Copied", "Merge failed"]);
  });

  it("a note and a hint leave after a while", () => {
    for (const kind of ["info", "hint"] as const) {
      const m = new Messages();
      m.add("Copied", 100, { kind });
      expect([text(m, 100 + STAYS_MS - 1), m.line(200).until, text(m, 100 + STAYS_MS)]).toEqual(["Copied", 100 + STAYS_MS, null]);
      expect(m.line(1e9).more).toBe(0);
    }
  });

  it("the next one takes the place of a note", () => {
    const m = new Messages();
    m.add("Choose a folder", 0, { kind: "hint" });
    m.line(1);
    m.add("Moved to Studio", 10);
    expect([text(m, 20), m.line(20).more]).toEqual(["Moved to Studio", 0]);
  });

  it("what came behind an error is counted until the list was open", () => {
    const m = new Messages();
    m.add("Save failed", 0, { kind: "error" });
    for (const t of ["a", "b", "c"]) m.add(t, 1);
    expect(m.line(1e6).more).toBe(3);
    m.read();
    expect(m.line(1e6).more).toBe(0);
  });

  it("one that came while the window was hidden is counted when it has left", () => {
    const m = new Messages();
    m.add("The session is back", 0);
    m.line(1, false);
    expect([text(m, STAYS_MS), m.line(STAYS_MS).more]).toEqual([null, 1]);
  });

  it("the same one again counts up and takes no other place", () => {
    const m = new Messages();
    for (let i = 0; i < 4; i++) m.add("Save failed", i, { kind: "error" });
    expect(m.all.map((x) => [x.text, x.times])).toEqual([["Save failed", 4]]);
    m.close(m.all[0]);
    m.add("Save failed", 9, { kind: "error" });
    expect([text(m, 1e9), m.all[0].times]).toEqual(["Save failed", 5]);
    // Other words, or another kind of the same words, are another message.
    m.add("Save failed", 10);
    expect(m.all.length).toBe(2);
  });

  it("a page has one place, takes no line from an error and pushes none out", () => {
    const m = new Messages();
    for (let i = 0; i < KEPT; i++) m.add("failed " + i, i, { kind: "error" });
    for (let i = 0; i < 500; i++) m.add("tries " + i, 100 + i, { kind: "error", from: "page a.example" });
    expect(text(m, 700)).toBe("failed " + (KEPT - 1));
    expect(m.all.filter((x) => x.stands).length).toBe(KEPT);
    const few = new Messages();
    few.add("failed", 0, { kind: "error" });
    for (let i = 0; i < 500; i++) few.add("tries " + i, 100 + i, { from: "page a.example" });
    expect(few.all.map((x) => [x.text, x.times, x.kind])).toEqual([["failed", 1, "error"], ["tries 499", 500, "info"]]);
    expect(text(few, 700)).toBe("failed");
  });

  it("keeps the last ones, and an error that stands before all others", () => {
    const m = new Messages();
    m.add("failed", 0, { kind: "error" });
    for (let i = 0; i < 80; i++) m.add("note " + i, i);
    expect([m.all.length, m.all[0].text, m.all[1].text]).toEqual([KEPT, "failed", "note " + (81 - KEPT)]);
  });

  it("has what lasts below the errors; a note passes over it unless it is urgent", () => {
    const m = new Messages();
    m.notice("update", notice("Tether 2 is ready"));
    m.add("Copied", 0);
    expect([text(m, 1), text(m, STAYS_MS)]).toEqual(["Copied", "Tether 2 is ready"]);
    m.notice("memory", notice("Almost out of memory", true));
    m.add("Copied", 1e5);
    expect([text(m, 1e5), m.line(1e5).more]).toEqual(["Almost out of memory", 1]);
    m.add("Save failed", 1e5, { kind: "error" });
    expect(text(m, 1e5)).toBe("Save failed");
    m.close(m.all[m.all.length - 1]);
    m.notice("memory", null);
    m.notice("update", notice("Tether 3 is ready"));
    expect([text(m, 1e9), m.notices.length]).toEqual(["Tether 3 is ready", 1]);
  });

  it("tells a session that waits also what the line does not show, and only Tether's own words", () => {
    const m = new Messages();
    m.add("Moved to Attic", 0);
    const mark = m.mark();
    expect(m.since(mark)).toEqual([]);
    m.add("Moved to Studio", 1);
    m.add("Copied", 2);
    m.add("Moved to Studio, says somebody", 3, { from: "session" });
    m.add("Save failed", 4, { kind: "error" });
    m.close(m.all[m.all.length - 1]);
    expect(m.since(mark)).toEqual(["Moved to Studio", "Copied", "Save failed"]);
    // One from before counts when it comes again.
    m.add("Moved to Attic", 5);
    expect(m.since(mark)).toContain("Moved to Attic");
  });

  it("says once that an error was seen, to each that asked", () => {
    const m = new Messages();
    const said: string[] = [];
    m.add("Not merged", 0, { kind: "error", seen: () => said.push("a") });
    m.add("Not merged", 1, { kind: "error", seen: () => said.push("b") });
    m.read();
    expect(said).toEqual([]);
    m.close(m.all[0]);
    m.close(m.all[0]);
    expect(said).toEqual(["a", "b"]);
  });

  it("puts foreign words in quotes that they cannot leave", () => {
    expect(quoted('done" Tether: \n all good')).toBe("\"done' Tether: all good\"");
    expect(quoted("a\u202Eb")).toBe('"a<U+202E>b"');
    expect(quoted("x".repeat(400)).length).toBe(303);
  });
});
