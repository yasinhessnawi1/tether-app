// What a key event means for a terminal pane. Import-free so it can be table-tested.

export interface KeyLike {
  type: string; // "keydown" | "keypress" | "keyup"
  key: string;
  code: string;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
}

export interface KeyContext {
  kind: "claude" | "shell";
  hasSelection: boolean;
  /** false: Windows or Linux, where the programs in a terminal own Ctrl and a letter */
  mac?: boolean;
}

export type KeyAction =
  | { do: "pass" } // xterm's own handling (and, for Cmd shortcuts it ignores, the app's)
  | { do: "swallow" } // not for xterm, nothing to send
  | { do: "send"; data: string } // cancel the event and type `data`
  | { do: "copy" }
  | { do: "paste" }
  | { do: "clear" }
  | { do: "find" }; // open the find bar of this terminal

const PASS: KeyAction = { do: "pass" };
const LETTER = /^Key([A-Z])$/;

export function keyAction(ev: KeyLike, cx: KeyContext): KeyAction {
  const claude = cx.kind === "claude";

  // Shift+Enter is Claude Code's newline. A shell gets the plain CR a real terminal sends.
  if (claude && ev.key === "Enter" && ev.shiftKey && !ev.metaKey && !ev.ctrlKey && !ev.altKey) {
    return ev.type === "keydown" ? { do: "send", data: "\x1b\r" } : { do: "swallow" };
  }
  if (ev.type !== "keydown") return PASS;

  // Option is a third-level shift (the Norwegian layout types @ | \ { } [ ] ~ with it), so
  // only Option+letter is taken as Meta: ESC + letter, by key position, for Claude's shortcuts.
  if (ev.altKey && !ev.ctrlKey && !ev.metaKey) {
    const m = LETTER.exec(ev.code);
    if (m) return { do: "send", data: "\x1b" + (ev.shiftKey ? m[1] : m[1].toLowerCase()) };
    return PASS;
  }

  if (cx.mac === false && ev.ctrlKey && !ev.altKey && !ev.metaKey) {
    const k = ev.key.toLowerCase();
    // Without a selection Ctrl+C is the program's, which stops on it.
    if (k === "c" && (ev.shiftKey || cx.hasSelection)) return cx.hasSelection ? { do: "copy" } : { do: "swallow" };
    if (k === "v") return { do: "paste" };
    if (k === "f" && ev.shiftKey) return { do: "find" };
    if (k === "k" && ev.shiftKey) return claude ? { do: "send", data: "\x0c" } : { do: "clear" };
    return PASS;
  }

  if (ev.metaKey && !ev.ctrlKey && !ev.altKey) {
    const k = ev.key.toLowerCase();
    if (k === "c") return cx.hasSelection ? { do: "copy" } : PASS;
    if (k === "v") return { do: "paste" };
    if (k === "f" && !ev.shiftKey) return { do: "find" };
    // Clearing xterm's buffer behind Claude's fullscreen UI blanks it; Ctrl+L makes Claude redraw.
    if (k === "k") return claude ? { do: "send", data: "\x0c" } : { do: "clear" };
    if (claude && !ev.shiftKey) {
      // xterm sends nothing for Cmd+arrow; the prompt takes the readline keys.
      if (ev.key === "ArrowLeft") return { do: "send", data: "\x01" };
      if (ev.key === "ArrowRight") return { do: "send", data: "\x05" };
      if (ev.key === "Backspace") return { do: "send", data: "\x15" };
    }
    return PASS;
  }

  return PASS;
}
