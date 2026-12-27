// What the settings have, in one list: "Go to anything" finds it here, a test compares it with what the window had
// before, and the window run looks for each of them. No page in here, so that it can be tested as a table.
import type { Tier } from "../drive/pure";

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
  /** It is also found by these words. */
  also?: string;
}

export const ENTRIES = {
  theme: { part: "look", name: "Theme", level: "never", also: "light dark system colours" },
  size: { part: "look", name: "Text size", level: "never", also: "larger smaller zoom" },
  apart: { part: "look", name: "Terminal and files", level: "never", also: "text size larger smaller" },
  contrast: { part: "look", name: "More contrast", level: "never", command: true },
  "terminal-dark": { part: "look", name: "Terminal always dark", level: "never", command: true },
  "colours-before": { part: "look", name: "Colours of before", level: "never", command: true },
  "cursor-blinks": { part: "look", name: "Cursor blinks", level: "never", command: true },
  calm: { part: "look", name: "Nothing moves", level: "never", command: true },
  keys: { part: "keys", name: "All keys", level: "free", also: "shortcuts keyboard" },
  phone: { part: "attention", name: "Your phone", level: "never", command: true, mac: true },
  messages: { part: "attention", name: "The last messages", level: "never", also: "errors notes" },
  calls: { part: "attention", name: "A session that calls you", level: "free", mac: true, also: "aloud voice sound" },
  pages: { part: "sessions", name: "Sessions as pages", level: "never", command: true },
  archive: { part: "sessions", name: "Archive inactive sessions", level: "never", also: "days weeks" },
  sorted: { part: "sessions", name: "Keep tabs sorted by use", level: "never", also: "order terminals" },
  switch: { part: "sessions", name: "Switch at a limit", level: "never", also: "combination accounts usage" },
  accounts: { part: "accounts", name: "Your accounts", level: "each", also: "log in remote control remove" },
  "account-add": { part: "accounts", name: "Add an account", level: "each", also: "config folder log in" },
  machines: { part: "machines", name: "Your machines", level: "each", also: "paired ssh remove devices" },
  "machine-add": { part: "machines", name: "Add a machine", level: "each", command: true },
  connections: { part: "machines", name: "Check the connections", level: "never", command: true },
  "same-settings": { part: "machines", name: "Same settings on my machines", level: "never", command: true },
  apps: { part: "apps", name: "Your apps", level: "never", also: "buttons web mail calendar sidebar" },
  project: { part: "apps", name: "Buttons of the project in front", level: "never", also: "links dev server address" },
  version: { part: "about", name: "Version", level: "free" },
  updates: { part: "about", name: "Check for updates", level: "never", also: "new version" },
} as const satisfies Record<string, Entry>;
export type EntryId = keyof typeof ENTRIES;
export const ENTRY_IDS = Object.keys(ENTRIES) as EntryId[];

/** Those of one part, or of all, that there are on this system. */
export const entries = (mac: boolean, part?: SettingsPart): (Entry & { id: EntryId })[] =>
  ENTRY_IDS.map((id): Entry & { id: EntryId } => ({ id, ...ENTRIES[id] })).filter((e) => (mac || !e.mac) && (!part || e.part === part));
