// What the keys and the menu bar do, in one table. All of it stands in the menu (src-tauri/src/app.rs, with the same
// ids); on a Mac with its keys, because a web page in front keeps the keys to itself. No page in here, so that it can be tested as a table.
import { sizeKey } from "./look/pure";

interface Keys { key: string; code: string; metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean }

/** Elsewhere than on a Mac programs in a terminal own Ctrl and a letter, so there it is Ctrl+Shift, and Shift tells no two apart. */
const both = (k: string): { mac: string[]; other: string[] } => ({ mac: ["Cmd+" + k], other: ["Ctrl+Shift+" + k] });
const place = (n: number) => both(String(n));
/** In the menu only. */
const none: { mac: string[]; other: string[] } = { mac: [], other: [] };

/** The first key of each is the one that is named, and on a Mac the one of the menu. */
export const COMMANDS = {
  new: { mac: ["Cmd+N"], other: [] },
  "new-session": { mac: ["Cmd+Shift+N"], other: ["Ctrl+Shift+N"] },
  "new-terminal": none,
  "save-pdf": none,
  close: both("W"),
  /** Also the terminal's and the page's own key: here it finds in the part in front, wherever the keyboard is. */
  find: both("F"),
  sidebar: both("B"),
  panel: { mac: ["Cmd+T", "Ctrl+Backquote"], other: ["Ctrl+Shift+T", "Ctrl+Backquote"] },
  face: both("J"),
  projects: { mac: ["Cmd+Shift+J"], other: [] },
  // By what they type and not by where they lie, so sizeKey() knows them. The menu writes them this way.
  "text-larger": { mac: ["Cmd+NumpadAdd"], other: [] },
  "text-smaller": { mac: ["Cmd+Minus"], other: [] },
  "text-usual": { mac: ["Cmd+0"], other: [] },
  settings: both(","),
  "size-90": none,
  "size-100": none,
  "size-110": none,
  "size-125": none,
  "size-150": none,
  "size-175": none,
  "size-200": none,
  "files-larger": none,
  "files-smaller": none,
  "theme-system": none,
  "theme-light": none,
  "theme-dark": none,
  contrast: none,
  "terminal-dark": none,
  "colours-before": none,
  "cursor-blinks": none,
  calm: none,
  pages: none,
  "machine-add": none,
  "machines-check": none,
  "same-settings": none,
  phone: none,
  room: none,
  "memory-map": none,
  go: both("P"),
  "needs-you": both("Y"),
  back: both("L"),
  part: both("E"),
  "tab-next": { mac: ["Ctrl+Tab"], other: ["Ctrl+Tab"] },
  "tab-previous": { mac: ["Ctrl+Shift+Tab"], other: ["Ctrl+Shift+Tab"] },
  "tab-1": place(1),
  "tab-2": place(2),
  "tab-3": place(3),
  "tab-4": place(4),
  "tab-5": place(5),
  "tab-6": place(6),
  "tab-7": place(7),
  "tab-8": place(8),
  "tab-9": place(9),
} satisfies Record<string, { mac: string[]; other: string[] }>;

export type CommandId = keyof typeof COMMANDS;
export const IDS = Object.keys(COMMANDS) as CommandId[];
export const isCommand = (id: string): id is CommandId => Object.hasOwn(COMMANDS, id);

/** What each is called where it does not stand in the menu bar: there the heading above it says the rest. */
export const NAMES: Record<CommandId, string> = {
  new: "New idea or task…",
  "new-session": "New session…",
  "new-terminal": "New terminal",
  "save-pdf": "Save as PDF…",
  close: "Close tab",
  find: "Find…",
  sidebar: "Sidebar",
  panel: "Terminal panel",
  face: "Session as page, or all projects",
  projects: "All projects",
  "text-larger": "Larger text",
  "text-smaller": "Smaller text",
  "text-usual": "Usual text size",
  settings: "Settings…",
  "size-90": "Text size: 90%",
  "size-100": "Text size: 100%",
  "size-110": "Text size: 110%",
  "size-125": "Text size: 125%",
  "size-150": "Text size: 150%",
  "size-175": "Text size: 175%",
  "size-200": "Text size: 200%",
  "files-larger": "Terminal and files larger",
  "files-smaller": "Terminal and files smaller",
  "theme-system": "Theme: as the system",
  "theme-light": "Theme: light",
  "theme-dark": "Theme: dark",
  contrast: "More contrast",
  "terminal-dark": "Terminal always dark",
  "colours-before": "Colours of before",
  "cursor-blinks": "Cursor blinks",
  calm: "Nothing moves",
  pages: "Sessions as pages…",
  "machine-add": "Add a machine…",
  "machines-check": "Check the connections…",
  "same-settings": "Same settings…",
  phone: "Your phone…",
  room: "Agents",
  "memory-map": "Memory map…",
  go: "Go to anything…",
  "needs-you": "Next one that needs you",
  back: "Tab before, and back",
  part: "Next part of the window",
  "tab-next": "Next tab",
  "tab-previous": "Previous tab",
  "tab-1": "Tab 1",
  "tab-2": "Tab 2",
  "tab-3": "Tab 3",
  "tab-4": "Tab 4",
  "tab-5": "Tab 5",
  "tab-6": "Tab 6",
  "tab-7": "Tab 7",
  "tab-8": "Tab 8",
  "tab-9": "Tab 9",
};

