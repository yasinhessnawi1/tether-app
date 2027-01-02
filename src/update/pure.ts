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
  /** The persona answers, or something written to it was not sent. */
  persona: boolean;
  /** Projects with a right, which ends then. The person would have to give it again. */
  rights: number;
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
  if (m.failed || m.dirty > 0 || m.asking || m.persona || m.rights > 0 || m.fullscreen || !m.here) return false;
  if (m.idleS >= (m.pages ? PAGES_S : IDLE_S)) return true;
  return !m.focused && m.awayS >= (m.pages ? PAGES_S : AWAY_S);
}

/** What a restart by hand would lose, as a question; null: nothing. */
export function restartQuestion(c: { pages: number; rights?: number; persona?: { name: string; answers: boolean; draft: boolean } }): string | null {
  const lines = [
    c.pages > 0 ? "Web pages in tabs load again, so send or save what you are writing there first." : "",
    c.rights ? `What you have given sessions of ${c.rights === 1 ? "a project" : `${c.rights} projects`} to do without you ends, until you give it again.` : "",
    c.persona?.answers ? `${c.persona.name} stops where it is; you can send that message again afterwards.` : "",
    c.persona?.draft ? `What you have written to ${c.persona.name} and not sent will be gone.` : "",
  ].filter(Boolean);
  return lines.length ? "Restart Tether?\n\nYour sessions keep running. " + lines.join(" ") : null;
}

export interface OpenFile { machine: string; path: string; root?: string }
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
    return { files: v.files.map(({ machine, path, root }) => ({ machine, path, ...(typeof root === "string" ? { root } : {}) })), active };
  } catch {
    return none;
  }
}
