// What the dialog about a project's notes says. No page in here.
export interface NotesMet { state: "together" | "coming" | "away" | "old" | "off"; why: string; at: number; left: number; leftBytes: number }
export interface NotesDevice { machine: string; name: string; folder: string; can: boolean; met: NotesMet | null }
export interface NotesShare {
  id: string;
  name: string;
  /** of the project, on this computer */
  folder: string;
  notes: number;
  bytes: number;
  devices: NotesDevice[];
  /** vanished here all at once: the person is asked */
  gone: string[];
  /** look like keys, or have a name that other devices cannot have */
  stay: string[];
  /** second versions of notes that were changed on two devices */
  both: string[];
  /** note and reason: could not be written here */
  stuck: [string, string][];
  wrong: string;
}
/** How they travel without Tether. */
export type NotesCarried = "project" | "own" | "no";

export const sizeText = (n: number): string => (n < 1e6 ? Math.max(n ? 1 : 0, Math.round(n / 1e3)) + " KB" : n < 1e9 ? (n / 1e6).toFixed(n < 1e7 ? 1 : 0) + " MB" : (n / 1e9).toFixed(1) + " GB");

const ago = (at: number, now: number): string => {
  const s = Math.max(0, Math.round((now - at) / 1000));
  return s < 90 ? `${s} s ago` : s < 5400 ? `${Math.round(s / 60)} min ago` : `${Math.round(s / 3600)} h ago`;
};

export function metText(d: NotesDevice, now: number): string {
  const m = d.met;
  if (!d.can) return "cannot take part: let each of the two control the other, under Devices";
  if (!m) return "is asked in a moment";
  switch (m.state) {
    case "together": return "this computer has everything from there, " + ago(m.at, now);
    case "coming": return `${m.left} ${m.left === 1 ? "file" : "files"} on the way here, ${sizeText(m.leftBytes)}`;
    case "old": return "its Tether is too old for this. Update it there";
    case "off": return "is switched off there";
    default: return "does not answer now: " + (m.why || "no reason given");
  }
}

/** Paths of Windows and of the others, as the backend writes them. */
export const samePath = (a: string, b: string): boolean => a.replace(/\\/g, "/").replace(/(.)\/+$/, "$1") === b.replace(/\\/g, "/").replace(/(.)\/+$/, "$1");

/** What is new since `before` and worth a word to the person. */
export function newsOf(before: readonly NotesShare[] | null, now: readonly NotesShare[]): string[] {
  const out: string[] = [];
  for (const s of now) {
    const was = before?.find((b) => b.id === s.id);
    if (s.gone.length && !was?.gone.length) out.push(`${s.name}: ${s.gone.length} notes are gone on this computer. They stay on your other devices until you decide, in the project's menu under Notes on All Devices.`);
    const more = before ? s.both.filter((p) => !was?.both.includes(p)) : [];
    if (more.length) out.push(`${s.name}: ${more.length === 1 ? "a note was" : more.length + " notes were"} changed on two devices. Both versions are there: ${more[0].split("/").pop()}`);
  }
  return out;
}
