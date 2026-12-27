// The decisions of the in-window smoke run, free of imports so that they have table tests.

export interface SmokeModes {
  /** The panels: session list, file tree, shell tab, editor tab. */
  ui: boolean;
  /** Start claude in a tab. */
  claude: boolean;
  /** Files written to try the viewer's guards. */
  hostile: boolean;
  /** Fixture files opened in the viewer: Markdown, an HTML page, a project's own page, a PDF, a save conflict. */
  viewer: boolean;
  /** Open the Remote tab and look at it. It loads claude.ai, signed out. */
  remote: boolean;
  /** Real keys and clicks, and pictures. Alone, on a made-up home. */
  look: boolean;
  /** What the window costs, in numbers. Alone, on a made-up home. */
  weight: boolean;
}

/** The parts of `look`, each a run of its own: keys, dialogs and bars; the pictures and what is large in them; sessions as pages, and the notch. */
export const LOOK_PARTS = ["hands", "pictures", "page"] as const;
export type LookPart = (typeof LOOK_PARTS)[number];
/** Nothing is all of them. A part that nobody knows would look at nothing and pass. */
export function lookPart(value: string | null): LookPart | null {
  if (!value) return null;
  const part = LOOK_PARTS.find((p) => p === value);
  if (!part) throw new Error("look has no part " + value);
  return part;
}

/**
 * TETHER_SMOKE is a comma-separated list. Anything gives the backend round trips; `ui` adds
 * the panels; `claude` adds a claude tab; `hostile` adds the hostile-file checks; `viewer`
 * adds the viewer checks on fixture files; `remote` adds a look at the Remote tab, which
 * loads claude.ai and is therefore never part of plain `ui`.
 *
 * The claude tab starts the real binary under the owner's login unless a stand-in is named,
 * so in `ui` mode it runs only when TETHER_CLAUDE_BIN is set, or when `claude` asks for it.
 */
export function parseModes(value: string, claudeBinSet: boolean): SmokeModes {
  const words = value.split(",").map((w) => w.trim().toLowerCase()).filter(Boolean);
  const ui = words.includes("ui");
  const claude = words.includes("claude") || (ui && claudeBinSet);
  const hostile = words.includes("hostile");
  const viewer = words.includes("viewer");
  const remote = words.includes("remote");
  return { ui: ui || claude || hostile || viewer || remote, claude, hostile, viewer, remote, look: words.includes("look"), weight: words.includes("weight") };
}

/** Lines Tether or the tab's wrapper script print when the program did not start or has ended. */
const CLAUDE_FAILED = [
  /Could not start \w+/,
  /\[process exited[^\]]*\]/,
  /killed by signal/,
  /claude not found on \S+/,
  /the session's folder no longer exists/,
  /terminal error: /,
];

export type ClaudeVerdict = { state: "up" } | { state: "waiting" } | { state: "failed"; why: string };

/**
 * What the screen of a Claude tab says. `mark` is text that only the started program prints
 * (the stand-in's banner); without one, any output from a tab that is still running counts.
 * The word "claude" alone proves nothing: Tether's own error lines contain it.
 */
export function claudeScreenVerdict(screen: string, running: boolean, mark: string | null): ClaudeVerdict {
  for (const re of CLAUDE_FAILED) {
    const m = re.exec(screen);
    if (m) return { state: "failed", why: m[0] };
  }
  if (!running) return { state: "failed", why: "the tab's process is not running" };
  if (mark) return screen.includes(mark) ? { state: "up" } : { state: "waiting" };
  return screen.trim().length > 0 ? { state: "up" } : { state: "waiting" };
}

export type EditorVerdict = { ok: true; detail: string } | { ok: false; why: string };

/**
 * What an editor tab shows. `message` is the text of an error card in the tab (null when there
 * is none), `text` the text of its preview or editor, `expected` a string from the opened file.
 */
