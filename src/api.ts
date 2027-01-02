// CONTRACT FILE -- the only place the frontend talks to the Rust backend.
import type { NotesCarried, NotesShare } from "./notes/pure";
import type { BackAct } from "./talk/back";
import type { Ask } from "./notch/pure";
import type { Pr } from "./prs/pure";
import type { Asks, ListName } from "./talk/lists";
import type { Away, Outcome, Row, Seen } from "./talk/pure";
import type { Memory } from "./memory/pure";
import type { Disk } from "./disk/pure";
import type { SourceNews } from "./source/pure";
import type { Change, Entries, Old, OwnAbout } from "./own/pure";
import type { MenuState } from "./menubar";
import { learnNames } from "./names";
import { oldCopies } from "./oldcopy";
import { IS_WINDOWS } from "./platform";
import { invoke, Channel, convertFileSrc } from "@tauri-apps/api/core";

/** Files that a move replaced, laid out. `unsure`: perhaps in another folder of the project. */
export interface Before {
  path: string;
  files: number;
  unsure?: boolean;
}

export type MachineId = string; // "local", an ssh host alias, or "peer:<key>" for a paired machine

/** One step of the check of the connections. `ok` null: neither good nor bad. */
export interface CheckLine { ok: boolean | null; text: string; help: string | null; }

export interface Machine { id: MachineId; label: string; kind: "local" | "ssh" | "peer"; }

/** What a machine says about itself. `direct`: the connection to it needs no relay; null for this one. */
export interface About { os: string; arch: string; version: string; claude: boolean; direct: boolean | null; }

export type CommandFound = { state: "found" | "other" | "add" | "taken"; at: string } | { state: "line"; line: string; file: string } | { state: "unknown" | "notInstalled" };

/** One setting as a device shows it, which may be older or newer than this one. `to` empty: only shown, with `where` it is done. */
export interface SettingOf { word: string; name: string; part: string; value: string; now: string; to: [word: string, text: string][]; where: string }
export interface SettingsOf { settings: SettingOf[]; changes: { at: number; text: string }[]; note: string }
export interface SettingDone { name: string; before: string; now: string; note: string; ask: string }

export interface UpdateState { version: string; ready: string | null; /** why `ready` could not take over when it tried; without one, what became of a newer one that was taken back */ failed: string | null; focused: boolean; fullscreen: boolean; here: boolean; idleS: number; /** sessions that stand still on a question */ asks: number; /** projects whose sessions may push and deploy: that ends when Tether starts again */ rights: number; }

export interface Paired { machine: MachineId; name: string; controlsMe: boolean; iControl: boolean; }

export interface Profile {
  machine: MachineId;
  name: string;                 // display name, e.g. "Main", "personal"
  configDir: string;            // absolute path of the Claude config dir on that machine
  envConfigDir: string | null;  // value to export as CLAUDE_CONFIG_DIR when running claude for this profile; null = leave it unset
  loggedIn: boolean;
  email: string | null;
  org: string | null;
  plan: string | null;          // "max" | "pro" | "team" | ...
  removable: boolean;           // true only for accounts added in Tether itself
  active: boolean;              // the account that is active in AccountDeck
  remoteControl: boolean;       // Tether starts this account's sessions with Remote Control on (default true)
}

export interface LiveInfo {
  pid: number;
  status: string;
  kind: string;                 // "interactive" | "bg" | ...
  name: string | null;
  jobId: string | null;         // background sessions only: the id `claude attach` takes
  bridgeSessionId: string | null; // the Remote Control session this process hosts (registry), e.g. "session_01…"
  statusAt?: number;            // when `status` last changed, ms since the epoch; an older machine does not say it
}

export interface SessionInfo {
  machine: MachineId;
  profileName: string;
  configDir: string;
  envConfigDir: string | null;
  sessionId: string;
  cwd: string;
  title: string;
  /** Claude's own title, when `title` is a name the person gave in Tether. */
  ownTitle?: string;
  lastPrompt: string | null;
  gitBranch: string | null;
  updatedAt: number;            // ms since epoch
  sizeBytes: number;
  transcriptPath: string;
  live: LiveInfo | null;        // non-null while a claude process owns this session
  reachableFrom: string[];      // config dirs of every profile whose projects folder reaches this transcript
  cwdMissing: boolean;          // the session's folder no longer exists (ssh machines: known from the second scan on)
  /** The live process's Remote Control id, else the transcript's last bridge-session record ("cse_…"). */
  bridgeSessionId: string | null;
  limit: SessionLimit | null;
  /** A program asked Claude (`claude -p`), no person. Missing from machines that do not tell. */
  program?: boolean;
  /** The folder of its project, when that is another one: that of the main checkout, for a worktree. */
  project?: string;
  /** Where the repository comes from, as "host/owner/name". */
  repo?: string;
}

/** The conversation stopped at a usage limit and nothing has been answered since. Compare `resetsAt` with the clock. */
export interface SessionLimit {
  label: string;                // "5-hour limit", "weekly limit", or a model's own
  accountWide: boolean;         // false: one model only
  resetsAt: number | null;      // ms since epoch
  hitAt: number;
  configDir: string | null;     // the limited account, only when that is certain
}

/** A Remote Control session and where it runs (or last ran). */
export interface BridgeEntry {
  bridgeSessionId: string;
  machine: MachineId;
  profileName: string;
  configDir: string;
  envConfigDir: string | null;
  sessionId: string;
  cwd: string;
  pid: number | null;
  live: boolean;
  source: "registry" | "transcript";
  updatedAt: number;
}

/** Pixels of the page; `viewport` is the page's innerHeight, from which the backend finds the title bar's share. */
export interface ViewRect { x: number; y: number; width: number; height: number; viewport: number; }

export interface DirEntry { name: string; path: string; isDir: boolean; size: number; mtime: number; }
/** What a file looked like at one moment; remote stamps have one-second granularity, so compare the size too. */
export interface FileStamp { mtimeMs: number; size: number; }
export interface FileStat extends FileStamp { exists: boolean; }
/** `mtimeMs` and `size` are the stamp to hand back to fsWriteText. `lossy`: not valid UTF-8, must not be saved. */
export interface TextFile extends FileStamp { text: string; truncated: boolean; lossy: boolean; }

/** fsList returns at most this many entries plus one; the extra one means "more entries not shown". */
export const FS_LIST_LIMIT = 5000;

export interface PhoneAbout { bot: string | null; person: string | null; whole: boolean; /** pairs whoever opens it first */ link: string | null; problem: string | null }

/** One thing Claude remembers. `links`: names, also of notes that are not written yet; `indexed`: Claude reads its line at every start. */
export interface MindNote { name: string; path: string; about: string; kind: string; links: string[]; indexed: boolean; made: number; changed: number }
export interface Mind { account: string; projects: { name: string; notes: MindNote[] }[] }

