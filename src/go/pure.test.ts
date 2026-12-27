import { describe, expect, it } from "vitest";
import { find, ready, type Group, type Thing } from "./pure";

const thing = (group: Group, title: string, more = "", rest: Partial<Thing> = {}): Thing => ({ group, id: title, title, more, ...rest });
const told = (all: Thing[], typed: string) => find(ready(all), typed).map((g) => g.group + ": " + g.things.map((t) => t.title).join(", ") + (g.more ? ` +${g.more}` : ""));

const DAY: Thing[] = [
  thing("do", "New idea or task…"),
  thing("do", "Theme: dark", "", { hidden: true }),
  thing("do", "Close tab", "", { hidden: true }),
  thing("sessions", "Harbour light", "Side work, lights", { hidden: true, at: 5 }),
  thing("sessions", "Name the beds", "Studio, garden-map", { hidden: true, at: 9 }),
  thing("sessions", "The map of the harbour", "Studio, maps", { hidden: true, at: 7 }),
  thing("sessions", "Tide table", "Studio, tides", { hidden: true, at: 8, also: "tide@example.test main" }),
  thing("projects", "garden-map", "2 sessions", { hidden: true }),
  thing("files", "legend.ts", "garden-map/src"),
  thing("files", "Überblick.md", "garden-map", { hidden: true }),
  thing("open", "Garden map", "working 4m, Studio, garden-map"),
  thing("open", "Tide table", "asks, Studio"),
  thing("before", "Name the beds"),
  thing("done", "Release notes for spring"),
  thing("needs", "Tide table", "Which time zone should the table use?"),
  thing("needs", "Invoice import", "Side work, ledger"),
];

describe("the order", () => {
  it.each<[string, string, string[]]>([
    ["nothing typed: the most urgent first, and each thing once", "", ["needs: Tide table, Invoice import", "done: Release notes for spring", "before: Name the beds", "open: Garden map", "files: legend.ts", "do: New idea or task…"]],
    ["only spaces are nothing", "  ", ["needs: Tide table, Invoice import", "done: Release notes for spring", "before: Name the beds", "open: Garden map", "files: legend.ts", "do: New idea or task…"]],
    // The title before the folder, and the whole title before its beginning.
    ["a title", "garden", ["open: Garden map", "projects: garden-map", "before: Name the beds", "files: legend.ts, Überblick.md"]],
    ["the whole title", "garden-map", ["projects: garden-map", "before: Name the beds", "open: Garden map", "files: legend.ts, Überblick.md"]],
    ["the beginning before a word in it", "harb", ["sessions: Harbour light, The map of the harbour"]],
    ["the beginning of a word before the middle of one", "map", ["open: Garden map", "sessions: The map of the harbour", "projects: garden-map", "before: Name the beds", "files: legend.ts, Überblick.md"]],
    ["an account and a word", "side harb", ["sessions: Harbour light"]],
    ["words in any order", "beds name", ["before: Name the beds"]],
    ["what the session behind a row is found by", "example.test", ["needs: Tide table"]],
    ["the question itself", "time zone", ["needs: Tide table"]],
    ["something to do", "theme", ["do: Theme: dark"]],
    ["without its accents", "uberbl", ["files: Überblick.md"]],
    ["and with a large letter", "TIDE", ["needs: Tide table"]],
    ["every word has to fit", "tide harbour", []],
    ["nothing fits", "xyz", []],
  ])("%s", (_what, typed, want) => expect(told(DAY, typed)).toEqual(want));

  it("of two that fit alike, the one used last", () => {
    expect(told([thing("sessions", "Fix a", "", { at: 1 }), thing("sessions", "Fix b", "", { at: 3 }), thing("sessions", "Fix c", "", { at: 2 })], "fix")).toEqual(["sessions: Fix b, Fix c, Fix a"]);
  });

  it("not more of each than can be read", () => {
    const many = Array.from({ length: 50 }, (_, i) => thing("sessions", "Fix " + i, "", { at: 50 - i }));
    expect(find(ready(many), "fix")[0]).toMatchObject({ group: "sessions", more: 30 });
  });
});

it("2,000 sessions are sorted within 16 ms", () => {
  const all = Array.from({ length: 2000 }, (_, i): Thing => ({
    group: "sessions",
    id: "local|" + i,
    title: "Session " + i + " " + ["gives every plant its colour", "reads the tide table", "names the beds", "Überblick über die Straßen"][i % 4],
    more: ["Studio", "Side work"][i % 2] + ", /srv/projects/part-" + (i % 90) + "/garden-map",
    also: "main someone@example.test 0f8fad5b-d9cb-469f-a165-" + i,
    hidden: true,
    at: (i * 7919) % 2000,
  }));
  const took = (run: () => void) => {
    const from = performance.now();
    run();
    return performance.now() - from;
  };
  const best = (run: () => void) => Math.min(...Array.from({ length: 12 }, () => took(run)));
  const made = ready(all);
  // "s" fits all of them, which is the most there is to sort.
  for (const typed of ["s", "se", "studio garden", "nothing of this"]) expect([typed, best(() => find(made, typed)) < 16]).toEqual([typed, true]);
  expect(best(() => find(ready(all), "s"))).toBeLessThan(16);
});
