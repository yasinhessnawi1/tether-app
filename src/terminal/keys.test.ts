import { describe, expect, it } from "vitest";
import { keyAction, type KeyAction, type KeyContext, type KeyLike } from "./keys";

const CLAUDE: KeyContext = { kind: "claude", hasSelection: false };
const SHELL: KeyContext = { kind: "shell", hasSelection: false };
const PASS: KeyAction = { do: "pass" };

/** A keydown; mods is any of "alt", "ctrl", "meta", "shift". */
function key(k: string, code: string, mods = "", type = "keydown"): KeyLike {
  return {
    type,
    key: k,
    code,
    altKey: mods.includes("alt"),
    ctrlKey: mods.includes("ctrl"),
    metaKey: mods.includes("meta"),
    shiftKey: mods.includes("shift"),
  };
}

describe("keyAction: Option on the Norwegian layout", () => {
  // key and code as WebKit reports them for the Norwegian layout: these must reach xterm
  // untouched so the layout's character is typed.
  const typed: [string, KeyLike][] = [
    ["[", key("[", "Digit8", "alt")],
    ["]", key("]", "Digit9", "alt")],
    ["{", key("{", "Digit8", "alt shift")],
    ["}", key("}", "Digit9", "alt shift")],
    ["|", key("|", "Digit7", "alt")],
    ["\\", key("\\", "Digit7", "alt shift")],
    ["@", key("@", "Backslash", "alt")],
    ["~ (dead key)", key("Dead", "BracketRight", "alt")],
    ["$", key("$", "Digit4", "alt")],
  ];
  it.each(typed)("Option types %s in a Claude tab and in a shell tab", (_name, ev) => {
    expect(keyAction(ev, CLAUDE)).toEqual(PASS);
    expect(keyAction(ev, SHELL)).toEqual(PASS);
  });

  const meta: [string, KeyLike, string][] = [
    ["Option+P", key("π", "KeyP", "alt"), "\x1bp"],
    ["Option+B", key("∫", "KeyB", "alt"), "\x1bb"],
    ["Option+F", key("ƒ", "KeyF", "alt"), "\x1bf"],
    ["Option+T", key("†", "KeyT", "alt"), "\x1bt"],
    ["Option+D", key("∂", "KeyD", "alt"), "\x1bd"],
    ["Shift+Option+P", key("∏", "KeyP", "alt shift"), "\x1bP"],
    // by position, so a non-Latin layout works too
    ["Option+KeyB on an Arabic layout", key("لا", "KeyB", "alt"), "\x1bb"],
  ];
  it.each(meta)("%s sends ESC + letter", (_name, ev, data) => {
    expect(keyAction(ev, CLAUDE)).toEqual({ do: "send", data });
    expect(keyAction(ev, SHELL)).toEqual({ do: "send", data });
  });

  it("only the keydown of Option+letter is taken", () => {
    expect(keyAction(key("π", "KeyP", "alt", "keypress"), CLAUDE)).toEqual(PASS);
    expect(keyAction(key("π", "KeyP", "alt", "keyup"), CLAUDE)).toEqual(PASS);
  });

  it("Option with Ctrl or Cmd is not Meta", () => {
    expect(keyAction(key("p", "KeyP", "alt ctrl"), CLAUDE)).toEqual(PASS);
    expect(keyAction(key("p", "KeyP", "alt meta"), CLAUDE)).toEqual(PASS);
  });

  it("Option+Enter, Option+Backspace and Option+arrows are left to xterm", () => {
    expect(keyAction(key("Enter", "Enter", "alt"), CLAUDE)).toEqual(PASS);
    expect(keyAction(key("Backspace", "Backspace", "alt"), CLAUDE)).toEqual(PASS);
    expect(keyAction(key("ArrowLeft", "ArrowLeft", "alt"), CLAUDE)).toEqual(PASS);
  });
});

describe("keyAction: Shift+Enter", () => {
  it("is Claude's newline in a Claude tab", () => {
    expect(keyAction(key("Enter", "Enter", "shift"), CLAUDE)).toEqual({ do: "send", data: "\x1b\r" });
    expect(keyAction(key("Enter", "Enter", "shift", "keypress"), CLAUDE)).toEqual({ do: "swallow" });
    expect(keyAction(key("Enter", "Enter", "shift", "keyup"), CLAUDE)).toEqual({ do: "swallow" });
  });
  it("is a plain Enter in a shell tab", () => {
    expect(keyAction(key("Enter", "Enter", "shift"), SHELL)).toEqual(PASS);
  });
  it("a plain Enter is never touched", () => {
    expect(keyAction(key("Enter", "Enter"), CLAUDE)).toEqual(PASS);
  });
});

describe("keyAction: Cmd", () => {
  it("Cmd+C copies only when there is a selection", () => {
    expect(keyAction(key("c", "KeyC", "meta"), { kind: "shell", hasSelection: true })).toEqual({ do: "copy" });
    expect(keyAction(key("c", "KeyC", "meta"), SHELL)).toEqual(PASS);
  });
  it("Cmd+V pastes", () => {
    expect(keyAction(key("v", "KeyV", "meta"), CLAUDE)).toEqual({ do: "paste" });
  });
  it("Cmd+K redraws Claude and clears a shell", () => {
    expect(keyAction(key("k", "KeyK", "meta"), CLAUDE)).toEqual({ do: "send", data: "\x0c" });
    expect(keyAction(key("k", "KeyK", "meta"), SHELL)).toEqual({ do: "clear" });
  });
  it("Cmd+Left, Cmd+Right and Cmd+Backspace edit Claude's prompt line", () => {
    expect(keyAction(key("ArrowLeft", "ArrowLeft", "meta"), CLAUDE)).toEqual({ do: "send", data: "\x01" });
    expect(keyAction(key("ArrowRight", "ArrowRight", "meta"), CLAUDE)).toEqual({ do: "send", data: "\x05" });
    expect(keyAction(key("Backspace", "Backspace", "meta"), CLAUDE)).toEqual({ do: "send", data: "\x15" });
    expect(keyAction(key("ArrowLeft", "ArrowLeft", "meta"), SHELL)).toEqual(PASS);
  });
  it("Cmd+F opens the terminal's find bar", () => {
    expect(keyAction(key("f", "KeyF", "meta"), CLAUDE)).toEqual({ do: "find" });
    expect(keyAction(key("f", "KeyF", "meta"), SHELL)).toEqual({ do: "find" });
  });
  it("other Cmd shortcuts belong to the app", () => {
    for (const k of ["w", "q", "b", "t", "n"]) {
      expect(keyAction(key(k, "Key" + k.toUpperCase(), "meta"), CLAUDE)).toEqual(PASS);
    }
  });
});

describe("keyAction: everything else reaches the PTY through xterm", () => {
  it.each([
    ["Ctrl+C", key("c", "KeyC", "ctrl")],
    ["Escape", key("Escape", "Escape")],
    ["Tab", key("Tab", "Tab")],
    ["a letter", key("a", "KeyA")],
  ] as [string, KeyLike][])("%s", (_name, ev) => {
    expect(keyAction(ev, CLAUDE)).toEqual(PASS);
  });
});