export interface RoomSaid { /** a later one has a higher number */ n: number; /** null: the person */ from: string | null; /** null: everybody */ to: string | null; text: string; at: number; /** the person answers this card of the session */ card?: string }
/** "now": a message wakes a session that rests. "suits": nobody is woken, and it is heard at work. */
export type RoomManner = "now" | "suits";
export interface Room { /** 0: Everyone */ id: number; name: string; purpose: string; /** the session that made it */ by: string | null; manner: RoomManner; closed: boolean; /** terminals, and how much of this room each has not read */ members: [string, number][]; /** the agents have used up their messages here, or all rooms stand still */ waits: boolean; /** one was turned away or would be */ calls: boolean; left: number; /** the number of the last message */ last: number; at: number }
/** Which messages: the newest, or those before or after one. */
export interface RoomPart { before?: number; after?: number; /** only with this in the text or a name */ find?: string }
export interface RoomPage { /** oldest first */ said: RoomSaid[]; more: boolean; /** lines of the file that nobody can read any more */ broken: number }
export type Held = "works" | "asks" | "typed";
export interface RoomShown { members: { tab: string; name: string; unread: number; /** it was told of them */ rung: boolean; /** nothing of it wakes: it hears of it when it works next */ quiet: boolean; /** why it cannot be told about them now */ held: Held | null }[]; /** Everyone first */ rooms: Room[]; /** the person keeps these out */ out: { tab: string; name: string; open: boolean }[]; /** of Everyone: the agents have used up their messages */ waits: boolean; left: number; /** so many they have each time */ most: number; /** an account in the room is close to its limit */ stop: string | null; /** the room could not be read or saved */ problem: string | null; /** those the person is not done with */ ideas: RoomIdea[]; /** of these, the ones whose no has not been read */ unheard: number[] }
/** Something the person typed at "New idea" and offered to sessions in the room, one after the other. */
export interface RoomIdea { id: number; text: string; /** the session that wrote it; null: the person */ by: string | null; asked: { tab: string; name: string }[]; /** whose turn it is, or who has it */ turn: number; stage: "asking" | "taken" | "refused" | "nobody"; /** "" until the one who took it says where it wrote it down */ answer: string }

export interface ShelfAnswer { choice: string | null; comment: string; /** the person did what was asked */ done: boolean; /** the person does not want to answer */ dropped: boolean; at: number }
/** What a session asked and could work without for a while. */
export type AskAnswer = { kind: "allow" } | { kind: "deny" } | { kind: "choose"; answers: Record<string, string> } | { kind: "words"; text: string } | { kind: "way"; way: string; words?: string } | { kind: "form"; content: Record<string, unknown> };

/** Something a session tells the person by itself. All of it is its own words, but for who and where. */
export interface NewsCard {
  uid: number;
  kind: "finished" | "result" | "milestone" | "trouble";
  title: string;
  text: string;
  /** an address, or the whole path of a file on its machine */
  link: string | null;
  project: string;
  by: Shelved["by"];
  at: number;
  /** it was on the person's screen */
  seen: boolean;
  done: boolean;
  /** its session runs in this terminal of its machine */
  tab: string | null;
}
export interface Shelved {
  uid: number;
  /** "Q3" or "O1", counted for each project; "S2" for one that stopped its session */
  id: string;
  kind: "question" | "open";
  ask: string;
  options: { label: string; what: string }[];
  /** one of `options` */
  recommended: number | null;
  because: string;
  more: { problem: string; fix: string; effect: string; pros: string[]; cons: string[]; alternatives: string[]; steps: string[] };
  project: string;
  by: { pid: number; session: string | null; title: string; account: string | null; cwd: string };
  at: number;
  answer: ShelfAnswer | null;
  /** why the session took it back */
  withdrawn: string | null;
  /** the session has read the answer */
  heard: boolean;
  /** its session runs in this terminal now */
  tab: string | null;
  /** why the session cannot be told of the answer now */
  held: Held | null;
}

export interface PtySpec {
  machine: MachineId;
  kind: "claude" | "shell";
  cwd: string;
  envConfigDir?: string | null; // claude only
  args?: string[];              // claude only, e.g. ["--resume", id] | ["auth", "login"] | ["attach", id]
  by?: "owner" | "nobody";      // who says the words after "--" in args; nobody when it is missing
  cols: number;
  rows: number;
}

export type PtyEvent =
  | { kind: "data"; data: string /* base64 of raw bytes */ }
  /** everything a terminal of this size has shown so far; the first event after an attach */
  | { kind: "replay"; data: string; cols: number; rows: number }
  | { kind: "exit"; code: number | null }
  /** another device shows this terminal now; its program runs on */
  | { kind: "taken" }
  /** the description of what runs in it, after a replay; `anew`: it has just taken the place of the program before */
  | { kind: "runs"; note: string; anew: boolean };

/** A terminal that runs without a page: after a reload, or kept from the Tether before this one. */
export interface PtyInfo {
  id: string;
  /** what ptyOpen or ptyNote was given */
  note: string;
  /** a page has it on screen, here or on another device */
  shown: boolean;
  /** of the program, on the machine that runs it; null or missing when that is not told */
  pid?: number | null;
}

const named = (ms: Machine[]): Machine[] => {
  learnNames(ms);
  return ms;
};

/** Which persona: the one above all projects, or the one of a project, its keeper, by the id of the project. */
export type PersonaId = string;

/** Text of a session or a note, and where it comes from. */
export interface Reported { from: string; at: string; text: string; cut: boolean }

export interface PersonaSession {
  /** Its short name, see `PersonaShown.places`. */
  id: string;
  title: string;
  account: string;
  machine: string;
  doing: "works" | "rests" | "rests, with work in the background" | "asks" | "broke off" | "ended" | "not known";
  last_worked: string;
  limit_until?: string;
}

export interface PersonaWait {
  id: string;
  /** The last two stop their session. "open" without a number: a session ended its answer with it. */
  kind: "question" | "open" | "stopping" | "permission";
  /** "Q3" on the shelf of its project. */
  called?: string;
  ask: string;
  since: string;
}

export interface PersonaProject {
  id: string;
  name: string;
  sessions: PersonaSession[];
  more_sessions?: number;
  waits: PersonaWait[];
  more_waits?: number;
  notes?: { id: string; file: string; changed: string; older_than_the_work: boolean; now?: Reported; needs_you?: Reported };
}

/** As a model gets it later, so its names are those of the tool. */
export interface PersonaOverview {
  at: string;
  projects: PersonaProject[];
  accounts: { name: string; five_hour?: number; week?: number; as_of: string }[];
  hidden_projects: number;
  quiet_left_out: number;
  not_reached: string[];
}

/** name: the title of the session, the question, or the file of the note. The first two are what a session says. */
export type PersonaPlace = { name: string } & (
  | { kind: "session"; machine: MachineId; account: string; id: string }
  | { kind: "question"; machine: MachineId; uid: number; at: number }
  | { kind: "stopping"; ask: number; tab: string | null }
  | { kind: "note"; project: string; file: string }
);

