import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { COMMANDS, NAMES, RESERVED, commandOf, isCommand, keyText, keysText, nextPart, stepped, type CommandId, type Part } from "./commands";
import { SIZES } from "./look/pure";
import { keyAction } from "./terminal/keys";

const all = Object.entries(COMMANDS) as [CommandId, { mac: string[]; other: string[] }][];

/** The press of a key that is written like "Cmd+Shift+N", on an American keyboard. */
function press(written: string, more: { key?: string; code?: string } = {}) {
  const mods = written.split("+");
  const k = mods.pop()!;
  const [key, code] = /^[A-Z]$/.test(k) ? [mods.includes("Shift") ? k : k.toLowerCase(), "Key" + k] : /^\d$/.test(k) ? [mods.includes("Shift") ? "!@#$%^&*("[Number(k) - 1] : k, "Digit" + k] : k === "Backquote" ? ["`", k] : k === "NumpadAdd" ? ["+", k] : k === "Minus" ? ["-", k] : k === "," ? [mods.includes("Shift") ? "<" : ",", "Comma"] : [k, k];
  return { type: "keydown", key, code, metaKey: mods.includes("Cmd"), ctrlKey: mods.includes("Ctrl"), altKey: mods.includes("Alt"), shiftKey: mods.includes("Shift"), ...more };
}

describe("the keys", () => {
  it.each([["a Mac", true], ["Windows and Linux", false]] as const)("on %s each leads to its own command, and none is the terminal's", (_where, mac) => {
    const at = mac ? "mac" : "other";
    const taken = [...all.flatMap(([, c]) => c[at]), ...RESERVED.flatMap((c) => c[at])];
    expect(new Set(taken).size).toBe(taken.length);
    for (const [id, c] of all) {
      for (const k of c[at]) {
        expect([k, commandOf(press(k), mac)]).toEqual([k, id]);
        for (const kind of ["claude", "shell"] as const) for (const hasSelection of [false, true]) expect([k, keyAction(press(k), { kind, hasSelection, mac }).do]).toEqual([k, id === "find" ? "find" : "pass"]);
      }
    }
    for (const c of RESERVED) expect(commandOf(press(c[at][0]), mac)).toBeNull();
  });

  it.each<[string, ReturnType<typeof press>, boolean, CommandId | null]>([
    ["a Norwegian plus", press("Cmd+x", { key: "+", code: "Minus" }), true, "text-larger"],
    ["a Norwegian minus", press("Cmd+x", { key: "-", code: "Slash" }), true, "text-smaller"],
    ["a Norwegian digit with Shift", press("Ctrl+Shift+4", { key: "¤" }), false, "tab-4"],
    ["a French digit", press("Cmd+1", { key: "&" }), true, "tab-1"],
    ["a digit of the number pad", press("Cmd+1", { code: "Numpad1" }), true, null],
    ["the key left of 1 on a Norwegian Mac", press("Ctrl+x", { key: "§", code: "Backquote" }), true, "panel"],
    ["what prints elsewhere", press("Cmd+P"), true, "go"],
    ["a program's own Ctrl+P", press("Ctrl+P"), false, null],
    ["the settings with a Norwegian comma", press("Ctrl+Shift+,", { key: ";" }), false, "settings"],
    ["a W where the comma lies elsewhere", press("Cmd+W", { code: "Comma" }), true, "close"],
    ["a program's own Ctrl and comma", press("Ctrl+,"), false, null],
    ["with Caps Lock", press("Cmd+L", { key: "L" }), true, "back"],
    ["Shift tells two apart on a Mac", press("Cmd+Shift+N"), true, "new-session"],
    ["and nothing is taken that has none", press("Cmd+Shift+L"), true, null],
    ["Option as well", press("Cmd+Alt+L"), true, null],
    ["AltGr", press("Ctrl+Alt+Shift+E"), false, null],
    ["Ctrl and a letter is the program's", press("Ctrl+L"), false, null],
    ["also on a Mac", press("Ctrl+E"), true, null],
    ["saving, clearing, copying", press("Cmd+S"), true, null],
    ["finding with Ctrl is the program's, or the file's", press("Ctrl+F"), false, null],
    ["Claude's undo", press("Ctrl+Shift+Minus", { key: "_" }), false, null],
    ["Tab alone", press("Tab"), true, null],
  ])("%s", (_what, e, mac, id) => expect(commandOf(e, mac)).toBe(id));

  it("are written as the person knows them", () => {
    expect([keyText("back", true), keyText("back", false), keyText("new-session", true), keyText("projects", false)]).toEqual(["⌘L", "Ctrl+Shift+L", "⌘⇧N", ""]);
    expect([keyText("settings", true), keyText("text-larger", true), keyText("text-smaller", true), keysText("panel", true)]).toEqual(["⌘,", "⌘+", "⌘-", ["⌘T", "Ctrl+`"]]);
    expect([keysText("text-larger", false), keysText("text-usual", false), keysText("tab-next", false), keysText("room", false)]).toEqual([["Ctrl++"], ["Ctrl+0"], ["Ctrl+Tab"], []]);
  });
});

describe("the menu bar", () => {
  const rust = readFileSync("src-tauri/src/app.rs", "utf8");
  const lines = [...rust.matchAll(/^ +(?:Do\("([a-z0-9-]+)", "([^"]+)", "([^"]*)", "([^"]*)"\)|Tick\("([a-z0-9-]+)", "([^"]+)"\)),$/gm)].map((m) => (m[1] ? m.slice(1, 5) : [m[5], m[6], "", ""]));

  it("has every command once, with its first key", () => {
    // Plus, minus and the usual size are known by what they type, and only the menu of a Mac needs a key for them.
    const other = (id: string, first?: string) => ({ "text-larger": "Ctrl++", "text-smaller": "Ctrl+-", "text-usual": "Ctrl+0" })[id] ?? first ?? "";
    expect(lines.map(([id, , mac, elsewhere]) => [id, mac, elsewhere]).sort()).toEqual(all.map(([id, c]) => [id, c.mac[0] ?? "", other(id, c.other[0])]).sort());
    expect(lines.every(([id, label]) => isCommand(id) && !!label)).toBe(true);
  });

  it("calls them what the rest of the window calls them", () => {
    const other = lines.filter(([id, label]) => !NAMES[id as CommandId].toLowerCase().endsWith(label.toLowerCase()));
    expect(other).toEqual([]);
    expect(new Set(Object.values(NAMES)).size).toBe(all.length);
  });

  it("has each size of text", () => {
    expect(lines.map(([id]) => id).filter((id) => id.startsWith("size-"))).toEqual(SIZES.map((s) => "size-" + s));
  });
});

describe("the next part of the window", () => {
  it.each<[Part[], Part | null, Part | null]>([
    [["claude", "editor", "sidebar", "shell"], "claude", "editor"],
    [["claude", "editor", "sidebar", "shell"], "shell", "claude"],
    [["claude", "sidebar"], "claude", "sidebar"],
    [["claude", "sidebar"], "sidebar", "claude"],
    [["claude", "sidebar"], null, "claude"],
    // it was just hidden
    [["claude", "sidebar"], "editor", "sidebar"],
    [["claude"], "claude", null],
    [[], null, null],
  ])("%j from %s is %s", (shown, now, next) => expect(nextPart(shown, now)).toBe(next));
});

it("tabs go round", () => {
  expect([stepped(3, 0, 1), stepped(3, 2, 1), stepped(3, 0, -1), stepped(3, -1, 1), stepped(3, -1, -1), stepped(1, 0, 1), stepped(0, -1, 1)]).toEqual([1, 0, 2, 0, 2, 0, -1]);
});
