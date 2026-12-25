// When a new version may take over by itself. Without page or backend, so it can be table-tested.

export interface Moment {
  /** Files with unsaved edits. */
  dirty: number;
  /** It tried before and could not take over: only a click tries again. */
  failed: boolean;
  /** A question is on screen. */
  asking: boolean;
  /** Web pages in tabs: they load again, and a text not sent yet would be lost. */
  pages: number;
  focused: boolean;
  fullscreen: boolean;
  /** On the Space (virtual desktop) in front. A window that opens again always lands there. */
  here: boolean;
  /** Seconds since anybody touched this computer. */
  idleS: number;
  /** Seconds since the window was last used. */
  awayS: number;
}

const AWAY_S = 3 * 60;
const IDLE_S = 5 * 60;
/** With web pages open: mail and chat pages save a draft long before that. */
const PAGES_S = 30 * 60;

export function mayRestart(m: Moment): boolean {
  if (m.failed || m.dirty > 0 || m.asking || m.fullscreen || !m.here) return false;
  if (m.idleS >= (m.pages ? PAGES_S : IDLE_S)) return true;
  return !m.focused && m.awayS >= (m.pages ? PAGES_S : AWAY_S);
}

export interface OpenFile { machine: string; path: string }
export interface Reopen { files: OpenFile[]; active: number }

/** What the version before left for this one; anything odd opens nothing. */
export function parseReopen(raw: string | null): Reopen {
  const none: Reopen = { files: [], active: -1 };
  if (!raw) return none;
  try {
    const v = JSON.parse(raw) as { files?: unknown; active?: unknown };
    if (!v || !Array.isArray(v.files)) return none;
    const ok = (f: unknown): f is OpenFile =>
      !!f && typeof (f as OpenFile).machine === "string" && typeof (f as OpenFile).path === "string" && (f as OpenFile).path !== "";
    if (!v.files.every(ok)) return none;
    const active = typeof v.active === "number" && v.files[v.active] ? v.active : v.files.length - 1;
    return { files: v.files.map(({ machine, path }) => ({ machine, path })), active };
  } catch {
    return none;
  }
}
