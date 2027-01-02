import { Terminal, type ITheme, type ILink } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { SearchAddon } from "@xterm/addon-search";
import { Unicode11Addon } from "@xterm/addon-unicode11";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { openUrl } from "@tauri-apps/plugin-opener";
import "@xterm/xterm/css/xterm.css";
import { api, type PtyEvent, type PtySpec } from "../api";
import type { AppCtx } from "../ctx";
import { look, textPixels } from "../look";
import { Ground } from "./ground";
import { restHidden } from "./rest";
import { typedNow } from "./typed";
import { Gate, inputPress, keyPress, type At, type Press } from "./gate";
import { keyAction } from "./keys";
import { clipboardText, fileUriPath, parseStatus, signInUrl, UNSEEN, type ProgramStatus } from "./util";
import { isPlain, NOT_PLAIN } from "../unseen";
import { decodeBase64, findPaths, resolvePath, shellEscape, stripControlChars } from "./paths";
import { IS_MAC, IS_WINDOWS, mainKey } from "../platform";
import { icon, type Icon } from "../ui/icons";
import { isAbsolute } from "../dom";

type Author = NonNullable<PtySpec["by"]>;
export type TermSpec = Omit<PtySpec, "cols" | "rows" | "by">;

export interface TermViewHooks {
  /** called whenever the process starts or stops */
  onState?(running: boolean): void;
  /** the terminal title (OSC 0/2) as the program set it */
  onTitle?(title: string): void;
  onBell?(): void;
  /** the program reported what it is doing (OSC 7501) */
  /** `old`: said before this page was there, and only read again now */
  onStatus?(status: ProgramStatus, old: boolean): void;
  /** the process ended by itself (not by dispose) */
  /** `unseen`: on another machine, while it could not be reached. */
  onExit?(code: number | null, unseen: boolean): void;
  /** the child's pid once known, null when it is gone */
  onPid?(pid: number | null): void;
  /** False: it must not start again now. */
  mayStart?(): boolean;
  /** the spec for 'press Enter to restart'; defaults to the one the view was started with */
  restartSpec?(spec: TermSpec): TermSpec;
  /** what runs in the terminal, as its description says; the spec to go on with, null when nothing is new */
  onRuns?(note: string, anew: boolean, spec: TermSpec): TermSpec | null;
  /** what the next page needs to show this terminal again (after a reload or a restart of Tether) */
  note?(spec: TermSpec): string;
  /** where the program stands, for the moment after its tab came to the front */
  stands?(): At;
}

/** Acknowledge parsed output to the backend in batches of this many bytes... */
const ACK_BATCH = 256 * 1024;
/** ...or after this long, so the backend's count returns to 0 when output stops. */
const ACK_IDLE_MS = 50;
/** Between the two size changes that make claude draw its screen anew; over ssh they must not arrive together. */
const NUDGE_MS = 150;
const NUDGE_REMOTE_MS = 700;
/** How many wrapped rows above and below a row are joined when looking for paths. */
const MAX_WRAP_ROWS = 10;

// Modes a process that died uncleanly can leave on: alternate screen (1047, which unlike 1049
// does not restore a cursor saved at 0,0), mouse reporting, focus events, bracketed paste,
// synchronized output, application cursor keys and keypad, hidden cursor, colours, the notice of a new ground.
// Scrollback is kept, which term.reset() would not do.
const MODE_RESET =
  "\x1b[?2031l\x1b[?1047l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?1006l\x1b[?2004l\x1b[?2026l\x1b[?1l\x1b>\x1b[?25h\x1b[0m";

/** One started process: output is acknowledged against its PTY id, also after it is superseded. */
interface Run {
  id: string | null;
  unacked: number;
  timer: number | null;
}

interface Chunk {
  data: string;
  binary: boolean;
}

function cssVar(name: string, on: HTMLElement = document.documentElement): string {
  try {
    return getComputedStyle(on).getPropertyValue(name).trim();
  } catch {
    return "";
  }
}

const HUES = ["Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White"];

type Mode = "dark" | "light";

/** Light or dark for a terminal in `el`, which can stay dark in a light window. */
export function putMode(el: HTMLElement, window: Mode): Mode {
  if (look()["terminal-dark"]) el.dataset.theme = "dark";
  else delete el.dataset.theme;
  return look()["terminal-dark"] ? "dark" : window;
}

/** The colours of a terminal in `el`, as tokens.css has them there now. */
export function buildTheme(el: HTMLElement): ITheme {
  const t: Record<string, string> = {};
  const set = (name: string, token: string) => {
    const value = cssVar(token, el);
    if (value) t[name] = value;
  };
  for (const name of ["background", "cursorAccent"]) set(name, "--bg");
  for (const name of ["foreground", "cursor"]) set(name, "--fg");
  set("selectionBackground", "--t-select");
  for (const hue of HUES) {
    set(hue.toLowerCase(), "--t-" + hue.toLowerCase());
    set("bright" + hue, "--t-bright-" + hue.toLowerCase());
  }
  return t;
}

/** How far the terminal lifts weak colours: Claude picks some for a dark ground. 1 is not at all. */
export function leastContrast(mode: Mode): number {
  const { contrast, colours } = document.documentElement.dataset;
  return contrast === "more" ? 7 : mode === "light" && colours !== "before" ? 4.5 : 1;
}

const homeCache = new Map<string, Promise<string | null>>();
function homeOf(machine: string): Promise<string | null> {
  let p = homeCache.get(machine);
  if (!p) {
    // a failed or empty lookup is not kept: the host may be reachable next time
    p = api.fsHome(machine).then(
      (h) => {
        if (!h) homeCache.delete(machine);
        return h || null;
      },
      () => {
        homeCache.delete(machine);
        return null;
      },
    );
    homeCache.set(machine, p);
  }
  return p;
}