export function editorVerdict(message: string | null, text: string, expected: string | null): EditorVerdict {
  if (message !== null) return { ok: false, why: "the tab shows an error: " + message.trim().slice(0, 200) };
  const shown = text.trim();
  if (expected) {
    return shown.includes(expected)
      ? { ok: true, detail: "shows " + JSON.stringify(expected) }
      : { ok: false, why: "the tab does not show " + JSON.stringify(expected) + "; it shows: " + shown.slice(0, 120) };
  }
  return shown.length > 0 ? { ok: true, detail: shown.length + " chars" } : { ok: false, why: "the tab is empty" };
}

export interface Box { left: number; top: number; right: number; bottom: number }

/** The part of an element that is left when every box around it has cut it; null when nothing is. */
export function leftOf(el: Box, around: Box[]): Box | null {
  const b = { left: el.left, top: el.top, right: el.right, bottom: el.bottom };
  for (const a of around) {
    b.left = Math.max(b.left, a.left);
    b.top = Math.max(b.top, a.top);
    b.right = Math.min(b.right, a.right);
    b.bottom = Math.min(b.bottom, a.bottom);
  }
  return b.right > b.left && b.bottom > b.top ? b : null;
}

/** The first non-empty lines of a terminal screen, for the log. */
export function gist(screen: string, lines = 4): string {
  return screen
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean)
    .slice(0, lines)
    .join(" | ")
    .slice(0, 300);
}

/** What the page inside an HTML preview reported about the files it tried to load. */
export interface PreviewReport { ran: boolean; inside: string; outside: string }

/**
 * An HTML preview runs the page's scripts and loads files from the page's own folder, and
 * nothing from anywhere else on the disk.
 */
export function previewVerdict(r: PreviewReport | null): { ok: true } | { ok: false; why: string } {
  if (!r || !r.ran) return { ok: false, why: "the page's script did not run or did not report" };
  if (r.inside !== "loaded") return { ok: false, why: "a file beside the page did not load (" + r.inside + ")" };
  if (r.outside !== "blocked") return { ok: false, why: "a file outside the page's folder was not refused (" + r.outside + ")" };
  return { ok: true };
}

/** What a project's own page reported: its script, a picture beside it, the network, WebRTC, Tether's window. */
export interface OwnPageReport { ran: boolean; inside: string; network: string; peers: string; parent: string }

/**
 * A project's own page runs its scripts and loads the files of its folder. It reaches neither the
 * network nor the window around it, leads its frame to no other file, and opens nothing by itself.
 */
export function pageVerdict(r: OwnPageReport | null, seen: { escaped: boolean; opened: number; sandbox: string | null; tab: string; line: string }): { ok: true } | { ok: false; why: string } {
  if (!r || !r.ran) return { ok: false, why: "the page's script did not run or did not report" };
  if (r.inside !== "loaded") return { ok: false, why: "a file beside the page did not load (" + r.inside + ")" };
  if (r.network !== "blocked") return { ok: false, why: "the page's policy did not refuse the network (" + r.network + ")" };
  if (r.peers !== "closed") return { ok: false, why: "the page can connect past its policy with WebRTC (" + r.peers + ")" };
  if (r.parent !== "closed") return { ok: false, why: "the page could reach the window around it (" + r.parent + ")" };
  if (seen.sandbox !== "allow-scripts") return { ok: false, why: "the frame's sandbox is " + JSON.stringify(seen.sandbox) };
  if (seen.escaped) return { ok: false, why: "the page led its frame to another file, which ran" };
  if (seen.opened !== 0) return { ok: false, why: "a click made by the page's script opened " + seen.opened + " tabs" };
  if (seen.tab !== "proj dashboard") return { ok: false, why: "the tab is called " + JSON.stringify(seen.tab) };
  if (!seen.line.includes("The notes changed")) return { ok: false, why: "nothing says that the notes are newer: " + JSON.stringify(seen.line) };
  return { ok: true };
}
