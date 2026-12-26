// Which message stands in the one line for messages, and what is kept of the others. No page in here, so that
// it can be tested as a table.
import { visible } from "../notch/pure";

/**
 * hint: something is missing, or cannot be done now. info: a note, mostly good news. error: something failed,
 * and it keeps the line until the person closes it.
 */
export type Kind = "hint" | "info" | "error";

/** So long a note or a hint stays in the line. */
export const STAYS_MS = 6000;
/** So many are kept, until Tether quits. */
export const KEPT = 50;

export interface Message {
  /** Grows with every message, also when one comes again. */
  n: number;
  kind: Kind;
  text: string;
  /** The page or the session that said it; null for Tether itself. Each has one place in the list. */
  from: string | null;
  times: number;
  at: number;
  /** An error that nobody has closed yet. */
  stands: boolean;
  /** It was in the line, or in the list while that was open. */
  shown: boolean;
  seen: (() => void)[];
}

/** Something that lasts, with one button: memory gets short, a new version waits. */
export interface Notice {
  id: string;
  text: string;
  button: string;
  title?: string;
  /** It cannot wait: no note takes the line from it for a moment. */
  urgent?: boolean;
  disabled?: boolean;
  act(at: MouseEvent): void;
}

export interface Line {
  message: Message | null;
  notice: Notice | null;
  /** Errors that stand behind it, and what nobody has seen. */
  more: number;
  /** When the message leaves by itself; null: not by the clock. */
  until: number | null;
}

export class Messages {
  /** The newest last. */
  readonly all: Message[] = [];
  readonly notices: Notice[] = [];
  private n = 0;

  add(text: string, now: number, { kind = "info" as Kind, from = null as string | null, seen = undefined as (() => void) | undefined } = {}): Message {
    // What others say is never an error of Tether.
    const as: Kind = from === null ? kind : "info";
    const at = this.all.findIndex((m) => m.from === from && (from !== null || (m.text === text && m.kind === as)));
    const m: Message = at < 0 ? { n: 0, kind: as, text, from, times: 0, at: now, stands: false, shown: false, seen: [] } : this.all.splice(at, 1)[0];
    Object.assign(m, { n: ++this.n, text, at: now, times: m.times + 1, stands: as === "error", shown: false });
    if (seen) m.seen.push(seen);
    this.all.push(m);
    if (this.all.length > KEPT) {
      // An error that stands goes last, and never for something that is none.
      const goes = this.all.findIndex((x) => !x.stands);
      this.all.splice(goes < 0 ? 0 : goes, 1);
    }
    return m;
  }

  /** One with the same id takes the place of the one before; null takes it away. */
  notice(id: string, what: Omit<Notice, "id"> | null): void {
    const at = this.notices.findIndex((n) => n.id === id);
    if (at >= 0) this.notices.splice(at, 1, ...(what ? [{ id, ...what }] : []));
    else if (what) this.notices.push({ id, ...what });
  }

  close(m: Message): void {
    m.stands = false;
    m.shown = true;
    for (const f of m.seen.splice(0)) f();
  }

  /** The person looks at the list: there is nothing new any more. */
  read(): void {
    for (const m of this.all) m.shown = true;
  }

  /** What stands in the line now. An error first, then what lasts, then what was said just now. `visible`: somebody can see it. */
  line(now: number, visible = true): Line {
    const newest = (fits: (m: Message) => boolean) => this.all.filter(fits).pop() ?? null;
    const notice = this.notices.find((n) => n.urgent) ?? this.notices[0] ?? null;
    const error = newest((m) => m.stands);
    const said = error || notice?.urgent ? null : newest((m) => !m.stands && m.kind !== "error" && now - m.at < STAYS_MS);
    const message = error ?? said;
    if (message && visible) message.shown = true;
    const more = this.all.filter((m) => m !== message && (m.stands || !m.shown)).length;
    return { message, notice: message ? null : notice, more, until: said ? said.at + STAYS_MS : null };
  }

  /** Where the messages are now, for since(). */
  mark(): number {
    return this.n;
  }

  /** What Tether itself has said since then, also what the line does not show, or no more. */
  since(mark: number): string[] {
    return this.all.filter((m) => m.n > mark && m.from === null).map((m) => m.text);
  }
}

const LONGEST = 300;
/** The words of a page or a session, so that nobody takes them for Tether's. */
export function quoted(words: string): string {
  const plain = visible(words.replace(/\s+/g, " ").trim()).replace(/"/g, "'");
  return '"' + (plain.length > LONGEST ? plain.slice(0, LONGEST) + "…" : plain) + '"';
}