function errText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e && typeof e === "object" && "message" in e) return String((e as { message: unknown }).message);
  try {
    return JSON.stringify(e);
  } catch {
    return String(e);
  }
}

// ------------------------------------------------------------------ drops
//
// With Tauri's native drag-and-drop handler on, WKWebView delivers no HTML5 dragover/drop
// events: every drop arrives as one webview event with a position, and with file paths only
// when the drag came from outside (Finder). What an in-page drag carried is therefore read
// at dragstart, which still fires. With the native handler off the HTML5 listeners in
// wireDrop() do the same job for in-page drags.

const TREE_PATH_TYPE = "application/x-tether-path";
const liveViews = new Set<TermView>();
let dragged: { path: string | null; text: string | null } | null = null;
let dragSeq = 0;
let lastDropAt = 0;
let dropWired = false;

/** True once per drop, in case both the native event and the HTML5 event report it. */
function claimDrop(): boolean {
  const now = Date.now();
  if (now - lastDropAt < 300) return false;
  lastDropAt = now;
  return true;
}

/** What was dropped beside the terminals, for the part of the window that lies there. `paths` are files of this computer. */
export const DROPPED = "tether-dropped";
export interface Dropped { paths: string[]; /** a row of the file tree, or text of the window */ path?: string; text?: string }

function elementAt(x: number, y: number): Element | null {
  // wry reports points although Tauri labels them physical; if that is ever corrected the
  // position falls outside the page on a Retina display and is scaled back here.
  const dpr = window.devicePixelRatio || 1;
  if (dpr !== 1 && (x > window.innerWidth || y > window.innerHeight)) {
    x /= dpr;
    y /= dpr;
  }
  return document.elementFromPoint(x, y);
}

function viewAt(el: Element | null): TermView | null {
  if (!el) return null;
  for (const v of liveViews) if (v.contains(el)) return v;
  return null;
}

function wireNativeDrop(): void {
  if (dropWired) return;
  dropWired = true;
  try {
    document.addEventListener("dragstart", (ev) => {
      dragSeq++;
      const dt = ev.dataTransfer;
      dragged = dt ? { path: dt.getData(TREE_PATH_TYPE) || null, text: dt.getData("text/plain") || null } : null;
    });
    document.addEventListener("dragend", () => {
      // the native drop event comes through IPC and may arrive after dragend
      const seq = dragSeq;
      window.setTimeout(() => {
        if (seq === dragSeq) dragged = null;
      }, 500);
    });
    getCurrentWebview()
      .onDragDropEvent((ev) => {
        const p = ev.payload;
        if (p.type !== "drop") return;
        const el = elementAt(p.position.x, p.position.y);
        const view = viewAt(el);
        if (!el || !claimDrop()) return;
        if (!view) {
          const detail: Dropped = { paths: p.paths, path: dragged?.path ?? undefined, text: dragged?.text ?? undefined };
          el.dispatchEvent(new CustomEvent(DROPPED, { bubbles: true, detail }));
          dragged = null;
          return;
        }
        if (p.paths.length) view.dropPaths(p.paths);
        else if (dragged?.path) view.dropPaths([dragged.path]);
        else if (dragged?.text) view.dropText(dragged.text);
        dragged = null;
      })
      .catch(() => {});
  } catch {
    /* not in a Tauri webview */
  }
}

export class TermView {
  readonly term: Terminal;
  private readonly fit = new FitAddon();
  private readonly search = new SearchAddon();
  private findBar: { el: HTMLElement; input: HTMLInputElement } | null = null;
  private readonly host: HTMLElement;
  private readonly ctx: AppCtx;
  private readonly hooks: TermViewHooks;

  private spec: TermSpec | null = null;
  private id: string | null = null;
  private gen = 0;
  private exited = false;
  private signInFor = -1;
  /** the terminal another device took over: it runs on, and Enter brings it back */
  private takenId: string | null = null;
  private starting = false;
  private disposed = false;

  private outQ: Chunk[] = [];
  private pumping = false;
  private writeErrShown = false;
  /** Old output is being shown again: what it asks the terminal was answered long ago. */
  private replaying = false;

  private sentCols = 0;
  private sentRows = 0;
  private resizeTimer: number | null = null;
  private wasVisible = false;
  /** What was last said of it with ptyLook. */
  private told: { id: string; on: boolean } | null = null;
  private ro: ResizeObserver | null = null;
  private offTheme: (() => void) | null = null;
  private readonly gate = new Gate();
  private readonly ground: Ground;
  private pasteSeen = false;
  /** `code` of a key whose keydown was taken here; its keypress must not type as well */
  private takenKey: string | null = null;
  /** the link under the pointer, and the one a Cmd+press started on */
  private hotLink: (() => void) | null = null;
  private pressedLink: (() => void) | null = null;

