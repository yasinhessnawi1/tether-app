import { describe, expect, it } from "vitest";
import { metText, newsOf, samePath, sizeText, type NotesDevice, type NotesShare } from "./pure";

const share = (more: Partial<NotesShare> = {}): NotesShare => ({ id: "a", name: "garden", folder: "/g", notes: 1, bytes: 1, devices: [], gone: [], stay: [], both: [], stuck: [], wrong: "", ...more });
const device = (met: Partial<NonNullable<NotesDevice["met"]>> | null, can = true): NotesDevice => ({ machine: "peer:a", name: "Shed PC", folder: "C:\\g", can, met: met && { state: "together", why: "", at: 0, left: 0, leftBytes: 0, ...met } });

describe("notes on all devices", () => {
  it("says how it stands with each", () => {
    expect(metText(device({}), 20_000)).toBe("this computer has everything from there, 20 s ago");
    expect(metText(device({ state: "coming", left: 1, leftBytes: 2_500_000 }), 0)).toBe("1 file on the way here, 2.5 MB");
    expect(metText(device({ state: "away", why: "asleep" }), 0)).toMatch(/asleep/);
    expect(metText(device(null), 0)).toMatch(/moment/);
    expect(metText(device({}, false), 0)).toMatch(/Devices/);
  });
  it("tells sizes and folders", () => {
    expect([0, 10, 583_000_000, 2e9].map(sizeText)).toEqual(["0 KB", "1 KB", "583 MB", "2.0 GB"]);
    expect(samePath("C:\\a\\b", "C:/a/b/") && !samePath("/a", "/b")).toBe(true);
  });
  it("speaks up once, and not about what was there before", () => {
    const both = share({ both: ["x/STATE (also changed on Mac).md"] });
    expect(newsOf([share()], [both])).toEqual(["garden: a note was changed on two devices. Both versions are there: STATE (also changed on Mac).md"]);
    expect(newsOf([both], [both])).toEqual([]);
    expect(newsOf(null, [both])).toEqual([]);
    // A question that waits is asked again after a restart.
    expect(newsOf(null, [share({ gone: ["a", "b", "c"] })])).toHaveLength(1);
  });
});