/** For what comes later: read or terminal. Nothing else may take it. */
export const RESERVED = [both("I")];

/** Letters by what they type, digits by where they lie: on some keyboards they type something else, and with Shift on all. */
function fits(e: Keys, written: string): boolean {
  const mods = written.split("+");
  const k = mods.pop()!;
  if (e.altKey || e.metaKey !== mods.includes("Cmd") || e.ctrlKey !== mods.includes("Ctrl") || e.shiftKey !== mods.includes("Shift")) return false;
  if (/^\d$/.test(k)) return e.code === "Digit" + k;
  if (k === "Backquote") return e.code === k || e.key === "`";
  // With Shift it is another sign on every keyboard, and where a letter lies there, that letter is meant.
  if (k === "," && e.code === "Comma" && !/^\p{L}$/u.test(e.key)) return true;
  return e.key.toLowerCase() === k.toLowerCase();
}

export function commandOf(e: Keys, mac: boolean): CommandId | null {
  const size = sizeKey(e, mac);
  if (size !== null) return size === 1 ? "text-larger" : size ? "text-smaller" : "text-usual";
  // Shift with the backquote was always taken too.
  if (e.ctrlKey && !e.metaKey && !e.altKey && (e.code === "Backquote" || e.key === "`")) return "panel";
  return IDS.find((id) => COMMANDS[id][mac ? "mac" : "other"].some((k) => fits(e, k))) ?? null;
}

/** As it is written for the person: "⌘L", "Ctrl+Shift+L". Empty: it has no key there. */
export const keyText = (id: CommandId, mac: boolean): string => keysText(id, mac)[0] ?? "";

/** Elsewhere these are known by what they type alone, see sizeKey(). */
const BY_SIGN: Partial<Record<CommandId, string>> = { "text-larger": "Ctrl++", "text-smaller": "Ctrl+-", "text-usual": "Ctrl+0" };
const SIGNS: Record<string, string> = { NumpadAdd: "+", Minus: "-", Backquote: "`" };
/** All its keys. */
export function keysText(id: CommandId, mac: boolean): string[] {
  const own: string[] = COMMANDS[id][mac ? "mac" : "other"];
  const all = own.length || mac ? own : [BY_SIGN[id] ?? ""].filter(Boolean);
  return all.map((k) => {
    const said = k.replace(/[A-Z][a-z]+[A-Z]?[a-z]*$/, (x) => SIGNS[x] ?? x);
    return mac ? said.replace("Cmd+", "⌘").replace("Shift+", "⇧") : said;
  });
}

export type Part = "claude" | "editor" | "sidebar" | "shell";
const PARTS: Part[] = ["claude", "editor", "sidebar", "shell"];
/** The next part of the window that is on screen, round and round; null when there is no other. */
export function nextPart(shown: readonly Part[], now: Part | null): Part | null {
  const from = now ? PARTS.indexOf(now) : -1;
  const next = [...PARTS.slice(from + 1), ...PARTS.slice(0, from + 1)].find((p) => shown.includes(p));
  return next && next !== now ? next : null;
}

/** Which one of `count` comes `by` places after `at`, round and round. Nothing in front (-1): the first, or the last. */
export const stepped = (count: number, at: number, by: 1 | -1): number => (count ? (at < 0 ? (by > 0 ? 0 : count - 1) : (at + by + count) % count) : -1);
