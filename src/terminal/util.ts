// Small pure rules of the terminal tabs. No imports but types, so they can be table-tested.
import type { PtySpec } from "../api";

/**
 * The text of a terminal title that is worth showing on a tab. Programs put a status
 * glyph in front and animate it; without it an animation does not change the tab.
 * Returns "" when the title says nothing (the tab then keeps its own title).
 */
export function cleanTitle(raw: string): string {
  const t = raw
    .replace(/[\x00-\x1f\x7f-\x9f]/g, " ")
    .replace(/^[^\p{L}\p{N}~\/.@"'(\[{$#-]+/u, "")
    .replace(/\s+/g, " ")
    .trim();
  if (/^claude(?: code)?$/i.test(t)) return "";
  // Windows calls every terminal after its program at first: "Administrator: C:\Program Files\PowerShell\7\pwsh.exe".
  if (/^(?:\p{L}+: )?[a-z]:[\\/][^:*?"<>|]*\.(?:exe|cmd|bat|com)$/iu.test(t)) return "";
  return t.length > 120 ? t.slice(0, 120) : t;
}

// `--teleport <id>` brought a cloud session here; a restart resumes the local conversation it became
const TAKES_VALUE = new Set(["--resume", "-r", "--session-id", "--teleport"]);
const RESUMES = new Set(["--resume", "-r", "--continue", "-c", "--session-id"]);

function flagName(arg: string): string {
  const eq = arg.indexOf("=");
  return arg.startsWith("--") && eq > 0 ? arg.slice(0, eq) : arg;
}

/**
 * True when `claude <args>` starts a conversation under an id the caller does not know:
 * a new session, or a fork. Subcommands (`auth login`, `attach <id>`) and plain resumes are not.
 */
export function startsOwnSession(args: readonly string[] | undefined | null): boolean {
  const a = args ?? [];
  if (a.length && !a[0].startsWith("-")) return false;
  const names = a.map(flagName);
  return names.includes("--fork-session") || !names.some((n) => RESUMES.has(n));
}

/** The arguments that bring such a tab back to the conversation it ended with. */
export function resumeArgs(args: readonly string[] | undefined | null, sessionId: string): string[] {
  const rest: string[] = [];
  const a = args ?? [];
  for (let i = 0; i < a.length; i++) {
    if (a[i] === "--") break; // the prompt it began with was said then
    const name = flagName(a[i]);
    if (name === "--fork-session" || name === "--continue" || name === "-c") continue;
    if (TAKES_VALUE.has(name)) {
      // the value is the next argument unless it was written as --flag=value
      if (name === a[i] && i + 1 < a.length && !a[i + 1].startsWith("-")) i++;
      continue;
    }
    rest.push(a[i]);
  }
  return ["--resume", sessionId, ...rest];
}

/**
 * Whether a Claude that ended is brought back: it ran for a while, and nobody ended it. Codes from
 * 128 on are signals: closing, Ctrl+C and a request to end are wanted. Without a code (it was
 * started by an earlier Tether) only one that was working is taken for broken.
 */
export function broke(code: number | null, worked: boolean, ranMs: number): boolean {
  if (ranMs < 60_000) return false;
  return code === null ? worked : code !== 0 && ![129, 130, 143].includes(code);
}

/**
 * The code for a program on another machine that ended while it could not be reached (peer/term.rs).
 * The person may have ended it over there, so it is never brought back without being asked.
 */
export const UNSEEN = -2147483648;

/** Which tab stood in front before Tether started, for as long as the person has not gone anywhere since. */
export class FrontBefore {
  /** The tab that the start itself has put in front. */
  private put: string | null = null;
  constructor(private key: string | null) {}

  placed(front: string | null): void {
    this.put = front;
  }

  /** The person has clicked or typed. */
  moved(): void {
    this.key = null;
  }

  /** Whether the tab `key`, which comes back now, stands in front. `front`: the one there now; `page`: a web page is. */
  takes(key: string, front: string | null, page: boolean): boolean {
    if (page || front !== this.put) this.moved();
    return key === front || key === this.key;
  }
}

export interface SpecLike {
  envConfigDir?: string | null;
  args?: string[];
}

/** Whether two specs for one tab key run the same thing: same account, same arguments. */
export function sameSpec(a: SpecLike, b: SpecLike): boolean {
  if ((a.envConfigDir ?? null) !== (b.envConfigDir ?? null)) return false;
  const x = a.args ?? [];
  const y = b.args ?? [];
  return x.length === y.length && x.every((v, i) => v === y[i]);
}

export type ProgramState = "idle" | "working" | "done" | "blocked" | "error" | "clear";
const STATES: readonly string[] = ["idle", "working", "done", "blocked", "error", "clear"];

export interface ProgramStatus {
  state: ProgramState;
  /** what the program is doing or asks, in its own words: untrusted text */
  msg: string;
}

function base64Text(b64: string): string | null {
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)));
  } catch {
    return null;
  }
}