  constructor(host: HTMLElement, ctx: AppCtx, hooks: TermViewHooks = {}) {
    this.host = host;
    this.ctx = ctx;
    this.hooks = hooks;

    let mode: Mode = "dark";
    try {
      mode = ctx.theme();
    } catch {
      /* default dark */
    }
    mode = putMode(host.parentElement ?? host, mode);
    this.ground = new Ground(mode);
    const mono = cssVar("--font-mono") || "Menlo, Monaco, monospace";
    // a plain click only focuses the pane; links need Cmd, and wireLinkClicks() opens them
    const openLink = () => {};
    const hover = (_ev: MouseEvent, uri: string) => {
      this.hotLink = () => this.openUri(uri);
    };
    const leave = () => {
      this.hotLink = null;
    };

    this.term = new Terminal({
      // "SF Mono" by name resolves to Menlo in WKWebView; ui-monospace is the real one
      fontFamily: /ui-monospace/.test(mono) ? mono : "ui-monospace, " + mono,
      fontSize: textPixels(),
      // the DOM renderer draws box and block glyphs from the font: taller rows leave gaps
      lineHeight: 1.0,
      cursorBlink: look()["cursor-blinks"],
      scrollback: 5000,
      allowProposedApi: true,
      // Option is a third-level shift: on the Norwegian layout it types @ | \ { } [ ] ~.
      // The key handler turns Option+letter into ESC+letter itself.
      macOptionIsMeta: false,
      // Option+drag selects text while a program has mouse reporting on
      macOptionClickForcesSelection: true,
      // ...and an Option+click must not be turned into arrow keys for the program
      altClickMovesCursor: false,
      // OSC 8 links: without a handler xterm calls confirm() and window.open()
      linkHandler: { activate: openLink, hover, leave, allowNonHttpProtocols: true },
      convertEol: false,
      theme: buildTheme(host),
      minimumContrastRatio: leastContrast(mode),
    });

    this.safe(() => this.term.loadAddon(this.fit));
    this.safe(() => {
      this.term.loadAddon(new Unicode11Addon());
      this.term.unicode.activeVersion = "11";
    });
    this.safe(() => this.term.loadAddon(new WebLinksAddon(openLink, { hover, leave })));
    this.safe(() => this.term.loadAddon(this.search));

    // DOM renderer for every terminal: a WebGL context costs tens of MB per tab, WKWebView
    // keeps at most 16 of them, and one renderer means one cell size (no resize on tab switch).
    this.safe(() => this.term.open(host));
    this.safe(() => restHidden(this.term));
    this.safe(() => this.wireGate());

    this.safe(() => this.wireInput());
    this.safe(() => this.wireKeys());
    this.safe(() => this.wireLinks());
    this.safe(() => this.wireLinkClicks());
    this.safe(() => this.wireReports());
    this.safe(() => this.wireDrop());
    this.safe(() => this.wireResize());
    this.safe(() => {
      this.offTheme = this.ctx.on("theme", (t) => {
        this.applyTheme(t);
        // tokens may settle one frame after the attribute flips
        requestAnimationFrame(() => this.applyTheme(t));
      });
      const offSize = this.ctx.on("text-size", () => this.fitSoon());
      const offTheme = this.offTheme;
      this.offTheme = () => (offTheme(), offSize());
    });
    liveViews.add(this);
    wireNativeDrop();
  }

  // ---------------------------------------------------------------- public

  get running(): boolean {
    return !this.exited && (this.id !== null || this.starting);
  }

  /** Its program is gone, or on another device: only Enter does something here. */
  get ended(): boolean {
    return this.exited || this.takenId !== null;
  }

  isVisible(): boolean {
    return this.host.offsetParent !== null;
  }

  contains(el: Element): boolean {
    return this.host.contains(el);
  }

  /** `say`: the first message, for this start only. `by`: whose the words are that it starts with. */
  start(spec: TermSpec, say: string | null, by: Author): Promise<void> {
    return this.connect(spec, null, say, by);
  }

  /** Nothing runs in it yet; it starts when the person wants it to. */
  stand(spec: TermSpec): void {
    this.spec = spec;
    this.exited = true;
    this.notify();
  }

  /** Show a terminal that already runs, with what it has shown so far. */
  attach(spec: TermSpec, id: string): Promise<void> {
    return this.connect(spec, id);
  }

  /** Take the terminal back: from another device, or from a quit that did not happen. */
  reattach(): void {
    const id = this.ptyId;
    if (id && this.spec) void this.connect(this.spec, id);
  }

  get ptyId(): string | null {
    return this.id ?? this.takenId;
  }

  get taken(): boolean {
    return this.takenId !== null;
  }

  /** Something the next page needs to know has changed. */
  renote(): void {
    if (this.id && this.spec) api.ptyNote(this.id, this.note(this.spec)).catch(() => {});
  }

  private note(spec: TermSpec): string {
    try {
      return this.hooks.note?.(spec) ?? "";
    } catch {
      return "";
    }
  }

