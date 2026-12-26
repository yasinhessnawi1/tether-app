// Tether's own settings that can be the same on all of the person's computers: how they are read,
// and how they come out of the storage where they were before. No runtime imports of the app, so
// that the rules can be table-tested.
import { parseButtons, type Button } from "../docs/buttons";
import { ARCHIVE_DAYS_DEFAULT, parseArchiveDays, parseMarks, parseNames, untilText, type ArchiveMark } from "../sessions/pure";
import { webAddress } from "../remote/pure";

export type Theme = "dark" | "light";
export type Kind = "name" | "mark" | "button" | "choice";
/** `value` null takes it away. `quiet`: Tether noted it by itself, so a change of the person elsewhere wins. */
export interface Change { kind: Kind; key: string; value: unknown; quiet?: boolean }
/** One from before there was the file. `at`: when it was decided, where that is known. */
export interface Old { kind: Kind; key: string; value: unknown; at: number | null }
/** As the backend shows them: kind, key, value. */
export type Entries = [kind: string, key: string, value: unknown][];

export interface Mine {
  /** by session id */
  names: Map<string, string>;
  /** by session key */
  marks: Map<string, ArchiveMark>;
  buttons: Button[];
  /** null: as the system has it */
  theme: Theme | null;
  archiveDays: number;
}

const isTheme = (v: unknown): v is Theme => v === "dark" || v === "light";

/** Without halves of characters. The backend refuses them, and with them all that is sent along. */
export const whole = <T>(v: T): T => JSON.parse(JSON.stringify(v), (_, x: unknown) => (typeof x === "string" ? x.replace(/\p{Cs}/gu, "") : x)) as T;

/** What the page kept in its own storage up to version 0.16. Those keys are only read, so an older Tether still finds them. */
export function before(get: (key: string) => string | null): Old[] {
  const one = (kind: Kind, key: string, value: unknown, at: number | null = null): Old => ({ kind, key, value, at });
  const days = get("tether.ses.archiveDays");
  const theme = get("tether.theme");
  return whole([
    ...Object.entries(parseNames(get("tether.ses.names"))).map(([id, name]) => one("name", id, name)),
    ...Object.entries(parseMarks(get("tether.ses.archive"))).map(([key, m]) => one("mark", key, m, Number.isSafeInteger(Math.floor(m.at)) && m.at >= 1 ? Math.floor(m.at) : null)),
    ...Object.entries(parseButtons(get("tether.project.pages"))).flatMap(([place, list]) =>
      list.map(({ id, name, url }, pos) => one("button", id, { name, url, place, pos, repo: null })),
    ),
    ...(days === null ? [] : [one("choice", "archiveDays", parseArchiveDays(days))]),
    ...(isTheme(theme) ? [one("choice", "theme", theme)] : []),
  ]);
}

const id = (e: { kind: string; key: string }) => e.kind + "\n" + e.key;

/** What of the old storage has to be remembered, to see later whether an older Tether changed it. Marks have a time of their own. */
export const remembered = (old: Old[]): string => JSON.stringify(old.filter((o) => o.kind !== "mark").map(({ kind, key, value }) => ({ kind, key, value })));

/** What an older Tether changed while it was back. `was`: from `remembered`; null when nothing was. */
export function changedBefore(was: string | null, old: Old[]): Change[] {
  let had: Change[];
  try {
    const v: unknown = JSON.parse(was ?? "null");
    if (!Array.isArray(v)) return [];
    had = v as Change[];
  } catch {
    return [];
  }
  const now = JSON.parse(remembered(old)) as Change[];
  const values = new Map(had.map((h) => [id(h), JSON.stringify(h.value)]));
  const there = new Set(now.map(id));
  return [...now.filter((n) => values.get(id(n)) !== JSON.stringify(n.value)), ...had.filter((h) => !there.has(id(h))).map((h) => ({ ...h, value: null }))];
}

function readButton(key: string, v: unknown): Button | null {
  const b = (v ?? {}) as Partial<Button>;
  if (![b.name, b.url, b.place].every((x) => typeof x === "string" && x !== "") || webAddress(b.url!) === null) return null;
  return { id: key, name: b.name!, url: b.url!, place: b.place!, pos: typeof b.pos === "number" ? b.pos : 0, repo: typeof b.repo === "string" ? b.repo : null };
}

/** The entries as the page uses them; one that is not what it should be is left out. */
export function read(all: Entries): Mine {
  const mine: Mine = { names: new Map(), marks: new Map(), buttons: [], theme: null, archiveDays: ARCHIVE_DAYS_DEFAULT };
  for (const [kind, key, value] of all) {
    if (kind === "name" && typeof value === "string" && value) mine.names.set(key, value);
    else if (kind === "mark") {
      const m = value as Partial<ArchiveMark> | null;
      if (m && (m.to === "archive" || m.to === "keep") && typeof m.at === "number") mine.marks.set(key, { to: m.to, at: m.at });
    } else if (kind === "button") {
      const b = readButton(key, value);
      if (b) mine.buttons.push(b);
    } else if (kind === "choice" && key === "theme" && isTheme(value)) mine.theme = value;
    else if (kind === "choice" && key === "archiveDays" && typeof value === "number") mine.archiveDays = parseArchiveDays(String(value));
  }
  return mine;
}

/** The entries with the changes made. */
export function changed(all: Entries, changes: Change[]): Entries {
  const out = new Map(all.map((e) => [e[0] + "\n" + e[1], e]));
  for (const c of changes) {
    if (c.value === null) out.delete(id(c));
    else out.set(id(c), [c.kind, c.key, c.value]);
  }
  return [...out.values()];
}

/** Equal for the same settings, in whatever order they come. */
export const signature = (all: Entries): string =>
  all.map(([kind, key, v]) => JSON.stringify([kind, key, v && typeof v === "object" ? Object.entries(v).sort(([a], [b]) => (a < b ? -1 : 1)) : v])).sort().join("\n");

export interface OwnMachine { machine: string; name: string; state: "together" | "waits" | "old" | "away" | "server" | "oneWay" | "new"; why: string; at: number }
export interface OwnAbout {
  on: boolean;
  machines: OwnMachine[];
  /** computers that share, while this one does not */
  asking: string[];
  /** the person does not want to hear of those */
  declined: boolean;
  /** how many of each kind leave this computer */
  counts: Record<Kind, number>;
  /** ids of the buttons that stay here: their address seems to hold a key */
  held: string[];
}

/** The buttons that go to other computers. What an ssh machine has stays, and so do those `held`. */
export const goingButtons = (all: readonly Button[], held: readonly string[]): Button[] =>
  all.filter((b) => /^(local|peer:[^|]*)\|/.test(b.place) && !held.includes(b.id));

/** Where sharing with a machine stands. Without a yes here nobody has been asked. */
export function stateText(m: OwnMachine, on: boolean, now: number): string {
  if (m.state === "server") return "a server: gets nothing";
  if (m.state === "oneWay") return "gets nothing from here: only one of the two may control the other. Pair them again to change that.";
  if (!on) return "can take part";
  switch (m.state) {
    case "together": return "the same, " + untilText(m.at, now);
    case "waits": return "waits for your yes there: Same Settings… in the menu Devices";
    case "old": return "needs a newer Tether";
    case "away": return (m.why || "not reachable.").replace(/[^.]$/, "$&.") + " It catches up when it is back.";
    default: return "not asked yet";
  }
}

/** "PC shares its settings." */
export const askingText = (names: string[]): string =>
  names.length === 1 ? names[0] + " shares its settings." : names.slice(0, -1).join(", ") + " and " + names[names.length - 1] + " share their settings.";