/** All that lies in its folders belongs to it. here: on this computer. */
export interface PersonaTick { id: string; name: string; folders: { machine: string; here: boolean; folder: string }[]; open: boolean; seen: number; sessions: number; has_keeper: boolean }
/** One of the row of names. waits: something of its project waits for the person. */
export interface PersonaOne { id: PersonaId; name: string; waits: boolean }
/** Who the keeper of a project would be. sha: of exactly this text. */
export interface PersonaDraft { project: string; name: string; character: { role: string; background: string[]; constraints: string[]; self_facts: string[]; worldview: string[] }; /** What all of them keep to, so Tether adds it. */ shared: string[]; sha: string }

export type RightMark = "test" | "production";
/** Something that lands or goes online. key: how the guard knows it. starts: workflows that a push to this branch starts. wanted: a session wanted it. free: without a mark it goes through all the same. */
export interface RightWay { key: string; kind: "branch" | "workflow" | "script" | "command"; starts: string[]; why: string | null; wanted: boolean; free: boolean; mark: RightMark | null }
export interface RightThrough { at: number; what: string; repo: string; branch: string; commit: string; of: string; folder: string; session: string }
/** What the sessions of a project may do without the person. seen: of exactly this card, for the click. */
export interface RightCard {
  project: string;
  name: string;
  repo: string | null;
  folders: { folder: string; worktree: boolean; elsewhere: boolean }[];
  ways: RightWay[];
  /** The other branches over there. A push to one goes through unless the person marks it. */
  others: string[];
  is: "none" | "given" | "ended";
  since: number | null;
  changed: string[];
  whyNot: string | null;
  through: { last: RightThrough[]; all: number; odd: number; unmarked: string[] };
  gaps: { what: string; suchAs: string[] }[];
  /** Sessions that a persona started and that the guard does not hold as the others. */
  loose: string[];
  seen: string;
  problem: string | null;
}
/** Whether GitHub protects the first branch. part: some may pass it by. */
export interface RightMain { branch: string | null; is: "yes" | "part" | "no" | "unknown" }

export interface PersonaStill { id: string; project: string; name: string; title: string; since: number }

export interface PersonaShown {
  id: PersonaId;
  name: string;
  /** All that can be turned to, the one above all first. */
  everyone: PersonaOne[];
  /** Accounts, a name and a project are chosen. */
  setUp: boolean;
  /** null: its file cannot be read, see `problem`. */
  /** accounts: those with a tick, in the order of the person. */
  bounds: { accounts: string[]; name: string | null; model: string; effort: string; projects_open: string[]; quiet: string[] } | null;
  accounts: { name: string; configDir: string; loggedIn: boolean }[];
  projects: PersonaTick[];
  overview: PersonaOverview;
  still: PersonaStill[];
  /** What the short names stand for, those in its answers too. */
  places: Record<string, PersonaPlace>;
  /** Short names in answers from before this time mean nothing any more. */
  since: number;
  /** The list it keeps with the person, in its order. */
  list: PersonaItem[];
  /** How the person wants it, by what it noted. The newest first. */
  notes: PersonaNote[];
  /** What keepers left for the one above, the newest first. At a keeper only its own. */
  passed: PersonaPassed[];
  /** What was counted on this computer. null at a keeper. */
  counted: PersonaCounted | null;
  /** By project. */
  rights: Record<string, "given" | "ended">;
  /** The switch. */
  on: boolean;
  today: PersonaUsed;
  /** Files that somebody changed since the person agreed to them. */
  changed: PersonaChanged[];
  canStart: boolean;
  whyNot: string | null;
  problem: string | null;
}

/** quote: the whole sentence of the person. text: only what it took from that. days: on so many they said it. */
export interface PersonaNote {
  id: string;
  quote: string;
  text: string;
  project: string | null;
  at: number;
  days: number;
  /** The message under which it was noted. */
  turn: number | null;
  /** In use are "tried", which nobody confirmed, and "kept". old: for 30 days nobody confirmed it. full: others are in
      use instead. closed: its project has no tick. */
  state: "tried" | "kept" | "back" | "old" | "full" | "closed";
}

/** Sums over the last seven days on which something was counted. Numbers only. */
export interface PersonaCounted {
  /** Not stopped by the person. It counts only while `PersonaShown.on` holds too. */
  on: boolean;
  /** The first of these days, "2026-12-22". */
  since: string | null;
  sum: {
    /** Messages of the person, by the mode they were sent in. */
    messages: { default: number; acceptEdits: number; plan: number; auto: number; bypass: number; other: number };
    pushes: number;
    /** Sessions that stood still for a quarter of an hour, and at what. */
    stops: { permission: number; question: number; limit: number; broke: number; tasks: number; unclear: number };
    /** Seconds without the person. */
    away: { fine: number; tight: number; full: number; asleep: number; notKnown: number };
  };
}

/** A note from a keeper to the one above. */
export interface PersonaPassed {
  id: string;
  /** The name of the keeper. The text is what this program says, never the person's word. */
  from: string;
  kind: "needs" | "done" | "doubt";
  text: string;
  at: number;
  /** When it was put before the one above. */
  told: number | null;
  /** False: its project, or one that it names, has no tick. */
  open: boolean;
}

/** A message of the person, cut short. */
export interface PersonaSaid { n: number; at: number; text: string; pasted: number; answer: string | null; /** what the short names in the answer stood for */ names: Record<string, string> }

/** What goes when a message is forgotten, and what stays: transcripts are Claude's own files. */
export interface PersonaGoes { notes: string[]; passed: string[]; items: string[]; closing: boolean; damaged: boolean; transcripts: string[]; in_head: boolean }

/** clicked: the person wrote it, or clicked it. */
export interface PersonaItem { n: number; id: string; text: string; since: string; clicked: boolean; project?: string }

/** By list price, and how many turns were answered. */
export interface PersonaUsed { usd: number; turns: number }

/** `was`: what counts; null: nothing yet. `is`: what stands in the file; null: nothing that can be shown. `sha` is of that. */
export interface PersonaChanged { file: string; was: string | null; is: string | null; sha: string }

/** Only what was typed is the word of the person. */
/** picture: its name in the talk; what it shows when it is sent. */
export type PersonaPart = { typed: string } | { pasted: string } | { picture: string } | { reply: PersonaReply };
/** An earlier message of the talk. words: what was marked of it, when it is sent; place: where that stands, in characters. */
export interface PersonaReply { n: number; at: number; mine: boolean; words?: string; place?: [number, number] }
export type PersonaGiven = { picture: string } | { text: string };

export type PersonaEnd = { end: "answered" } | { end: "stopped" } | { end: "blocked" } | { end: "failed"; why: string } /** begun: an answer or a change was under way, so it is not sent again by itself. */
  | { end: "limit"; until: number | null; begun: boolean };

