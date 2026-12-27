// What the settings have, in one list: "Go to anything" finds it here, a test compares it with what the window had
// before, and the window run looks for each of them. No page in here, so that it can be tested as a table.
import type { Tier } from "../drive/pure";
import table from "./table.json";

export const PARTS = {
  look: "Look",
  keys: "Keys",
  attention: "Attention",
  sessions: "Sessions",
  accounts: "Accounts",
  machines: "Machines",
  apps: "Apps",
  about: "About",
} as const;
export type SettingsPart = keyof typeof PARTS;
export const PART_IDS = Object.keys(PARTS) as SettingsPart[];

/** How the terminal and another device call one setting, where it is kept and what it can be. */
export interface Choice {
  word: string;
  /** Where one entry has more than one. */
  name?: string;
  /** "choice" can be the same on all computers, "here" stays on this one, "config" is in Tether's other file, "service" also changes how the system starts Tether. */
  at: [home: string, key: string];
  usual: string;
  /** The word for it, how it is kept, how it is said. */
  to: [word: string, value: unknown, text: string][];
  /** Also a server without a window has it. */
  everywhere?: true;
  /** Changed on the device itself only. */
  near?: true;
  /** What another computer is asked before it changes to this. */
  ask?: Record<string, string>;
}

interface Entry {
  part: SettingsPart;
  name: string;
  /**
   * What a session may do with it here. It can open the settings itself, and in a dialog of its own nobody is asked
   * about filling in a field. So all that counts at once is the person's alone; what a session could change before
   * it still can, where that was, or here by a button that asks each time.
   */
  level: Tier;
  /** "Go to anything" has it already, as something to do. */
  command?: true;
  /** Only a Mac has it. */
  mac?: true;
  notMac?: true;
  /** It is also found by these words. */
  also?: string;
  /** What `tether settings` can change. */
  set?: Choice[];
  /** What it only shows: all that gives rights or lets somebody in, and what is no choice. */
  show?: { word: string; where: string; everywhere?: true };
}

export type EntryId = keyof typeof table;
/** One table for the window, for `tether settings` and for other devices: src-tauri/src/settings.rs reads it too. */
export const ENTRIES = table as unknown as Record<EntryId, Entry>;
export const ENTRY_IDS = Object.keys(table) as EntryId[];

/** Those of one part, or of all, that there are on this system. */
export const entries = (mac: boolean, part?: SettingsPart): (Entry & { id: EntryId })[] =>
  ENTRY_IDS.map((id): Entry & { id: EntryId } => ({ id, ...ENTRIES[id] })).filter((e) => (mac ? !e.notMac : !e.mac) && (!part || e.part === part));