  private async connect(spec: TermSpec, attachTo: string | null, say: string | null = null, by?: Author): Promise<void> {
    if (this.disposed) return;
    this.spec = spec;
    const gen = ++this.gen;
    this.exited = false;
    this.starting = true;
    this.replaying = attachTo !== null;
    this.id = null;
    this.takenId = null;
    this.writeErrShown = false;
    this.ground.forget();
    this.notify();

    let cols = 100;
    let rows = 30;
    try {
      if (attachTo !== null) {
        this.term.reset(); // the replay brings its own size
      } else if (this.isVisible()) {
        this.fit.fit();
        cols = this.term.cols;
        rows = this.term.rows;
      } else {
        this.term.resize(cols, rows);
      }
    } catch {
      /* keep fallback */
    }
    if (!(cols >= 2) || !(rows >= 1)) {
      cols = 100;
      rows = 30;
    }

    const run: Run = { id: null, unacked: 0, timer: null };
    /** Said before the replay came: that another machine is not reachable yet. */
    let said = false;
    let replayed = false;
    const onEvent = (e: PtyEvent) => {
      if (e.kind === "data" || e.kind === "replay") {
        let bytes: Uint8Array;
        try {
          bytes = decodeBase64(e.data);
        } catch (err) {
          if (gen === this.gen && !this.disposed) this.writeError("terminal error: " + errText(err));
          return;
        }
        const n = bytes.length;
        // Output of a superseded process is dropped, but still acknowledged: the backend
        // stops reading a PTY whose unacknowledged bytes pile up.
        if (gen !== this.gen || this.disposed) {
          this.ack(run, n);
          return;
        }
        try {
          if (e.kind === "replay") {
            // One in mid-life follows a lost connection. Written, not reset(): it must stay in order.
            if (!this.replaying || said) this.term.write("\x1bc");
            said = false;
            replayed = true;
            this.replaying = true;
            this.term.resize(e.cols, e.rows);
            this.sentCols = e.cols;
            this.sentRows = e.rows;
          }
          if (e.kind === "data" && attachTo !== null && !replayed) said = true;
          this.term.write(bytes, () => {
            this.ack(run, n);
            if (e.kind === "replay" && gen === this.gen && !this.disposed) this.replayed();
          });
        } catch (err) {
          this.ack(run, n);
          this.writeError("terminal error: " + errText(err));
        }
      } else if (e.kind === "exit") {
        if (gen !== this.gen || this.disposed) return;
        this.safe(() => this.onExit(e.code));
      } else if (e.kind === "runs") {
        if (gen !== this.gen || this.disposed) return;
        this.safe(() => this.runs(e.note, e.anew));
      } else if (e.kind === "taken") {
        if (gen !== this.gen || this.disposed) return;
        this.takenId = this.id ?? attachTo;
        this.id = null;
        this.outQ = [];
        this.term.write(MODE_RESET + "\r\n\x1b[2m[shown on another device now - press Enter to bring it back here]\x1b[0m\r\n");
        this.notify();
      }
    };

    let id: string;
    try {
      if (attachTo === null) {
        id = await api.ptyOpen({ ...spec, ...(say ? { args: [...(spec.args ?? []), "--", say] } : {}), by, cols, rows }, this.note(spec), onEvent);
      } else {
        await api.ptyAttach(attachTo, onEvent);
        id = attachTo;
      }
    } catch (e) {
      if (gen !== this.gen || this.disposed) return;
      this.starting = false;
      this.replaying = false;
      this.exited = true;
      this.outQ = [];
      this.writeError("Could not start " + (spec.kind === "claude" ? "claude" : "shell") + ": " + errText(e));
      this.term.write("\x1b[2m[press Enter to retry, or close the tab]\x1b[0m\r\n");
      this.notify();
      return;
    }

    run.id = id;
    this.flushAck(run);
    if (gen !== this.gen || this.disposed) {
      // superseded while opening: do not leak the process
      api.ptyKill(id).catch(() => {});
      return;
    }
    this.starting = false;
    if (this.exited) {
      this.notify();
      return;
    }
    this.id = id;
    this.tellLook();
    if (attachTo === null) {
      this.sentCols = cols;
      this.sentRows = rows;
    }
    this.notify();
    this.askPid(id);
    if (this.spec !== spec) this.renote();
    void this.pump();
    this.doFit();
    if (attachTo !== null && !this.replaying) this.nudge();
  }

  private askPid(id: string): void {
    if (!this.hooks.onPid) return;
    api.ptyPid(id).then(
      (pid) => {
        if (this.id === id && !this.disposed && typeof pid === "number") this.safe(() => this.hooks.onPid?.(pid));
      },
      () => {},
    );
  }

  /** Another program may run in the terminal than the one this view knows. */
  private runs(note: string, anew: boolean): void {
    const spec = this.spec && this.hooks.onRuns?.(note, anew, this.spec);
    if (!spec) return;
    this.spec = spec;
    if (!this.id) return; // connect() does the rest once it has the id
    this.askPid(this.id);
    this.renote();
  }

  /** The old output is on screen. */
  private replayed(): void {
    this.replaying = false;
    this.tell(this.ground.again());
    this.doFit();
    if (this.id) this.nudge(); // else connect() does it once it has the id
  }

  /**
   * claude draws its screen for the size it knows. A row less and back makes it draw
   * everything anew, whatever the kept output did or did not hold.
   */
  private nudge(): void {
    const id = this.id;
    if (!id || this.exited || this.spec?.kind !== "claude" || this.sentRows < 3) return;
    api.ptyResize(id, this.sentCols, this.sentRows - 1).catch(() => {});
    window.setTimeout(
      () => {
        if (this.id === id && !this.disposed) api.ptyResize(id, this.sentCols, this.sentRows).catch(() => {});
      },
      this.spec.machine === "local" ? NUDGE_MS : NUDGE_REMOTE_MS,
    );
  }

  /** Type text into the PTY as if the user had typed it. */
  sendText(text: string): void {
    if (!text || this.disposed || this.exited || this.takenId) return;
    this.enqueue(text, false);
  }

  /** Another machine shows it by its folder. */
  private get onWindows(): boolean {
    return /^[A-Za-z]:[\\/]/.test(this.spec?.cwd ?? "") || (IS_WINDOWS && this.spec?.machine === "local");
  }

  /** Paths dropped on this terminal: typed shell-quoted, as a real terminal does. */
  dropPaths(paths: string[]): void {
    if (this.disposed || !this.running || !paths.length) return;
    // checked before quoting: quotes do not stop a control character from acting as a key
    if (!paths.every(isPlain)) {
      this.safe(() => this.ctx.toast(NOT_PLAIN, "hint"));
      return;
    }
    this.sendText(paths.map((p) => shellEscape(p, this.onWindows)).join(" ") + " ");
    this.focus();
  }

  /** Text dropped on this terminal: pasted as it is (bracketed when the program asks for it). */
  dropText(raw: string): void {
    if (this.disposed || !this.running) return;
    const text = stripControlChars(raw);
    if (text) this.safe(() => this.term.paste(text));
    this.focus();
  }

  /** The person looks at this terminal: it no longer counts in the Dock badge. */
  markSeen(): void {
    if (this.id) api.ptySeen(this.id).catch(() => {});
  }

  focus(): void {
    this.safe(() => this.term.focus());
  }

  /** Another session was in front until now: for a moment not every key counts, see gate.ts. */
  cameToFront(): void {
    this.gate.changed(performance.now());
  }

  /** It listens in a moment only. */
  get careful(): boolean {
    return this.gate.careful(this.stands(), performance.now());
  }