export interface PersonaTurn {
  n: number;
  at: number;
  /** unknown: it stood in the session, and Tether did not send it, or it arrived changed. */
  speaker: "owner" | "tether" | "unknown";
  parts: PersonaPart[];
  about: string | null;
  /** held: it goes out only at a click, and `end` says why. */
  state: "waits" | "held" | "sent" | "answers" | "over";
  end: PersonaEnd | null;
  /** names: what its short names stood for when it was given. */
  answer: { at: number; text: string; names: Record<string, string> } | null;
  /** What can be read of the answer so far. */
  live: string | null;
  /** Before it went out, the talk went on with another account, or could not. */
  moved: string[];
  /** Its words are held back until the person has decided about the list of what was forgotten. */
  aside: boolean;
}

export type PersonaEvent =
  | { kind: "turn"; turn: PersonaTurn }
  | { kind: "gone"; n: number }
  | { kind: "live"; n: number; text: string }
  | { kind: "today"; today: PersonaUsed }
  /** The list has changed. */
  | { kind: "lookAgain" }
  /** It has started or ended. */
  | { kind: "state" }
  /** All short names, as they are now. */
  | { kind: "places"; places: Record<string, PersonaPlace> };

export interface PersonaState {
  /** slow: it says nothing yet, so it may stand at a question in its terminal. asks: Claude itself asks
      something there. noTools: its tools did not come. */
  state: "asleep" | "starts" | "slow" | "asks" | "noTools" | "works" | "ready";
  /** Words wait for it, or an answer is under way. */
  busy: boolean;
  /** Its terminal, also after it ended by itself. */
  tab: string | null;
  /** Of this talk, by list price. */
  usd: number | null;
  tokens: number | null;
  /** The account it thinks on. */
  account: string | null;
  /** All its accounts are full: until when. Then it goes on by itself. */
  waits: string | null;
  /** Accounts on which Claude asks the person something first. */
  asks: { name: string; configDir: string }[];
  /** Who is awake, of all of them. */
  awake: PersonaId[];
}

