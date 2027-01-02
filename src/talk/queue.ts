// What the person has written and not sent yet: the draft, and the messages that wait until Claude has
// finished. Tether has the only list of these that can be changed; what Claude has is gone.
import type { Left } from "./left";
import type { Facts } from "./pure";

/** `pictures`: names of pictures that lie on the machine of the session. `foreign`: a command that is none of Claude's own. */
export interface Waiting { id: number; text: string; pictures?: string[]; foreign?: boolean }

export interface Written {
  draft: string;
  waiting: Waiting[];
  /** Nothing goes by itself until the person says so: after Stop, or when one did not arrive. */
  held: boolean;
  /** The message that the draft is a reply to, in the lines that Claude gets. */
  quote?: string | null;
  /** The draft that was put aside for another one. */
  aside?: string | null;
  /** Long texts that stand in the draft by their mark alone. */
  pasted?: Record<string, string>;
}

/** One that goes with the next message. It has a name once it lies with the session. */
export interface Picture { name: string; title: string; url: string }

const isCommand = (text: string): boolean => /^\s*[/!]/.test(text);

export const nothing = (): Written => ({ draft: "", waiting: [], held: false, aside: null, pasted: {} });

/** From what was saved. Broken, or of another version: nothing. After a start of the app nothing goes by
 *  itself, because nobody knows what has happened meanwhile. */
export function restored(raw: unknown): Written {
  const k = (raw && typeof raw === "object" ? raw : {}) as Partial<Written>;
  const waiting = (Array.isArray(k.waiting) ? k.waiting : []).filter((w) => typeof w?.text === "string" && (w.text.trim() || w.pictures?.length)).map((w, i) => ({ id: i + 1, text: w.text, ...(Array.isArray(w.pictures) && w.pictures.length && w.pictures.every((p) => typeof p === "string") ? { pictures: w.pictures } : {}), ...(w.foreign === true ? { foreign: true } : {}) }));
  return { draft: typeof k.draft === "string" ? k.draft : "", waiting, held: waiting.length > 0, ...(typeof k.quote === "string" ? { quote: k.quote } : {}), aside: typeof k.aside === "string" ? k.aside : null, pasted: Object.fromEntries(Object.entries(k.pasted && typeof k.pasted === "object" ? k.pasted : {}).filter(([, v]) => typeof v === "string")) };
}

export class Queue {
  /** One of them is on its way. Whoever sends sets it, because the page may be another one by its end. */
  going = false;
  /** Only as long as the window: nobody keeps a draft for its pictures. */
  readonly pictures: Picture[] = [];
  /** The box that shows the draft now. */
  box: ((text: string) => void) | null = null;

  constructor(readonly kept: Written, private readonly changed: () => void) {}

  write(draft: string): void {
    this.kept.draft = draft;
    this.changed();
  }
  /** The pictures have gone, or wait. */
  shown(): void {
    for (const p of this.pictures.splice(0)) if (p.url) URL.revokeObjectURL(p.url);
  }

  /** A mark in place of a long text. */
  fold(text: string): string {
    const all = (this.kept.pasted ??= {});
    const n = Math.max(0, ...Object.keys(all).map((m) => Number(/\d+/.exec(m)?.[0] ?? 0))) + 1;
    const lines = text.split("\n").length;
    const mark = `[Pasted text ${n}, ${lines === 1 ? text.length + " letters" : lines + " lines"}]`;
    all[mark] = text;
    return mark;
  }
  folds(draft: string): { mark: string; text: string }[] {
    return Object.entries(this.kept.pasted ?? {}).filter(([mark]) => draft.includes(mark)).map(([mark, text]) => ({ mark, text }));
  }
  /** The draft as it is meant. */
  unfold(draft: string): string {
    return this.folds(draft).reduce((t, f) => t.replace(f.mark, () => f.text), draft);
  }