/** A program status report (OSC 7501), "state=blocked:app=x:msg=<base64>"; null when it is none. */
export function parseStatus(data: string): ProgramStatus | null {
  if (data.length > 4096) return null;
  const f = new Map<string, string>();
  for (const kv of data.split(":")) {
    const eq = kv.indexOf("=");
    if (eq > 0) f.set(kv.slice(0, eq), kv.slice(eq + 1));
  }
  // An agent or a command of its own: what those do is not what the session does.
  if (f.has("id")) return null;
  const state = f.get("state") ?? "";
  if (!STATES.includes(state)) return null;
  const msg = (base64Text(f.get("msg") ?? "") ?? "").replace(/[\x00-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/g, " ").trim();
  return { state: state as ProgramState, msg: msg.length > 200 ? msg.slice(0, 200) + "…" : msg };
}

/** The text of a clipboard write (OSC 52, "c;<base64>"); null for a read request, another selection or an oversized one. */
export function clipboardText(data: string): string | null {
  const semi = data.indexOf(";");
  if (semi < 0 || data.length > 1_400_000) return null;
  const target = data.slice(0, semi);
  const b64 = data.slice(semi + 1);
  if ((target !== "" && !target.includes("c")) || b64 === "?" || b64 === "") return null;
  return base64Text(b64) || null;
}

/** The sign-in page in a terminal hyperlink (OSC 8, "<params>;<uri>"); null for any other link. */
export function signInUrl(data: string): string | null {
  const uri = data.slice(data.indexOf(";") + 1);
  if (uri.length > 4096) return null;
  try {
    const u = new URL(uri);
    const host = /^((www|platform|console)\.)?(claude\.ai|claude\.com|anthropic\.com)$/.test(u.hostname);
    return u.protocol === "https:" && host && !u.port && !u.username && /\/oauth\/(.*\/)?authorize$/.test(u.pathname) ? u.href : null;
  } catch {
    return null;
  }
}

/** The path of a file: link; null for another scheme or one that cannot be read. */
export function fileUriPath(uri: string): string | null {
  const m = /^file:\/\/[^/]*(\/[^?#]*)/i.exec(uri);
  if (!m) return null;
  try {
    return decodeURIComponent(m[1]).replace(/^\/(?=[A-Za-z]:\/)/, "");
  } catch {
    return null;
  }
}

export type Pane = "claude" | "shell";

/** What a page leaves with a terminal, for the page that shows it next. */
export interface TabNote {
  pane: Pane;
  key: string;
  title: string;
  subtitle?: string;
  spec: Omit<PtySpec, "cols" | "rows">;
  extra?: unknown;
  /** The Mac says aloud when it stops, see call.rs. */
  calls?: boolean;
  /** The name of the account a session has moved to by itself, see carry.rs. */
  account?: string;
  /** Its program was exchanged for its page, see talk/mod.rs, and not because of a limit. */
  restarted?: boolean;
}

/**
 * What a tab goes on with when its terminal says what runs there: another program took its place, now
 * or while this page did not look. Null when it is what the tab knows already.
 */
export function runsNow<S extends TabNote["spec"]>(was: S, n: TabNote | null, anew: boolean): { spec: S; moved: boolean } | null {
  if (!n || n.pane !== was.kind) return null;
  const moved = (n.spec.envConfigDir ?? null) !== (was.envConfigDir ?? null);
  // the machine stays: over there it has another name
  return anew || moved ? { spec: { ...was, cwd: n.spec.cwd, envConfigDir: n.spec.envConfigDir, args: n.spec.args }, moved } : null;
}

/** What a tab gets back from the note of its terminal. */
export const keptMeta = (n: TabNote) => ({ key: n.key, title: n.title, subtitle: n.subtitle, calls: n.calls });

export function writeNote(n: TabNote): string {
  return JSON.stringify({ v: 1, ...n });
}

/** For a terminal whose note cannot be read, so that a tab shows and ends it. Null when it belongs to another device. */
export function strayNote(id: string, text: string): TabNote | null {
  const read = (): { title?: unknown; spec?: { machine?: unknown; cwd?: unknown } | null } | null => {
    try {
      return JSON.parse(text);
    } catch {
      return null;
    }
  };
  const was = read();
  const machine = was?.spec?.machine;
  if (!id.startsWith("far-") && typeof machine === "string" && machine.startsWith("peer:")) return null;
  const words = (v: unknown, or: string) => (typeof v === "string" && v ? v : or);
  // Never as a session: nothing is known of what runs in it.
  return { pane: "shell", key: "stray:" + id, title: words(was?.title, "From an earlier Tether"), spec: { kind: "shell", machine: words(machine, "local"), cwd: words(was?.spec?.cwd, "") } };
}

/** Null when it is not a note this build can use: an older or newer Tether may have written it. */
export function readNote(text: string): TabNote | null {
  try {
    const n = JSON.parse(text) as (TabNote & { v?: unknown }) | null;
    const s = n?.spec;
    if (!n || n.v !== 1 || (n.pane !== "claude" && n.pane !== "shell")) return null;
    if (typeof n.key !== "string" || typeof n.title !== "string") return null;
    if (!s || s.kind !== n.pane || typeof s.machine !== "string" || typeof s.cwd !== "string") return null;
    return n;
  } catch {
    return null;
  }
}
