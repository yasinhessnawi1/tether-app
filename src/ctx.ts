// CONTRACT FILE -- shared app context, created in main.ts and passed to every module.
import type { PtyInfo, SessionInfo } from "./api";
import type { CommandId } from "./commands";
import type { Kind, Notice } from "./ui/messages-pure";
import type { EntryId, SettingsPart } from "./settings/pure";
import type { Doing } from "./ui/signs";
import type { FromTab } from "./waits/pure";

export interface Workspace { machine: string; root: string; }

export interface NewSessionOpts {
  machine: string;
  envConfigDir: string | null;
  cwd: string;
  title?: string;
  args?: string[];
  /** Leave the file tree where it is (the login tab runs in the home folder). */
  keepWorkspace?: boolean;
  /** Account name, shown as the tab's subtitle. */
  profileName?: string;
  /** Its program ended, or its tab was closed. Called once. */
  onExit?(): void;
}

export interface ConfirmOpts { title?: string; okLabel?: string; cancelLabel?: string; kind?: "info" | "warning" | "error"; }
export interface PickPathOpts { title?: string; defaultPath?: string; filters?: { name: string; extensions: string[] }[]; }
/** "folder" and "file" pick something that exists; "save" asks where to write. */
export type PickPathKind = "folder" | "file" | "save";

export interface Choice { id: string; label: string; primary?: boolean; /** It ends or loses something: its button is red. */ fatal?: boolean; }
export interface ChooseOpts { title?: string; choices: Choice[]; cancelLabel?: string; }

/** A message in place of the file tree, with buttons. */
export interface FileNotice { text: string; actions: { id: string; label: string; run(): void }[]; }

/** `state` in the program's own terms; `since` when it began, in ms, or 0 when that is not known. `news`: nobody has looked since it stopped. */
export interface TabSays { state: string | null; since: number; news: boolean; /** something of it runs in the background */ beside: boolean }

/** Answers for confirm, choose and pickPath in a smoke run, where nobody can click a dialog. */
export interface DialogScript {
  confirm?(text: string, opts: ConfirmOpts): boolean | Promise<boolean>;
  /** The id of the choice to take, or null for cancel. */
  choose?(text: string, opts: ChooseOpts): string | null | Promise<string | null>;
  pickPath?(kind: PickPathKind, opts: PickPathOpts): string | null | Promise<string | null>;
}

/**
 * A page in a tab: one of claude.ai under an account, or with `site` any web page of a project or an
 * app, which has its own sign-ins (`configDir` is empty then). `url` is where it is, or will start;
 * `home` is the address of the button that opened it.
 */
export interface PageInfo { id: string; configDir: string; name: string; url: string; title: string; site?: string; home?: string; }

export interface AppEvents {
  /** Bring an account's page to the front, or open one. `fresh`: always a new tab. Without a `url`, any page of the account will do. */
  "page-open": { configDir: string; name: string; url?: string; fresh?: boolean; site?: string };
  /** The page tab in front; null when a terminal is, or nothing. */
  "page-active": PageInfo | null;
  /** The person closed a page tab. */
  "page-closed": PageInfo;
  /** Where the page in front is now (told again and again). */
  "page-url": { page: PageInfo; url: string };
  /** Send the page in front somewhere on claude.ai. */
  "page-go": string;
  workspace: Workspace;            // the file tree root changed
  /** Ask the sessions panel to refresh; `accounts` also asks claude for the login states again (costly). */
  /** The person wants to name the session of this Claude tab. */
  "rename-tab": string;
  "rename-session": SessionInfo;
  /** The Claude in a tab ended and nobody wanted that; `sure` false when it may have been wanted, `unseen` when its machine could not be reached then, `line` when the one of ssh broke. */
  "tab-broke": { key: string; worked: boolean; sure: boolean; unseen: boolean; line: boolean };
  "sessions-changed": { accounts: boolean; /** Only those of this one. */ machine?: string } | null;
  /** What each running session on this Mac uses, by process id, in bytes. */
  memory: Record<string, number>;
  "active-session": SessionInfo | null;
  "editor-tabs": number;           // number of open editor tabs (0 => main.ts collapses the editor pane)
  theme: "dark" | "light";
  /** The tab in front says something else, or others are news now; also of the terminals. */
  "front-says": void;
  /** Others need the person than before. */
  "needs-you": void;
  /** A tab of a session says something new of itself, see tabSays. */
  "tab-says": void;
  /** What the menu bar can do, or has a tick at, may be something else now. */
  "menu-moved": void;
  /** What the settings show is something else now: the apps, the buttons of the project, what is shared with other machines. */
  "choices-moved": void;
  /** Terminal, files and web pages have another size of text. */
  "text-size": void;
  /** The Claude tab in front, by its key; null when a web page is, the persona, or nothing. */
  "tab-front": string | null;
  /** The terminals of the sessions that the person has put aside with Later. */
  "tabs-aside": string[];
  /** The program of a Claude tab does something else now, or is another one. */
  "tab-told": string;
  /** The page of a Claude tab is in front and says this of its session; null: it is not in front any more, or does not know. */
  "talk-says": { key: string; says: Doing | null };
  "tab-gone": string;
  /** Show this session's claude.ai page: in its account's Remote view when that is set up, else the browser. */
  /** Show a Claude artifact in the Remote view of the account that can see it. */
  "artifact-open": { url: string };
  "remote-open": { session: SessionInfo; bridgeSessionId: string };
}

