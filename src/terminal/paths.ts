// Cheap path helpers for the terminal: finding file paths in a line of output,
// resolving them against a working folder, and shell-escaping dropped paths.
// Import-free so the matcher can be table-tested.

export interface PathHit {
  index: number;   // start offset in the line (UTF-16 units)
  length: number;  // length of the matched text (including the line suffix)
  path: string;    // the path as written (without the line suffix)
  line?: number;
}

export interface FindPathsOptions {
  /**
   * Link bare relative, ./ and ../ paths too. Off for shell tabs: nothing tells us the
   * shell's current folder, so a relative path would resolve against the wrong one.
   */
  relative?: boolean;
  /** The programs run on Windows and write `C:\\a\\b.ts` and `src\\b.ts`. */
  windows?: boolean;
}

// One path character: letters, digits and combining marks of any script (macOS stores
// decomposed names), plus the usual punctuation.
const C = "[\\p{L}\\p{N}\\p{M}_@+\\-.~]";
// Part of a segment: a character, or a closed bracket group such as [id] or (group).
// Unclosed brackets end the path, so "Edit(src/x.ts)" still yields src/x.ts.
const PART = "(?:" + C + "|\\[" + C + "+\\]|\\(" + C + "+\\))";
// A run with at least one slash, then an optional :line[:col] or (line[,col]).
const TOKEN = new RegExp(PART + "*(?:\\/" + PART + "*)+(?::\\d+(?::\\d+)?|\\(\\d+(?:,\\d+)?\\))?", "gu");
const WINDOWS_TOKEN = new RegExp("(?:(?<![\\p{L}\\p{N}])[A-Za-z]:(?=\\/))?" + TOKEN.source, "gu");
const COLON_SUFFIX = /:(\d+)(?::\d+)?$/;
const PAREN_SUFFIX = /\((\d+)(?:,\d+)?\)$/;
const HAS_EXT = /\.\p{L}[\p{L}\p{N}]{0,7}$/u;
const DIFF_LINE = /^(?:--- |\+\+\+ |diff --git )/;
// Files that are commonly written without an extension.
const BARE_NAMES = new Set(["Makefile", "Dockerfile", "LICENSE", "README", "CHANGELOG", "Gemfile", "Rakefile", "Procfile", "Justfile"]);

export function findPaths(text: string, opts: FindPathsOptions = {}): PathHit[] {
  const relative = opts.relative !== false;
  const hits: PathHit[] = [];
  // One character for one, so that every offset stays.
  if (opts.windows) text = text.replace(/\\/g, "/");
  if (text.length < 3 || text.indexOf("/") < 0) return hits;
  const token = opts.windows ? WINDOWS_TOKEN : TOKEN;
  const diff = DIFF_LINE.test(text);
  token.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = token.exec(text)) !== null) {
    let raw = m[0];
    let index = m.index;
    const prev = index > 0 ? text[index - 1] : "";
    // URLs (scheme://host/...) and things glued to a preceding word are not files.
    if (prev === ":" || prev === "\\" || prev === "#" || prev === "?" || prev === "&" || prev === "%") continue;
    if (raw.startsWith("//")) continue;

    // "@src/main.ts" is a mention of src/main.ts; "a/src/x" in a diff header is src/x.
    if (raw.startsWith("@")) {
      raw = raw.slice(1);
      index += 1;
    } else if (diff && (raw.startsWith("a/") || raw.startsWith("b/"))) {
      raw = raw.slice(2);
      index += 2;
    }

    let line: number | undefined;
    let path = raw;
    const lm = COLON_SUFFIX.exec(raw) ?? PAREN_SUFFIX.exec(raw);
    if (lm) {
      line = parseInt(lm[1], 10);
      path = raw.slice(0, lm.index);
    } else {
      // trailing sentence punctuation is not part of the path
      const trimmed = raw.replace(/[.,:]+$/, "");
      if (trimmed.length !== raw.length) {
        raw = trimmed;
        path = trimmed;
      }
    }
    if (path.length < 3) continue;
    if (path.includes("//")) continue;

    let ok = false;
    if (opts.windows && /^[A-Za-z]:\//.test(path)) {
      ok = path.length > 3;
    } else if (path.startsWith("/")) {
      // absolute: need at least two segments so "/help" style words are left alone
      ok = path.replace(/\/+$/, "").indexOf("/", 1) > 0;
    } else if (path.startsWith("~")) {
      ok = path.startsWith("~/") && path.length > 2;
    } else if (!relative) {
      ok = false;
    } else if (path.startsWith("./") || path.startsWith("../")) {
      ok = true;
    } else {
      // bare relative path: must look like a file and start with a word that has a letter
      const segs = path.split("/");
      ok =
        (HAS_EXT.test(path) || BARE_NAMES.has(segs[segs.length - 1])) &&
        /^[\p{L}\p{N}_.]/u.test(path) &&
        /\p{L}/u.test(segs[0]);
    }
    if (!ok) continue;
    hits.push({ index, length: raw.length, path, line });
  }
  return hits;
}

const ABSOLUTE = /^(?:[A-Za-z]:)?\//;

export function normalizePath(p: string): string {
  const root = /^(?:[A-Za-z]:)?\//.exec(p)?.[0] ?? "";
  const out: string[] = [];
  for (const seg of p.slice(root.length).split("/")) {
    if (!seg || seg === ".") continue;
    if (seg === "..") {
      if (out.length && out[out.length - 1] !== "..") out.pop();
      else if (!root) out.push("..");
      continue;
    }
    out.push(seg);
  }
  return root + out.join("/");
}

export function resolvePath(path: string, cwd: string, home: string | null): string | null {
  if (ABSOLUTE.test(path)) return normalizePath(path);
  if (path.startsWith("~/")) {
    if (!home) return null;
    return normalizePath(home.replace(/\/+$/, "") + "/" + path.slice(2));
  }
  const base = cwd && ABSOLUTE.test(cwd) ? cwd : home ?? "/";
  return normalizePath(base.replace(/\/+$/, "") + "/" + path);
}

/** As one word for the shell. PowerShell takes each of the curly quotes for a quote too, and doubles them all. */
export function shellEscape(p: string, windows = false): string {
  if (windows) return /^[\w:.\/\\][\w:.\/\\-]*$/.test(p) ? p : "'" + p.replace(/['\u2018-\u201B]/g, "$&$&") + "'";
  if (p === "") return "''";
  if (/^[\w@%+=:,.\/~-]+$/.test(p)) return p;
  return "'" + p.replace(/'/g, "'\\''") + "'";
}

/**
 * C0, DEL and C1 characters. Text typed into a PTY is keystrokes, not shell source: a 0x03
 * inside quotes still aborts the line, so a file name that has one is never typed.
 */
export function hasControlChars(s: string): boolean {
  return /[\x00-\x1f\x7f-\x9f]/.test(s);
}

/** Dropped text keeps its tabs and line breaks; every other control character goes. */
export function stripControlChars(s: string): string {
  return s.replace(/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/g, "");
}

export function decodeBase64(data: string): Uint8Array {
  const bin = atob(data);
  const len = bin.length;
  const bytes = new Uint8Array(len);
  for (let i = 0; i < len; i++) bytes[i] = bin.charCodeAt(i);
  return bytes;
}