  quote(lines: string | null): void {
    this.kept.quote = lines;
    this.changed();
  }
  /** What goes to Claude. A command stays one: it goes without what is quoted, and that waits for the next message. */
  whole(draft: string): string {
    const text = this.unfold(draft);
    return this.kept.quote && !isCommand(text) ? `${this.kept.quote}\n\n${text}` : text;
  }

  /** What the box holds when something is picked for it. Words of the person that would go are put aside, or stay
   *  above it when something is put aside already. Those it was looked for with are in it. */
  picked(text: string): string {
    const { draft, aside } = this.kept;
    if (!draft.trim() || text.includes(draft.trim())) return text;
    if (aside) return draft.trimEnd() + "\n" + text;
    this.kept.aside = draft;
    return text;
  }

  /** What was sent goes from the box, and not what the person has written meanwhile. */
  sent(text: string): void {
    if (this.kept.draft !== text && this.unfold(this.kept.draft) !== text && this.whole(this.kept.draft) !== text) return;
    if (!isCommand(text)) this.kept.quote = null;
    // One that was put aside still has its long texts.
    const { aside } = this.kept;
    if (this.kept.pasted) this.kept.pasted = aside ? Object.fromEntries(this.folds(aside).map((f) => [f.mark, f.text])) : {};
    this.write("");
    this.box?.("");
  }

  /** The words of an earlier tab of this session come back. Nothing of it goes by itself. */
  back(l: Left): void {
    const { kept } = this;
    const now = [kept.draft, kept.aside ?? ""];
    const long = (t: string) => Object.entries(l.pasted).reduce((s, [mark, text]) => s.replace(mark, () => text), t);
    const texts = [l.draft, l.aside ?? ""].filter((t) => t.trim());
    if (now.every((t) => !t.trim()) && !Object.keys(kept.pasted ?? {}).length) {
      kept.pasted = { ...l.pasted };
      kept.draft = texts.shift() ?? "";
      kept.aside = texts.shift() ?? null;
    } else {
      // The person has begun anew: that stays in the box.
      if (!kept.draft.trim()) kept.draft = long(texts.shift() ?? "");
      if (texts.length && !kept.aside?.trim()) kept.aside = long(texts.shift()!);
    }
    for (const w of [...texts.map((t) => ({ text: long(t), foreign: false })), ...l.waiting]) this.add(w.text, [], w.foreign);
    this.hold(true);
    this.box?.(kept.draft);
  }

  get all(): readonly Waiting[] {
    return this.kept.waiting;
  }
  get held(): boolean {
    return this.kept.held;
  }
  add(text: string, pictures: string[] = [], foreign = false): void {
    this.kept.waiting.push({ id: Math.max(0, ...this.kept.waiting.map((w) => w.id)) + 1, text, ...(pictures.length ? { pictures } : {}), ...(foreign ? { foreign } : {}) });
    this.changed();
  }
  /** Takes it out, to change it, when it has gone, or for good. */
  take(id: number): Waiting | null {
    const at = this.kept.waiting.findIndex((w) => w.id === id);
    if (at < 0) return null;
    const [w] = this.kept.waiting.splice(at, 1);
    if (!this.kept.waiting.length) this.kept.held = false;
    this.changed();
    return w;
  }
  /** One place up. */
  up(id: number): void {
    const all = this.kept.waiting;
    const at = all.findIndex((w) => w.id === id);
    if (at > 0) [all[at - 1], all[at]] = [all[at], all[at - 1]];
    this.changed();
  }
  hold(on: boolean): void {
    this.kept.held = on && this.kept.waiting.length > 0;
    this.changed();
  }
  /** For `run` of talkSend: a command that waited was meant to run. */
  static runs = (text: string, foreign = false): boolean | undefined => (/^\s*[/!]/.test(text) ? foreign : undefined);
  /** What goes now by itself. */
  next(f: Pick<Facts, "state" | "broken" | "away"> | null): Waiting | null {
    return !this.going && !this.kept.held && f?.state === "prompt" && !f.broken && !f.away ? (this.kept.waiting[0] ?? null) : null;
  }
}