export const api = {
  listMachines: () => invoke<Machine[]>("list_machines").then(named),
  machineAbout: (machine: MachineId) => invoke<About>("machine_about", { machine }),
  /** Look for the machine that shows this code; peerAnswer then agrees or not. `known`: paired already, and whether it controls this machine; null: new. */
  peerFind: (code: string) => invoke<{ name: string; server: boolean; known: boolean | null }>("peer_find", { code }),
  peerAnswer: (yes: boolean, bothWays: boolean) => invoke<Machine[]>("peer_answer", { yes, bothWays }).then(named),
  /** A code to show. It comes once other machines can find it, or fails with the reason. */
  peerNewCode: () => invoke<string>("peer_new_code"),
  /** Resolves with the other machine's name once somebody typed the code there. */
  peerWait: () => invoke<string>("peer_wait"),
  peerWithdraw: () => invoke<void>("peer_withdraw"),
  /** What works between this machine and the paired ones, step by step. Takes up to a minute. */
  peerCheck: () => invoke<CheckLine[]>("peer_check"),
  peerList: () => invoke<Paired[]>("peer_list"),
  /** Signs out what was signed in there through Tether, and ends the pairing. `signedIn`: still signed in; null: could not be asked. */
  peerRemove: (machine: MachineId) => invoke<{ told: boolean; signedIn: string[] | null }>("peer_remove", { machine }),
  /** An account is about to be signed in on a paired machine: it is signed out again when Tether leaves. */
  noteSignIn: (machine: MachineId, envConfigDir: string | null) => invoke<void>("note_sign_in", { machine, envConfigDir }),
  addMachine: (host: string) => invoke<Machine[]>("add_machine", { host }),
  removeMachine: (id: string) => invoke<Machine[]>("remove_machine", { id }),
  sshConfigHosts: () => invoke<string[]>("ssh_config_hosts"),
  /** `force` skips the login cache (after a login or logout, and for the Refresh button). */
  listProfiles: (machine: MachineId, force?: boolean) => invoke<Profile[]>("list_profiles", { machine, force }),
  addProfile: (machine: MachineId, configDir: string, name: string) => invoke<void>("add_profile", { machine, configDir, name }),
  removeProfile: (machine: MachineId, configDir: string) => invoke<void>("remove_profile", { machine, configDir }),
  listSessions: (machine: MachineId) => invoke<SessionInfo[]>("list_sessions", { machine }),
  /** What the last scan of this machine left out, e.g. "personal: 327 older sessions not listed". */
  /** Ends the process that runs a session, also one Tether did not start. Only on the person's own yes. */
  sessionEnd: (machine: MachineId, id: string, pid: number) => invoke<void>("session_end", { machine, id, pid }),
  sessionScanNotes: (machine: MachineId) => invoke<string[]>("session_scan_notes", { machine }),
  /** `note` comes back from ptyList, for the page that shows this terminal next. */
  ptyOpen: (spec: PtySpec, note: string, onEvent: (e: PtyEvent) => void): Promise<string> => {
    const ch = new Channel<PtyEvent>();
    ch.onmessage = onEvent;
    return invoke<string>("pty_open", { spec, note, onEvent: ch });
  },
  ptyList: () => invoke<PtyInfo[]>("pty_list"),
  ptyAttach: (id: string, onEvent: (e: PtyEvent) => void): Promise<void> => {
    const ch = new Channel<PtyEvent>();
    ch.onmessage = onEvent;
    return invoke<void>("pty_attach", { id, onEvent: ch });
  },
  /** What runs under Tether on a machine; the ids are that machine's. */
  ptyRunning: (machine: MachineId) => invoke<PtyInfo[]>("pty_running", { machine }),
  /** Terminals of this computer whose program runs, with a tab here or without one. */
  ptyLive: () => invoke<string[]>("pty_live"),
  ptyKillOn: (machine: MachineId, id: string) => invoke<void>("pty_kill_on", { machine, id }),
  /** An id here for a terminal of a paired machine; ptyAttach then shows it. */
  ptyAdopt: (machine: MachineId, id: string, note: string) => invoke<string>("pty_adopt", { machine, id, note }),
  /** The tab closes, the program runs on. */
  ptyLetGo: (id: string) => invoke<void>("pty_let_go", { id }),
  ptyNote: (id: string, note: string) => invoke<void>("pty_note", { id, note }),
  /** `binary`: every char of `data` is one byte (0-255), not text to encode as UTF-8. */
  ptyWrite: (id: string, data: string, binary?: boolean) => invoke<void>("pty_write", { id, data, binary }),
  /** Flow control: `bytes` raw bytes of output have been parsed by the terminal. */
  ptyAck: (id: string, bytes: number) => invoke<void>("pty_ack", { id, bytes }),
  /** Pid of the PTY's child (for an ssh machine: of the local ssh process), or null. */
  ptyPid: (id: string) => invoke<number | null>("pty_pid", { id }),
  /** The person looks at this terminal: it stops counting in the Dock badge. */
  ptySeen: (id: string) => invoke<void>("pty_seen", { id }),
  /** Whether the person has this terminal before them. One on another machine that nobody looks at waits with coming back after a break. */
  ptyLook: (id: string, on: boolean) => invoke<void>("pty_look", { id, on }),
  clipboardWrite: (text: string) => invoke<void>("clipboard_write", { text }),
  ptyResize: (id: string, cols: number, rows: number) => invoke<void>("pty_resize", { id, cols, rows }),
  ptyKill: (id: string) => invoke<void>("pty_kill", { id }),
  /** Does something listen on this port of this computer? */
  localPortOpen: (port: number) => invoke<boolean>("local_port_open", { port }),
  fsHome: (machine: MachineId) => invoke<string>("fs_home", { machine }),
  /** Returns at most `limit + 1` entries (default limit FS_LIST_LIMIT). */
  fsList: (machine: MachineId, path: string, limit?: number) => invoke<DirEntry[]>("fs_list", { machine, path, limit }),
  fsStat: (machine: MachineId, path: string) => invoke<FileStat>("fs_stat", { machine, path }),
  fsReadText: (machine: MachineId, path: string, maxBytes?: number) => invoke<TextFile>("fs_read_text", { machine, path, maxBytes }),
  /**
   * With a stamp, rejects with the string "CHANGED" when the file on disk differs from it or is gone.
   * Resolves with the new stamp, which the caller must keep for its next save.
   */
  fsWriteText: (machine: MachineId, path: string, text: string, expectedMtimeMs?: number, expectedSize?: number) =>
    invoke<FileStamp>("fs_write_text", { machine, path, text, expectedMtimeMs, expectedSize }),
  /** A local file to display; remote files are downloaded into a cache first (refused above `maxBytes`). */
  fsLocalPath: (machine: MachineId, path: string, maxBytes?: number) => invoke<{ path: string; old: number | null }>("fs_local_path", { machine, path, maxBytes }).then((f) => (oldCopies.saw(machine, path, f.old), f.path)),
  /** Stream a remote file to `dest`, a path on this Mac. */
  fsDownload: (machine: MachineId, path: string, dest: string) => invoke<void>("fs_download", { machine, path, dest }),
  /** Rejects with "NO_BROWSER" when there is nothing to print with: no web view that can (a Mac has one) and no Chromium-family browser. */
  exportPdf: (html: string, outPath: string) => invoke<string>("export_pdf", { html, outPath }),
  /** URL usable in <img>/<iframe> for a LOCAL path. */
  fileUrl: (localPath: string) => convertFileSrc(localPath),
  /** The address of a LOCAL PDF for a frame. On Windows it is one that serves nothing else (see index.html). */
  pdfUrl: (localPath: string) => (IS_WINDOWS ? convertFileSrc(localPath, "pdf") : convertFileSrc(localPath)),
  /** Make a session resumable under another account (shares its transcript with that account's config dir). */
  /** Carries a session, and its project, to a paired machine. */
  sessionMove: (request: { from: MachineId; to: MachineId; session: string; transcript: string; dir: string; toDir: string; toConfig: string; project: boolean }) =>
    invoke<{ transcript: string; left: string[]; plain: boolean; replaced: number }>("session_move", { request }),
  /** What the person has not heard yet of sessions that did not come back. Each is said once. */
  /** `lines`: said once. `stands`: tabs over ssh that are not back yet, and why. */
  notBack: () => invoke<{ lines: string[]; stands: { tab: string; note: string; why: string; asks: boolean; starts: boolean; works: boolean }[] }>("not_back"),
  /** Lays the files that the last move replaced in a new folder beside the project. Null: there are none. */
  sessionBefore: (machine: MachineId, dir: string) => invoke<Before | null>("session_before", { machine, dir }),
  switchAccount: (machine: MachineId, transcriptPath: string, toConfigDir: string) =>
    invoke<string>("session_switch_account", { machine, transcriptPath, toConfigDir }),
  log: (level: "info" | "warn" | "error", message: string) => invoke<void>("frontend_log", { level, message }),
  appEnv: (name: string) => invoke<string | null>("app_env", { name }),
  appExit: (code: number) => invoke<void>("app_exit", { code }),
  /** Take on the newest quit request; false when the native question already handles it. */
  appQuitClaim: () => invoke<boolean>("app_quit_claim"),
  /** Quits and leaves the terminals running for the next Tether. Rejects when that failed; then nothing ended. */
  appQuitKeep: () => invoke<void>("app_quit_keep"),
  /** Puts these lines of the menu bar as they are now, and says how all of them stand then. */
  menuShow: (lines: MenuState[]) => invoke<(MenuState & { label: string })[]>("menu_show", { lines }),
  /** The memory these session processes use, with all they started, and the largest programs. */
  memoryLook: (sessions: number[]) => invoke<Memory>("memory_look", { sessions }),
  /** How full the disk with Claude's or Tether's files is; null where that is not known. */
  diskLook: (machine: MachineId) => invoke<Disk | null>("disk_look", { machine }),
  /** News of Claude Code for whoever has the source of Tether here; null for everybody else, who is not even asked for. */
  sourceNews: () => invoke<SourceNews | null>("source_news"),
  /** A fresh copy of the source with a branch for that version. Only on the person's click. Returns its folder. */
  sourceBegin: (version: string) => invoke<string>("source_begin", { version }),
  /** Makes the folder for something new if it is not there. `guide`: how its notes are made. */
  prsList: (repos: string[]) => invoke<{ prs: Pr[]; me: string[]; orgs: string[]; more: boolean; problems: string[] }>("prs_list", { repos }),
  prsMerge: (pr: { account: string; id: string; head: string; base: string; state: string; method: string }) => invoke<void>("prs_merge", { pr }),
  ideaPlace: (folder: string) => invoke<{ fresh: boolean; guide: string }>("idea_place", { folder }),
  /** Writes the guide for a `.docs` into Tether's own folder; says where. */
  ideaGuide: () => invoke<string>("idea_guide"),
  /** Whether a newer version waits on this disk, and what the window and the person are doing. */
  updateState: () => invoke<UpdateState>("update_state"),
  /** Looks now. Resolves with the version that is ready, or null. */
  updateCheck: () => invoke<string | null>("update_check"),
  /** Quits, puts the new version in place and opens it; the terminals run on. Rejects when nothing changed. */
  updateRestart: (front: boolean) => invoke<void>("update_restart", { front }),
  /** This version's page is there: it stays. */
  updateShown: () => invoke<void>("update_shown"),
  /** The Telegram bot that carries Claude's questions; without one everything in it is empty. */
  telegramAbout: () => invoke<PhoneAbout>("telegram_about"),
  /** `whole`: messages say what Claude asks, not only that it asks. */
  telegramSetUp: (token: string, whole: boolean) => invoke<PhoneAbout>("telegram_set_up", { token, whole }),
  telegramShowWhole: (whole: boolean) => invoke<PhoneAbout>("telegram_show_whole", { whole }),
  telegramForget: () => invoke<PhoneAbout>("telegram_forget"),
  /** Tether's own settings, from their file. `old`: what the page kept before; entries that are not in the file yet are taken over. */
  ownOpen: (old: Old[] | null) => invoke<{ all: Entries; damaged: string | null }>("own_open", { old }),
  ownPut: (changes: Change[]) => invoke<void>("own_put", { changes }),
  /** The person's yes or no to the same settings on their computers, for this one. */
  ownShare: (on: boolean) => invoke<void>("own_share", { on }),
  ownAbout: () => invoke<OwnAbout>("own_about"),
  /** The projects whose notes are the same on several devices, and how that stands. */
  notesAbout: () => invoke<NotesShare[]>("notes_about"),
  notesCarried: (folder: string) => invoke<NotesCarried>("notes_carried", { folder }),
  /** `key`: of the project, the same on every device, or the id that it has already. `members`: machine and its folder; none switches it off. */
  notesSet: (key: string, name: string, members: Record<string, string>) => invoke<void>("notes_set", { key, name, members }),
  /** What vanished here all at once: delete it everywhere, or bring it back. */
  notesDecide: (id: string, del: boolean) => invoke<void>("notes_decide", { id, delete: del }),
  /** One that the backend changes, by its words in settings/table.json. `note`: what follows from it. */
  settingsSet: (word: string, to: string) => invoke<SettingDone>("settings_set", { machine: null, word, to, sure: true }),
  /** Those of a paired device, asked now. */
  settingsOf: (machine: MachineId) => invoke<SettingsOf>("settings_of", { machine }),
  /** With `ask` in the answer nothing was changed: the person has to say yes to it first, then `sure`. */
  settingsSetOn: (machine: MachineId, word: string, to: string, sure: boolean) => invoke<SettingDone>("settings_set", { machine, word, to, sure }),
  /** Whether the person's own terminals on this Mac find `tether`. */
  commandLook: () => invoke<CommandFound>("command_look"),
  /** Puts the link. For the person's click alone. */
  commandAdd: () => invoke<CommandFound>("command_add"),
  /** What other computers changed in the settings here, the newest last. */
  settingsChanges: () => invoke<{ at: number; text: string }[]>("settings_changes"),
  /** What Claude remembers on this computer, per account. */
  mindMap: () => invoke<Mind[]>("mind_map"),
  /** The rooms where sessions of different accounts write to each other. Without a room it is Everyone. */
  roomShow: () => invoke<RoomShown>("room_show"),
  roomPage: (id: number, part: RoomPart) => invoke<RoomPage>("room_page", { id, part }),
  roomMake: (name: string, purpose: string, manner: RoomManner) => invoke<number>("room_make", { name, purpose, manner }),
  roomChange: (id: number, purpose: string, manner: RoomManner) => invoke<void>("room_change", { id, purpose, manner }),
  roomClose: (id: number, closed: boolean) => invoke<void>("room_close", { id, closed }),
  /** for good, with all that was said in it */
  roomDelete: (id: number) => invoke<void>("room_delete", { id }),
  roomJoin: (id: number, tab: string) => invoke<void>("room_join", { id, tab }),
  /** Out of Everyone is out of all rooms, and it does not come back by itself. */
  roomLeave: (id: number, tab: string) => invoke<void>("room_leave", { id, tab }),
  roomLetIn: (tab: string, name: string) => invoke<void>("room_let_in", { tab, name }),
  /** Also gives the agents their messages back. `to`: a name; null for everybody. `wake`: also where nobody is woken. */
  roomSay: (id: number, to: string | null, text: string, wake: boolean) => invoke<void>("room_say", { id, to, text, wake }),
  roomGoOn: (id: number) => invoke<void>("room_go_on", { id }),
  roomMost: (most: number) => invoke<void>("room_most", { most }),
  /** the person says that nothing stands at the prompt of this session */
  roomWake: (tab: string) => invoke<void>("room_wake", { tab }),
  /** Offers an idea to these sessions, likeliest first; only after the person's own click. `by`: the session that filled it in. Its number. */
  roomOffer: (text: string, by: string | null, tabs: string[]) => invoke<number>("room_offer", { text, by, tabs }),
  roomIdeaNo: (id: number) => invoke<void>("room_idea_no", { id }),
  /** the person does not want to see this one any more */
  roomIdeaDone: (id: number) => invoke<void>("room_idea_done", { id }),
  /** Newest first. */
  shelfShow: (machine: MachineId) => invoke<{ all: Shelved[]; problem: string | null }>("shelf_step", { machine, what: { do: "show" } }),
  /** `at`: when the question was asked, so that it is this one that is answered. */
  shelfAnswer: (machine: MachineId, uid: number, at: number, answer: Omit<ShelfAnswer, "at">) => invoke<void>("shelf_step", { machine, what: { do: "answer", uid, at, answer } }),
  /** Newest first; `all` is null when it is still as in `known`. */
  newsShow: (machine: MachineId, known: string | null) => invoke<{ rev: string; all: NewsCard[] | null; problem: string | null }>("news_step", { machine, what: { do: "show", known } }),
  newsSeen: (machine: MachineId, cards: { uid: number; at: number }[]) => invoke<void>("news_step", { machine, what: { do: "seen", cards } }),
  newsDone: (machine: MachineId, cards: { uid: number; at: number }[], done: boolean) => invoke<void>("news_step", { machine, what: { do: "done", cards, done } }),
  /** The person's answer to a card, for its session alone. Rejects when that is in no room here. */
  roomReply: (machine: MachineId, tab: string, card: string, text: string) => invoke<void>("room_reply", { machine, tab, card, text }),
  /** Whether sessions are shown as pages. */
  talkOn: () => invoke<boolean>("talk_on"),
  talkSwitch: (on: boolean) => invoke<void>("talk_switch", { on }),
  /** The end of what was said in the session of this terminal. Rejects with the reason when it has no page. */
  talkOpen: (tab: string) => invoke<Seen | Away>("talk_open", { tab }),
  /** What is new since the last look. `has`: the last text that Claude writes now, and how much of it is here. */
  talkLook: (tab: string, has: [number, number] | null) => invoke<Seen | Away>("talk_look", { tab, has }),
  /** What stands before the first row, and whether there is still more. */
  talkPage: (tab: string) => invoke<[Row[], boolean]>("talk_page", { tab }),
  /** A row that was cut, whole. */
  talkRow: (tab: string, row: string) => invoke<Row>("talk_row", { tab, row }),
  /** Says something to the session, for the person who has just pressed for it. `empty`: they have looked,
   *  and nothing stands in Claude's own box. `later`: not while Claude works. `run`: a command may run at
   *  once; true when Claude has named it as none of its own. `pictures`: names from talkPicture. */
  talkSend: (tab: string, message: { text: string; empty: boolean; later: boolean; run?: boolean; pictures?: string[] }) => invoke<Outcome>("talk_send", { tab, message }),
  /** A list for the box, as Claude or its history has it now. Foreign: `lists.ts` looks at it. Rejects with the reason. */
  talkList: (tab: string, what: ListName) => invoke<unknown>("talk_list", { tab, what }),
  /** Steps to another permission mode, only for the person who has just chosen it. The mode it is in then. */
  talkMode: (tab: string, mode: string) => invoke<string>("talk_mode", { tab, mode }),
  /** A digit for a note on Claude's screen. First without `at`: "stands" says that one could go now. Then with the `at` it gave,
   *  once the screen was looked at again. Only for the person who has just pressed it. */
  talkDigit: (tab: string, digit: number, at?: number) => invoke<{ out: Outcome; at: number }>("talk_digit", { tab, digit, at: at ?? null }),
  /** Claude's own dictation. "can": whether the page can use it, "on": turns it on. "hold" lasts as long as the person
   *  speaks; meanwhile "held", "go" (let go) "quiet" (Claude writes nothing down any more) and "unsure" (its lines never said that it does) say how it goes. */
  talkVoice: <T = boolean>(tab: string, act: "can" | "on" | "hold" | "held" | "go" | "quiet" | "unsure") => invoke<T>("talk_voice", { tab, act }),
  /** Tether's own, on a Mac. Its words come with the event tether://dictate. Without "held" it ends after a moment. */
  dictate: (act: "start" | "held" | "stop" | "cancel", id: number) => invoke<void>("dictate", { act, id }),
  /** Lays words at the prompt of a session; the person sends them. Rejects with the reason, and then nothing was written. */
  talkLay: (tab: string, text: string) => invoke<void>("talk_lay", { tab, text }),
  /** Reads, stops or writes to one of what runs beside a session; the last two only for the person who has just pressed.
   *  "stopped" or "told" once Claude has said so. Rejects with the reason. */
  talkPlugin: (tab: string, change: { act: "enable" | "disable" | "update" | "install"; id: string; scope?: string; accept?: Asks }) => invoke<unknown>("talk_plugin", { tab, change }),
  talkTask: (tab: string, id: string, act: { act: "read"; agent?: string } | { act: "stop" } | { act: "tell"; text: string }) => invoke<unknown>("talk_task", { tab, id, act }),
  /** What was handed to Claude and waits there goes at once. */
  talkNow: (tab: string) => invoke<Outcome>("talk_now", { tab }),
  /** Lays a picture (base64) where the session can read it. Its name, for talkSend. */
  /** A file for the session, by its path here or by what was pasted. Where it lies there, or the name of a picture and what it shows. */
  talkFile: (tab: string, what: { path: string } | { name: string; data: string }) => invoke<{ path?: string; picture?: string; data?: string }>("talk_file", { tab, ...what }),
  talkPicture: (tab: string, data: string) => invoke<string>("talk_picture", { tab, data }),
  /** Empties Claude's own box. */
  talkEmpty: (tab: string) => invoke<Outcome>("talk_empty", { tab }),
  talkStop: (tab: string) => invoke<Outcome>("talk_stop", { tab }),
  /** Ends the program of a session that rests and resumes the session with what shows its text live. */
  talkRestart: (tab: string) => invoke<void>("talk_restart", { tab }),
  /** Going back to an earlier message; all but looking only for the person who has just pressed. */
  talkBack: (tab: string, act: BackAct) => invoke<unknown>("talk_back", { tab, act }),
  /** A question beside the talk. Without one: its answer, or null when that has not come yet. */
  talkBeside: (tab: string, id: string, question?: string) => invoke<unknown>("talk_beside", { tab, id, question: question ?? null }),
  /** This session's page is what the person sees: only then the form of a tool server stands on it. */
  talkForms: (tab: string, on: boolean) => invoke<void>("talk_forms", { tab, on }),
  /** What was written in tabs that are gone, see talk/left.ts. */
  talkLeft: () => invoke<unknown>("talk_left"),
  talkLeave: (all: unknown[]) => invoke<void>("talk_leave", { all }),
  talkClose: (tab: string) => invoke<void>("talk_close", { tab }),
  /** Counts why the terminal came up, and the names of what is not known. Never words of a session. */
  talkCount: (why: string, unknown: string[]) => invoke<void>("talk_count", { why, unknown }),
  /** What stops a session on this machine now. */
  askShow: () => invoke<Ask[]>("ask_show"),
  askAnswer: (id: number, answer: AskAnswer) => invoke<void>("ask_answer", { id, answer }),
  /** Rejects when the session has read it already. */
  shelfUndo: (machine: MachineId, uid: number) => invoke<void>("shelf_step", { machine, what: { do: "undo", uid } }),
  /** The person says that nothing stands at the prompt of the session. */
  shelfWake: (machine: MachineId, uid: number) => invoke<void>("shelf_step", { machine, what: { do: "wake", uid } }),
  /** A session of this machine calls the person aloud. Only one with the tick; says what came of it. */
  callSay: (tab: string, text: string) => invoke<string>("call_say", { tab, text }),
  /** What a session of this machine wants of the window; waits for one. False: no terminal of it is open here. */
  driveFetch: (machine: MachineId, waitMs: number) =>
    invoke<{ id: number; tab: string; pid: number; title: string; steps: unknown[] } | null | false>("drive_step", { machine, what: { do: "fetch", waitMs } }),
  /** The window's own page as a PNG in base64; web pages in tabs are not in it. */
  drivePicture: () => invoke<string>("drive_picture"),
  driveDone: (machine: MachineId, id: number, text: string, wrong: boolean) => invoke<void>("drive_step", { machine, what: { do: "done", id, text, wrong } }),
  /** Asks every machine in the list, so it can take some seconds. Starts nothing. */
  personaShow: (id: PersonaId) => invoke<PersonaShown>("persona_show", { id }),
  /** Ticks exactly these projects. */
  personaProjects: (open: string[]) => invoke<void>("persona_projects", { open }),
  personaBounds: (b: { id: PersonaId; accounts: string[]; name: string; model: string; effort: string }) => invoke<void>("persona_bounds", b),
  /** Closes a kind of line that comes by itself, or opens it again. */
  personaQuiet: (kind: "still" | "counting", on: boolean) => invoke<void>("persona_quiet", { kind, on }),
  /** Deletes all that was counted. */
  personaUncount: () => invoke<void>("persona_uncount"),
  /** Only at a click of the person. Rejects with the reason in words. */
  personaStart: (id: PersonaId, cols: number, rows: number) => invoke<void>("persona_start", { id, cols, rows }),
  /** Ends it and starts it anew. Words that wait go on waiting. */
  personaAgain: (id: PersonaId, cols: number, rows: number) => invoke<void>("persona_again", { id, cols, rows }),
  /** Goes to an account on which Claude asks something first. */
  personaAnswer: (id: PersonaId, account: string, cols: number, rows: number) => invoke<void>("persona_answer", { id, account, cols, rows }),
  personaEnd: (id: PersonaId) => invoke<void>("persona_end", { id }),
  /** Quick: it looks nowhere else. */
  personaState: (id: PersonaId) => invoke<PersonaState>("persona_state", { id }),
  /** Shows its terminal here and says which one it is, for the two calls below the next. */
  personaAttach: (id: PersonaId, onEvent: (e: PtyEvent) => void): Promise<string> => {
    const ch = new Channel<PtyEvent>();
    ch.onmessage = onEvent;
    return invoke<string>("persona_attach", { id, onEvent: ch });
  },
  /** Rejects while Claude itself asks nothing. */
  personaWrite: (id: PersonaId, data: string, binary: boolean) => invoke<void>("persona_write", { id, data, binary }),
  personaResize: (tab: string, cols: number, rows: number) => invoke<void>("persona_resize", { tab, cols, rows }),
  personaAck: (tab: string, bytes: number) => invoke<void>("persona_ack", { tab, bytes }),
  /** Says something, and gives the number of the message. One that is asleep starts for it. */
  personaSay: (id: PersonaId, parts: PersonaPart[], about: string | null) => invoke<number>("persona_say", { id, parts, about }),
  /** Takes back what has not gone out. */
  personaUnsay: (id: PersonaId, n: number) => invoke<void>("persona_unsay", { id, n }),
  /** Sends one that was held. */
  personaPicture: (id: PersonaId, name: string) => invoke<string>("persona_picture", { id, name }),
  personaFile: (path: string) => invoke<PersonaGiven>("persona_file", { path }),
  personaSend: (id: PersonaId, n: number) => invoke<void>("persona_send", { id, n }),
  /** Stops the answer under way. */
  personaStop: (id: PersonaId) => invoke<void>("persona_stop", { id }),
  /** "These are my words", about a pasted part. */
  personaWords: (id: PersonaId, n: number, part: number) => invoke<void>("persona_words", { id, n, part }),
  /** The last messages before this one, the oldest first. */
  personaTalk: (id: PersonaId, before: number | null, count: number) => invoke<{ turns: PersonaTurn[]; more: boolean }>("persona_talk", { id, before, count }),
  /** Every change in the talk from now on. Only the last page that asked hears of them. */
  personaWatch: (id: PersonaId, onEvent: (e: PersonaEvent) => void): Promise<void> => {
    const ch = new Channel<PersonaEvent>();
    ch.onmessage = onEvent;
    return invoke<void>("persona_watch", { id, onEvent: ch });
  },
  /** On starts nothing. Off ends it at once. */
  personaSwitch: (on: boolean) => invoke<void>("persona_switch", { on }),
  /** `take`: the file counts from now on; else what counted before is put back. `sha` of what the person saw. */
  personaAccept: (file: string, sha: string, take: boolean) => invoke<void>("persona_accept", { file, sha, take }),
  personaList: (id: PersonaId, op: "add" | "done" | "drop" | "order", items: { id?: string; text?: string; project?: string }[]) => invoke<PersonaItem[]>("persona_list", { id, op, items }),
  /** Its notes, and the messages that have all of these words, the newest first. */
  personaKnown: (id: PersonaId, words: string, before: number | null, count: number) => invoke<{ notes: PersonaNote[]; said: PersonaSaid[]; more: boolean }>("persona_known", { id, words, before, count }),
  personaNote: (id: PersonaId, note: string, what: "keep" | "back" | "use") => invoke<void>("persona_note", { id, note, what }),
  /** Who the keeper of this project would be. Writes nothing. */
  personaRightCard: (project: string) => invoke<RightCard>("persona_right_card", { project }),
  /** Only at the person's own click on that card. */
  personaRightGive: (project: string, seen: string, marks: Record<string, RightMark>) => invoke<void>("persona_right_give", { project, seen, marks }),
  personaRightTake: (project: string) => invoke<void>("persona_right_take", { project }),
  personaRightMain: (repo: string) => invoke<RightMain>("persona_right_main", { repo }),
  personaDraft: (project: string, goal: string) => invoke<PersonaDraft>("persona_draft", { project, goal }),
  /** Only at the click of the person, with the sum of what they read. */
  personaBirth: (project: string, goal: string, sha: string) => invoke<PersonaId>("persona_birth", { project, goal, sha }),
  personaLeave: (id: PersonaId) => invoke<void>("persona_leave", { id }),
  /** What would go with this message. Changes nothing. */
  personaGoes: (id: PersonaId, n: number) => invoke<PersonaGoes>("persona_goes", { id, n }),
  /** `at`: when it was said, so that it is the one the person saw. */
  personaForget: (id: PersonaId, n: number, at: number) => invoke<PersonaGoes>("persona_forget", { id, n, at }),
  personaForgetNote: (id: PersonaId, note: string) => invoke<void>("persona_forget_note", { id, note }),
  /** Ends Claude's conversation. The next message begins a new one. */
  personaAnew: (id: PersonaId) => invoke<void>("persona_anew", { id }),
  /** Remote Control ids of this machine's sessions: registry files and transcript records. */
  bridgeMap: (machine: MachineId) => invoke<BridgeEntry[]>("bridge_map", { machine }),
  /** Remote Control for the sessions Tether starts under this account (Tether's own settings). */
  setRemoteControl: (machine: MachineId, envConfigDir: string | null, on: boolean) =>
    invoke<void>("set_remote_control", { machine, envConfigDir, on }),
  /** Accounts of a machine (config folders) between which its sessions may switch by themselves at a limit. The machine acts on them itself. */
  switchSets: (machine: MachineId) => invoke<string[][]>("switch_sets", { machine }),
  setSwitchSets: (machine: MachineId, sets: string[][]) => invoke<void>("set_switch_sets", { machine, sets }),
  /** Show a tab's claude.ai view over `rect`, creating it on `url` the first time. Resolves with its label. */
  remoteViewShow: (account: string, tab: string, url: string, rect: ViewRect) => invoke<string>("remote_view_show", { account, tab, url, rect }),
  remoteViewPlace: (account: string, tab: string, rect: ViewRect) => invoke<void>("remote_view_place", { account, tab, rect }),
  /** Hides them all; they stay loaded. */
  /** `had`: this page has the keyboard already, see remote_view.rs. */
  remoteViewHide: (had: boolean) => invoke<void>("remote_view_hide", { had }),
  remoteViewClose: (account: string, tab: string) => invoke<void>("remote_view_close", { account, tab }),
  /** The view's current URL, or null when the tab has no view yet. */
  remoteViewUrl: (account: string, tab: string) => invoke<string | null>("remote_view_url", { account, tab }),
  /** Its page larger or smaller; 1 is the page's own size. */
  remoteViewZoom: (account: string, tab: string, size: number) => invoke<void>("remote_view_zoom", { account, tab, size }),
  remoteViewNavigate: (account: string, tab: string, url: string) => invoke<void>("remote_view_navigate", { account, tab, url }),
};