  private stands(): At {
    return this.hooks.stands?.() ?? "rest";
  }

  /** Call when the view becomes the visible one. */
  show(focus = true): void {
    requestAnimationFrame(() => {
      if (this.disposed) return;
      this.wasVisible = this.isVisible();
      this.tellLook();
      this.doFit();
      this.safe(() => this.term.refresh(0, Math.max(0, this.term.rows - 1)));
      if (focus) this.focus();
    });
  }

  /** Ends the program. One that another device has taken over runs on, unless `end`. */
  dispose(end = false): void {
    if (this.disposed) return;
    this.disposed = true;
    this.gen++;
    liveViews.delete(this);
    if (this.resizeTimer !== null) clearTimeout(this.resizeTimer);
    this.safe(() => this.ro?.disconnect());
    this.safe(() => this.offTheme?.());
    const id = this.id;
    this.id = null;
    const kill = id ?? (end ? this.takenId : null);
    if (kill) api.ptyKill(kill).catch(() => {});
    else if (this.takenId) api.ptyLetGo(this.takenId).catch(() => {});
    this.safe(() => this.term.dispose());
  }

  // --------------------------------------------------------------- find

  /** The find bar over this terminal's output, scrollback included. Escape closes it. */
  openFind(): void {
    if (this.disposed) return;
    if (!this.findBar) {
      const input = document.createElement("input");
      input.type = "search";
      input.className = "term-find-input";
      input.placeholder = "Find";
      input.spellcheck = false;
      input.setAttribute("aria-label", "Find in terminal");
      const btn = (of: Icon, title: string, run: () => void) => {
        const b = document.createElement("button");
        b.type = "button";
        b.className = "term-find-btn";
        b.append(icon(of));
        b.title = title;
        b.setAttribute("aria-label", title);
        b.addEventListener("mousedown", (e) => e.preventDefault()); // keep the input focused
        b.addEventListener("click", run);
        return b;
      };
      const el = document.createElement("div");
      el.className = "term-find";
      el.append(
        input,
        btn("up", "Previous match (Shift+Enter)", () => this.findStep(false)),
        btn("down", "Next match (Enter)", () => this.findStep(true)),
        btn("x", "Close (Escape)", () => this.closeFind()),
      );
      input.addEventListener("input", () => this.findStep(true, true));
      input.addEventListener("keydown", (e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          this.findStep(!e.shiftKey);
        } else if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          this.closeFind();
        }
      });
      (this.host.parentElement ?? this.host).appendChild(el);
      this.findBar = { el, input };
    }
    const { el, input } = this.findBar;
    el.style.display = "";
    const sel = this.term.hasSelection() ? this.term.getSelection() : "";
    if (sel && !sel.includes("\n")) input.value = sel;
    input.focus();
    input.select();
  }

  private findStep(forward: boolean, incremental = false): void {
    const bar = this.findBar;
    if (!bar) return;
    const q = bar.input.value;
    let found = false;
    this.safe(() => {
      if (!q) {
        this.term.clearSelection();
        return;
      }
      const opts = { caseSensitive: false, incremental };
      found = forward ? this.search.findNext(q, opts) : this.search.findPrevious(q, opts);
    });
    bar.el.classList.toggle("term-find-none", !!q && !found);
  }

  private closeFind(): void {
    if (!this.findBar) return;
    this.findBar.el.style.display = "none";
    this.safe(() => this.search.clearDecorations());
    this.safe(() => this.term.clearSelection());
    this.focus();
  }

  // --------------------------------------------------------------- private

  private safe(fn: () => void): void {
    try {
      fn();
    } catch (e) {
      try {
        console.warn("[terminal]", e);
      } catch {
        /* ignore */
      }
    }
  }

  private notify(): void {
    this.safe(() => this.hooks.onState?.(this.running));
  }

  private writeError(msg: string): void {
    this.safe(() => this.term.write("\r\n\x1b[31m" + msg.replace(/\r?\n/g, "\r\n") + "\x1b[0m\r\n"));
  }

  private ack(run: Run, bytes: number): void {
    run.unacked += bytes;
    if (run.unacked >= ACK_BATCH) {
      this.flushAck(run);
    } else if (run.timer === null) {
      run.timer = window.setTimeout(() => {
        run.timer = null;
        this.flushAck(run);
      }, ACK_IDLE_MS);
    }
  }

  private flushAck(run: Run): void {
    // before the id is known the count simply waits; start() flushes it
    if (!run.id || !run.unacked) return;
    if (run.timer !== null) {
      clearTimeout(run.timer);
      run.timer = null;
    }
    const n = run.unacked;
    run.unacked = 0;
    try {
      // rejects for a PTY that is gone (and until the command is registered): nothing to do
      api.ptyAck(run.id, n).catch(() => {});
    } catch {
      /* ignore */
    }
  }

  private onExit(raw: number | null): void {
    const unseen = raw === UNSEEN;
    const code = unseen ? null : raw;
    this.exited = true;
    this.id = null;
    this.outQ = [];
    this.term.write(
      MODE_RESET +
        "\r\n\x1b[2m[process exited" +
        (code === null || code === undefined ? "" : " with code " + code) +
        " - press Enter to restart, or close the tab]\x1b[0m\r\n",
    );
    this.notify();
    this.safe(() => this.hooks.onPid?.(null));
    this.safe(() => this.hooks.onExit?.(code, unseen));
  }

  /** After its program broke: the same session again, with a word to it if it was working. */
  revive(say: string | null): void {
    if (this.exited) this.restart(say, "nobody");
  }

  /** Started again it goes on with what was said. */
  resumes(): boolean {
    return !!this.spec && (this.hooks.restartSpec?.(this.spec) ?? this.spec).args?.includes("--resume") === true;
  }

  private restart(say: string | null, by: Author): void {
    if (!this.spec || this.disposed || this.starting || this.hooks.mayStart?.() === false) return;
    let spec = this.spec;
    try {
      spec = this.hooks.restartSpec?.(spec) ?? spec;
    } catch {
      /* keep the spec */
    }
    this.term.write("\r\n");
    void this.start(spec, say, by);
  }

  private input(d: string, binary = false): void {
    if (this.disposed || this.replaying) return;
    if (this.takenId) {
      if (d === "\r" || d === "\n" || d === "\r\n") this.reattach();
      return;
    }
    if (this.exited) {
      if (d === "\r" || d === "\n" || d === "\r\n") this.restart(null, "owner");
      return;
    }
    if (this.spec) typedNow(this.spec.machine);
    // before the PTY id is known keystrokes simply wait in the queue
    this.enqueue(d, binary);
  }

  private enqueue(data: string, binary: boolean): void {
    const last = this.outQ[this.outQ.length - 1];
    if (last && last.binary === binary) last.data += data;
    else this.outQ.push({ data, binary });
    void this.pump();
  }

  /**
   * Serialised writes: one invoke at a time so keystroke order is preserved. Text and binary
   * chunks (legacy mouse reports, one char per byte) share the queue and keep their order.
   */
  private async pump(): Promise<void> {
    if (this.pumping || !this.id) return;
    this.pumping = true;
    try {
      while (this.outQ.length && this.id && !this.disposed) {
        const chunk = this.outQ.shift() as Chunk;
        const id: string = this.id;
        try {
          if (chunk.binary) await api.ptyWrite(id, chunk.data, true);
          else await api.ptyWrite(id, chunk.data);
        } catch (e) {
          if (!this.writeErrShown && id === this.id) {
            this.writeErrShown = true;
            this.writeError("write failed: " + errText(e));
          }
        }
      }
    } finally {
      this.pumping = false;
    }
  }

  /**
   * Before xterm sees them. Not where xterm hands on what was typed: its own answers to the program
   * pass there too.
   */
  private wireGate(): void {
    const field = this.term.textarea;
    /** Between the beginning and the end of a composed letter that does not count. */
    let composing = false;
    const lets = (p: Press) => this.gate.lets(p, this.stands(), performance.now());
    const drop = (e: Event, whole = true) => {
      e.stopImmediatePropagation();
      if (whole) e.preventDefault();
    };
    const on = (type: string, take: (e: Event) => void) => this.host.addEventListener(type, take, true);
    on("keydown", (e) => {
      const k = e as KeyboardEvent;
      if (composing) return drop(k, false);
      // The menu of the Mac keeps its keys.
      if (!lets(keyPress(k))) drop(k, !k.metaKey);
    });
    on("beforeinput", (e) => (composing || !lets(inputPress("text", (e as InputEvent).inputType))) && drop(e));
    on("input", (e) => composing && drop(e, false));
    on("paste", (e) => !lets(inputPress("paste")) && drop(e));
    on("compositionstart", (e) => {
      composing = !lets(inputPress("compose"));
      if (composing) drop(e, false);
    });
    on("compositionupdate", (e) => composing && drop(e, false));
    on("compositionend", (e) => {
      if (!composing) return;
      drop(e, false);
      // what it left behind would be typed with the next letter
      window.setTimeout(() => {
        composing = false;
        if (field) field.value = "";
      });
    });
    on("focusout", () => (composing = false));
  }

  private wireInput(): void {
    this.term.onData((d) => this.input(d));
    this.term.onBinary((d) => this.input(d, true));
    this.term.onTitleChange((t) => this.safe(() => this.hooks.onTitle?.(t)));
    this.term.onBell(() => {
      if (!this.replaying) this.safe(() => this.hooks.onBell?.());
    });
  }

  private wireKeys(): void {
    this.host.addEventListener(
      "paste",
      (ev) => {
        this.pasteSeen = true;
        const dt = (ev as ClipboardEvent).clipboardData;
        const image = !!dt && !dt.getData("text/plain") && Array.from(dt.items).some((i) => i.type.startsWith("image/"));
        if (!image || this.spec?.kind !== "claude") return;
        ev.preventDefault();
        ev.stopImmediatePropagation();
        // claude reads the image from this computer's clipboard itself when it gets Ctrl+V, or Alt+V on Windows
        if (this.spec.machine === "local") this.input(IS_WINDOWS ? "\x1bv" : "\x16");
        else this.ctx.toast("Pasting an image into a session on another machine does not work yet.", "hint");
      },
      true,
    );

    this.term.attachCustomKeyEventHandler((ev: KeyboardEvent) => {
      if (ev.type === "keydown") {
        this.takenKey = null;
      } else if (this.takenKey !== null && ev.code === this.takenKey) {
        if (ev.type === "keyup") this.takenKey = null;
        else return false;
      }
      const act = keyAction(ev, {
        kind: this.spec?.kind === "claude" ? "claude" : "shell",
        hasSelection: this.term.hasSelection(),
        mac: IS_MAC,
      });
      switch (act.do) {
        case "pass":
          // also every Cmd shortcut that is not ours: xterm ignores it and the app sees it
          return true;
        case "swallow":
          return false;
        case "send":
          // cancelling the keydown is what keeps the layout's own character from being typed
          ev.preventDefault();
          this.takenKey = ev.code;
          this.input(act.data);
          return false;
        case "copy": {
          const sel = this.term.getSelection();
          ev.preventDefault();
          navigator.clipboard.writeText(sel).catch((e) => this.ctx.toast("Copy failed: " + errText(e), "error"));
          return false;
        }
        case "paste":
          // The native paste event (handled by xterm itself, with bracketed
          // paste) is preferred; if the webview does not deliver one, read the
          // clipboard ourselves.
          this.pasteSeen = false;
          window.setTimeout(() => {
            if (this.pasteSeen || this.disposed) return;
            navigator.clipboard
              .readText()
              .then((t) => {
                if (t && !this.pasteSeen && !this.disposed) this.term.paste(t);
              })
              .catch(() => {});
          }, 120);
          return false;
        case "clear":
          ev.preventDefault();
          this.term.clear();
          return false;
        case "find":
          ev.preventDefault();
          this.openFind();
          return false;
      }
    });
  }

  /**
   * What the program asks or tells the terminal itself. Answers go through the same queue
   * as keystrokes, so they come before xterm's own answer to the query that ends a probe.
   */
  private wireReports(): void {
    const p = this.term.parser;
    // XTVERSION, with the engine's true name: programs then ask for synchronized output,
    // which xterm.js has. xterm.js 6.1 answers this itself; drop the hook with it.
    p.registerCsiHandler({ prefix: ">", final: "q" }, () => {
      this.input("\x1bP>|xterm.js(6.0.0)\x1b\\");
      return true;
    });
    // A sign-in on another machine: its page opens here, where the person and the browser are.
    p.registerOscHandler(8, (d) => {
      const s = this.spec;
      if (this.replaying || !s || s.machine === "local" || s.args?.[0] !== "auth" || s.args[1] !== "login") return false;
      const url = signInUrl(d);
      if (url && this.signInFor !== this.gen) {
        this.signInFor = this.gen; // once per run: the link may be drawn again
        openUrl(url).catch((e) => this.ctx.toast("Could not open the sign-in page: " + errText(e), "error"));
      }
      return false; // it stays a link on screen
    });
    p.registerOscHandler(7501, (d) => {
      if (d === "?") {
        this.input("\x1b]7501;?\x1b\\");
        return true;
      }
      const status = parseStatus(d);
      if (status) this.safe(() => this.hooks.onStatus?.(status, this.replaying));
      return true;
    });
    // Light or dark, for a program that wants to hear of a change. xterm.js knows neither the mode nor the
    // question; it goes on with the other modes that stand in the same sequence.
    for (const final of ["h", "l"]) {
      p.registerCsiHandler({ prefix: "?", final }, (modes) => {
        this.ground.set(modes, final === "h");
        return false;
      });
    }
    p.registerCsiHandler({ prefix: "?", intermediates: "$", final: "p" }, (modes) => this.tell(this.ground.known(modes)));
    p.registerCsiHandler({ prefix: "?", final: "n" }, (what) => this.tell(this.ground.asked(what)));
    p.registerEscHandler({ final: "c" }, () => {
      this.ground.forget();
      return false;
    });
    // Writing only: a request to read the clipboard is never answered.
    p.registerOscHandler(52, (d) => {
      const text = this.replaying ? null : clipboardText(d);
      if (text !== null) {
        api.clipboardWrite(text).then(
          () => this.ctx.toast("Copied by the program in the terminal", "info"),
          (e) => this.ctx.toast("Copy failed: " + errText(e), "error"),
        );
      }
      return true;
    });
  }

  /** True when there was something to say. */
  private tell(answer: string | null): boolean {
    if (answer !== null) this.input(answer);
    return answer !== null;
  }

  private openUri(uri: string): void {
    const path = fileUriPath(uri);
    if (path) void this.openPath(path);
    else if (/^https?:/i.test(uri)) {
      openUrl(uri).catch((e) => this.ctx.toast("Could not open link: " + errText(e), "error"));
    }
  }

  /** Cmd+click on a link opens it here, and the program with the mouse never hears of the click. */
  private wireLinkClicks(): void {
    const take = (ev: MouseEvent) => {
      ev.preventDefault();
      ev.stopImmediatePropagation();
    };
    this.host.addEventListener(
      "mousedown",
      (ev) => {
        this.pressedLink = ev.button === 0 && mainKey(ev) ? this.hotLink : null;
        if (this.pressedLink) take(ev);
      },
      true,
    );
    this.host.addEventListener(
      "mouseup",
      (ev) => {
        const link = this.pressedLink;
        this.pressedLink = null;
        if (!link) return;
        take(ev);
        if (this.hotLink === link) link();
      },
      true,
    );
  }

  private wireLinks(): void {
    this.term.registerLinkProvider({
      provideLinks: (y, callback) => {
        try {
          callback(this.pathLinks(y));
        } catch {
          callback(undefined);
        }
      },
    });
  }

  /** Path links of the (possibly wrapped) line that buffer row `y` (1-based) belongs to. */
  private pathLinks(y: number): ILink[] | undefined {
    const spec = this.spec;
    if (!spec) return undefined;
    const buf = this.term.buffer.active;
    let first = y - 1;
    while (first > 0 && y - 1 - first < MAX_WRAP_ROWS && buf.getLine(first)?.isWrapped) first--;
    let last = y - 1;
    while (last - (y - 1) < MAX_WRAP_ROWS && buf.getLine(last + 1)?.isWrapped) last++;

    // The text is built the way translateToString builds it (an unwritten cell is a space, a
    // wide character is one cell entry of width 2), remembering where each cell's text starts,
    // so that a string offset maps back to the right cell.
    let text = "";
    const cellOff: number[] = [];
    const cellRow: number[] = [];
    const cellCol: number[] = [];
    const cellWidth: number[] = [];
    for (let row = first; row <= last; row++) {
      const line = buf.getLine(row);
      if (!line) return undefined;
      for (let x = 0; x < line.length; ) {
        const cell = line.getCell(x);
        if (!cell) break;
        const width = cell.getWidth() || 1;
        cellOff.push(text.length);
        cellRow.push(row);
        cellCol.push(x);
        cellWidth.push(width);
        text += cell.getChars() || " ";
        x += width;
      }
    }

    // a shell tab's current folder is unknown, so only absolute and ~/ paths are linked there
    const hits = findPaths(text, { relative: spec.kind === "claude", windows: this.onWindows });
    if (!hits.length) return undefined;
    const cellAt = (off: number): number => {
      let lo = 0;
      let hi = cellOff.length - 1;
      while (lo < hi) {
        const mid = (lo + hi + 1) >> 1;
        if (cellOff[mid] <= off) lo = mid;
        else hi = mid - 1;
      }
      return lo;
    };
    return hits.map((hit) => {
      const a = cellAt(hit.index);
      const b = cellAt(hit.index + hit.length - 1);
      return {
        range: {
          start: { x: cellCol[a] + 1, y: cellRow[a] + 1 },
          end: { x: cellCol[b] + cellWidth[b], y: cellRow[b] + 1 },
        },
        text: text.substr(hit.index, hit.length),
        activate: () => {},
        hover: () => {
          this.hotLink = () => void this.openPath(hit.path, hit.line);
        },
        leave: () => {
          this.hotLink = null;
        },
      };
    });
  }

  private async openPath(path: string, line?: number): Promise<void> {
    const spec = this.spec;
    if (!spec) return;
    try {
      let home: string | null = null;
      if (path.startsWith("~/") || !isAbsolute(spec.cwd)) home = await homeOf(spec.machine);
      const abs = resolvePath(path, spec.cwd, home);
      if (!abs) return;
      // The matcher guesses (origin/feat/x.y looks like a file): never open a tab for a
      // path that is not there. If the check itself fails, the viewer reports the problem.
      let exists = true;
      try {
        exists = (await api.fsStat(spec.machine, abs)).exists;
      } catch {
        /* cannot tell */
      }
      if (!exists) {
        this.ctx.toast("No such file: " + path, "hint");
        return;
      }
      this.ctx.openFile(spec.machine, abs, line !== undefined ? { line } : undefined);
    } catch (e) {
      this.safe(() => this.ctx.toast("Could not open " + path + ": " + errText(e), "error"));
    }
  }

  /**
   * HTML5 drops, delivered only while Tauri's native drop handler is off (see the note at
   * wireNativeDrop). A row of the file tree carries TREE_PATH_TYPE and is typed as a quoted
   * path; any other text is pasted unchanged.
   */
  private wireDrop(): void {
    const has = (ev: DragEvent, type: string) => {
      const types = ev.dataTransfer?.types;
      return !!types && Array.prototype.indexOf.call(types, type) >= 0;
    };
    this.host.addEventListener("dragover", (ev) => {
      if (!has(ev, TREE_PATH_TYPE) && !has(ev, "text/plain")) return;
      ev.preventDefault();
      if (ev.dataTransfer) ev.dataTransfer.dropEffect = "copy";
    });
    this.host.addEventListener("drop", (ev) => {
      const tree = has(ev, TREE_PATH_TYPE);
      if (!tree && !has(ev, "text/plain")) return;
      ev.preventDefault();
      ev.stopPropagation();
      const dt = ev.dataTransfer;
      if (!dt || !claimDrop()) return;
      const text = dt.getData("text/plain");
      if (tree) this.dropPaths([dt.getData(TREE_PATH_TYPE) || text]);
      else this.dropText(text);
    });
  }

  private wireResize(): void {
    if (typeof ResizeObserver === "undefined") return;
    this.ro = new ResizeObserver(() => this.fitSoon());
    this.ro.observe(this.host);
  }

  /** Another place or another size of text: both at once are one change for the program. */
  private fitSoon(): void {
    if (this.resizeTimer !== null) clearTimeout(this.resizeTimer);
    this.resizeTimer = window.setTimeout(() => {
      this.resizeTimer = null;
      if (this.disposed) return;
      const vis = this.isVisible();
      this.tellLook();
      if (vis) {
        // Only here: xterm cannot measure letters that are not on screen.
        this.safe(() => this.term.options.fontSize !== textPixels() && (this.term.options.fontSize = textPixels()));
        this.doFit();
        // hidden -> visible
        if (!this.wasVisible) this.safe(() => this.term.refresh(0, Math.max(0, this.term.rows - 1)));
      }
      this.wasVisible = vis;
    }, 60);
  }

  /** A terminal of another machine is told whether it is looked at. */
  private tellLook(): void {
    const id = this.id;
    const on = this.isVisible();
    if (!id || !this.spec || this.spec.machine === "local" || (this.told?.id === id && this.told.on === on)) return;
    this.told = { id, on };
    api.ptyLook(id, on).catch(() => {});
  }

  private doFit(): void {
    // old output is read at the size it was made for
    if (this.disposed || this.replaying || !this.isVisible()) return;
    try {
      this.fit.fit();
    } catch {
      return;
    }
    const cols = this.term.cols;
    const rows = this.term.rows;
    const id = this.id;
    if (id && cols >= 2 && rows >= 1 && (cols !== this.sentCols || rows !== this.sentRows)) {
      this.sentCols = cols;
      this.sentRows = rows;
      api.ptyResize(id, cols, rows).catch((e) => {
        if (id === this.id && !this.writeErrShown) {
          this.writeErrShown = true;
          this.writeError("resize failed: " + errText(e));
        }
      });
    }
  }

  private applyTheme(window: Mode): void {
    if (this.disposed) return;
    this.safe(() => {
      // Asked of the pane: behind another tab WebKit still has the colours of before for what is in it.
      const pane = this.host.parentElement ?? this.host;
      const mode = putMode(pane, window);
      this.term.options.theme = buildTheme(pane);
      this.term.options.minimumContrastRatio = leastContrast(mode);
      this.term.options.cursorBlink = look()["cursor-blinks"];
      this.tell(this.ground.is(mode));
    });
  }
}