export interface AppCtx {
  /** Open/focus a Claude terminal tab for this session and point the file tree at its cwd. */
  openSession(s: SessionInfo): void;
  /** The same, and then as a page. Where pages are off the person is asked first. */
  showPage(s: SessionInfo): Promise<void>;
  /**
   * Ends a session that runs under Tether, here or on a paired machine; asks first unless `agreed`.
   * About one that runs outside Tether it always asks. True once it runs no more.
   */
  endSession(s: SessionInfo, agreed?: boolean): Promise<boolean>;
  /** The tabs of running sessions show the names the person gave them. */
  nameTabs(all: SessionInfo[]): void;
  /** What the tab of a running session here says of it, sooner than the registry; null without a tab. */
  tabSays(s: SessionInfo): TabSays | null;
  /** The tabs whose program says that it waits, or that something broke. */
  asking(): FromTab[];
  /** Opens the settings at this part, or at this entry. */
  settings(at?: SettingsPart | EntryId): void;
  /** As its line in the menu bar does it. */
  command(id: CommandId): void;
  /** Claude's own `/cd`, typed into the session's tab; the person presses Enter. */
  moveSession(s: SessionInfo, dir: string): Promise<void>;
  /** Types a task into the prompt of a session, opened first if need be; the person presses Enter. False when it does not
   *  stand there: the person has heard why, and it is in the clipboard. Whoever gave it keeps it. */
  handTask(s: SessionInfo, text: string): Promise<boolean>;
  /** The Claude tab in front: its machine, and its session once that is known. Null when none is. */
  inFront(): { machine: string; session: SessionInfo | null } | null;
  /** The result closes its tab without asking, which ends it. */
  newSession(o: NewSessionOpts): () => void;
  /** `root`: the folder that a web page opened from another one belongs to, see ViewerHost. */
  openFile(machine: string, path: string, opts?: { line?: number; root?: string }): void;
  /** `command` is typed into the new shell and run. */
  openShell(machine: string, cwd: string, command?: string, key?: string): void;
  /** Is the terminal opened under this `key` still running? */
  hasShell(key: string): boolean;
  /** Close it without asking; what runs in it stops. */
  closeShell(key: string): void;
  /** Show a terminal that already runs on a machine, whoever opened it. */
  showTerminal(machine: string, info: PtyInfo): Promise<void>;
  /** Brings the tab of this terminal to the front. False when it has none here. */
  showTab(pty: string): boolean;
  setWorkspace(ws: Workspace): void;
  getWorkspace(): Workspace | null;
  /** Puts text into the box of the Claude session in front, and sends nothing. Where that cannot be, the person hears why
   *  and finds it in the clipboard. */
  sendToClaude(text: string): void;
  /**
   * In the line for messages. hint: something is missing or cannot be done now. info: a note. error: something
   * failed; it stays until the person closes it, and `seen` is called then.
   */
  toast(msg: string, kind?: Kind, seen?: () => void): void;
  /** What a page or a session has said or tried, its own words in quotes (`quoted`). `from`: which one, for its one place in the list. */
  heard(from: string, msg: string): void;
  /** Something that lasts, with one button, in the same line. Null takes it away. */
  notice(id: string, what: Omit<Notice, "id"> | null): void;
  /** Ask a yes/no question. Every prompt goes through here, so a scenario test can answer it. */
  confirm(text: string, opts?: ConfirmOpts): Promise<boolean>;
  /** Ask to pick one of several actions; resolves with its id, or null when cancelled. */
  choose(text: string, opts: ChooseOpts): Promise<string | null>;
  /** Put a message in place of the file tree (null takes it away). */
  setFileNotice(notice: FileNotice | null): void;
  /** Ask for a path; null when cancelled. */
  pickPath(kind: PickPathKind, opts?: PickPathOpts): Promise<string | null>;
  /** Any number of files; none when cancelled. */
  pickFiles(opts?: PickPathOpts): Promise<string[]>;
  /**
   * Smoke runs only: from now on confirm and pickPath are answered by `script` and no dialog is shown.
   * A question the script does not answer counts as cancelled. With null they are shown again.
   */
  scriptDialogs(script: DialogScript | null): void;
  theme(): "dark" | "light";
  on<K extends keyof AppEvents>(ev: K, cb: (p: AppEvents[K]) => void): () => void;
  emit<K extends keyof AppEvents>(ev: K, p: AppEvents[K]): void;
}

export function createBus(): { on(ev: string, cb: (p: any) => void): () => void; emit(ev: string, p: any): void } {
  const subs = new Map<string, Set<(p: any) => void>>();
  return {
    on(ev, cb) {
      let s = subs.get(ev);
      if (!s) { s = new Set(); subs.set(ev, s); }
      s.add(cb);
      return () => { s!.delete(cb); };
    },
    emit(ev, p) {
      subs.get(ev)?.forEach((cb) => { try { cb(p); } catch (e) { console.error(e); } });
    },
  };
}
