import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { details, isForm, waysOf, wants, yesOrNo, type Ask } from "../notch/pure";
import { askText } from "../waits/pure";
import { addressOf, cardIs, contentOf, formOf, givenIn, hint, suggested, type Field, type Form, type Values } from "./form";

const field = (f: Partial<Field>): Field => ({ key: "a", title: "A", about: "", kind: "text", required: false, min: null, max: null, format: null, choices: [], suggests: null, ...f });
const form = (...fields: Field[]): Form => ({ server: "garden", message: "Which bed?", fields, url: null });
const ask = (input: unknown, more: Partial<Ask> = {}): Ask => ({ id: 1, tab: "pty-1", session: "s", cwd: "/w/shop", tool: "Elicitation", input, at: 0, machine: "local", label: "", long: false, away: false, ways: [{ id: "no", label: "Decline", what: "", words: false, main: false }, { id: "stop", label: "Cancel", what: "", words: false, main: false }, { id: "terminal", label: "Answer in the terminal", what: "", words: false, main: false }], agent: "", sent: null, ignored: false, doubt: false, ...more });
const values = (o: Record<string, string | boolean | string[]>): Values => new Map(Object.entries(o));

describe("the form of a tool server", () => {
  it("is read only when this build can show all of it", () => {
    const good = { ...form(field({})), hidden: false };
    expect(formOf(ask(good))).toEqual(form(field({})));
    for (const bad of [null, {}, { ...good, hidden: true }, { ...good, fields: [{ ...field({}), kind: "of tomorrow" }] }, { ...good, fields: [{ ...field({}), choices: [{ value: 1, label: "x" }] }] }, { ...good, fields: [null] }]) expect(formOf(ask(bad))).toBeNull();
    expect(formOf(ask(good, { long: true }))).toBeNull();
    expect(formOf(ask(good, { tool: "Bash" }))).toBeNull();
  });

  it("sends what was put in, as what it is, and nothing that was left out", () => {
    const all = form(field({ key: "bed", required: true }), field({ key: "rows", kind: "whole" }), field({ key: "weight", kind: "number" }), field({ key: "wet", kind: "yesNo" }), field({ key: "tools", kind: "some" }));
    expect(contentOf(all, values({ bed: "north" }))).toEqual({ content: { bed: "north" } });
    expect(contentOf(all, values({ bed: " n ", rows: " 3 ", weight: "2,5", wet: false, tools: ["rake"] }))).toEqual({ content: { bed: " n ", rows: 3, weight: 2.5, wet: false, tools: ["rake"] } });
    expect(contentOf(all, values({ bed: "x", rows: "", tools: [] }))).toEqual({ content: { bed: "x" } });
    expect(contentOf(all, values({ rows: "3" }))).toEqual({ wrong: "A: this is needed." });
    for (const n of ["three", "1e3", "0x10", "1.", "--1", "1 2", "Infinity"]) expect(contentOf(all, values({ bed: "x", rows: n })), n).toEqual({ wrong: "A: this takes a number." });
    // A list that is needed may be empty, where the server does not say how many.
    expect(contentOf(form(field({ kind: "some", required: true })), values({}))).toEqual({ content: { a: [] } });
    expect(contentOf(form(field({ kind: "some", required: true, min: 1 })), values({}))).toEqual({ wrong: "A: this is needed." });
    expect(contentOf(form(field({ kind: "yesNo", required: true })), values({}))).toEqual({ wrong: "A: this is needed." });
  });

  it("never sends a suggestion that nobody took", () => {
    const f = field({ kind: "whole", required: true, suggests: 3 });
    expect(suggested(f)).toEqual({ says: "3", is: "3" });
    expect(contentOf(form(f), values({}))).toEqual({ wrong: "A: this is needed." });
    expect(suggested(field({ kind: "yesNo", suggests: false }))).toEqual({ says: "No", is: false });
    expect(suggested(field({ kind: "some", suggests: ["r"], choices: [{ value: "r", label: "Rake" }] }))).toEqual({ says: "Rake", is: ["r"] });
    for (const none of [null, "", []]) expect(suggested(field({ suggests: none }))).toBeNull();
  });

  it("says what a field takes", () => {
    expect(hint(field({ min: 2 }))).toBe("At least 2 letters");
    expect(hint(field({ min: 1 }))).toBe("At least 1 letter");
    expect(hint(field({ kind: "whole", min: 1, max: 9 }))).toBe("1 to 9");
    expect(hint(field({ kind: "some", min: 1, max: 1 }))).toBe("Exactly 1 of these");
    expect(hint(field({ kind: "whole" }))).toBe("A whole number");
    expect(hint(field({ max: 10, format: "date" }))).toBe("At most 10 letters. A day, such as 2030-01-31");
    expect(hint(field({ kind: "yesNo" }))).toBe("");
  });

  it("opens an address only when it is the one that is shown", () => {
    const to = (url: string, far = false) => addressOf({ ...form(), url }, far);
    for (const good of ["https://garden.example/sign-in?a=b#c", "https://garden.example", "http://127.0.0.1:8080/x"]) expect(to(good)).toBe(good);
    for (const bad of ["javascript:alert(1)", "https://a@evil.example/", "https://garden.example\\@evil.example", "https://bänk.example/", "HTTPS://garden.example/../x", "file:///etc", ""]) expect(to(bad), bad).toBeNull();
    // At the other computer it is another place.
    for (const own of ["http://127.0.0.1:8080/x", "http://localhost/x", "http://[::1]/x"]) expect(to(own, true), own).toBeNull();
  });

  it("is named everywhere, and takes no bare yes anywhere", () => {
    const a = ask({ ...form(field({ required: true, title: "Bed" }), field({ title: "Rows" })), hidden: false });
    expect(isForm(a) && !yesOrNo(a) && !waysOf(a).yes.length && waysOf(a).no.map((w) => w.label)).toEqual(["Decline", "Cancel"]);
    expect(wants(a)).toBe("garden asks you");
    expect(details(a)).toBe("Which bed?\n• Bed\n• A (if you like)".replace("• A", "• Rows") + "\n\nAnswer it on the page of the session.");
    expect(askText(a)).toBe("garden asks you: Which bed?");
    expect(wants(ask(null, { long: true }))).toBe("A tool server asks you");
  });
});

describe("what the person has put into a card", () => {
  it("stays when another question comes or goes, and when the card is drawn anew", () => {
    const a = ask({});
    expect(cardIs(a)).toBe(cardIs({ ...a }));
    for (const more of [{ sent: "Yes" }, { away: true }, { doubt: true }, { ways: [] }]) expect(cardIs({ ...a, ...more })).not.toBe(cardIs(a));
    // The number of a card is written into the card that is there.
    const page = readFileSync("src/talk/page.ts", "utf8");
    expect(page).toContain("if (had?.as === as) return count(had.el, n + 1, shown.length);");
    expect(page).toContain("const as = cardIs(a);");
    const qs = ["Which bed?", "Which tool?", "When?"].map((question) => ({ question, header: "", multi: true, options: [] }));
    const got = givenIn(values({ "chosen Which bed?": ["north", "south"], "own Which tool?": "a rake" }), qs);
    expect([[...got.chosen], [...got.own]]).toEqual([[["Which bed?", ["north", "south"]]], [["Which tool?", "a rake"]]]);
  });
});
