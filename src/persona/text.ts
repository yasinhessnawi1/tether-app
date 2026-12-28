// The words of an answer as HTML. The maker is that of a session's page, and only references are added to
// it: "[q-12ab]" becomes a short name. It is loaded with the talk, not with the window.
import type { PersonaOverview } from "../api";
import { escapeHtml } from "../dom";
import { maker, wordsOf } from "../talk/text";
import { pieces, refName, type Piece } from "./pure";

/** What is known of the references of one text. */
export interface Look {
  /** When it was said, and since when the short names mean what they mean now. */
  at: number;
  since: number;
  known: Readonly<Record<string, { name: string }>>;
  /** The names that were kept with it. */
  then?: Readonly<Record<string, string>>;
  where: Where;
}
/** The project a session or a question is in, and the number of the question. */
export type Where = Readonly<Record<string, { project: string; called?: string }>>;

export function whereOf(o: Pick<PersonaOverview, "projects">): Where {
  const out: Record<string, { project: string; called?: string }> = {};
  for (const p of o.projects) {
    for (const s of p.sessions) out[s.id] = { project: p.name };
    for (const w of p.waits) out[w.id] = { project: p.name, called: w.called };
  }
  return out;
}

type Ref = Exclude<Piece, { text: string }>;

const GROUP = /\[\s*[sqd]-[0-9a-f]{4,32}(?:[\s,;]+[sqd]-[0-9a-f]{4,32})*\s*\]/g;

/** As `pieces`, and brackets around references go with them. Around anything else they stay. */
export function parts(text: string, l: Look): Piece[] {
  const plain = (t: string) => pieces(t, l.at, l.known, l.since, l.then);
  const out: Piece[] = [];
  let from = 0;
  for (const m of text.matchAll(GROUP)) {
    const refs = plain(m[0]).filter((p): p is Ref => "ref" in p);
    if (refs.length !== m[0].match(/[sqd]-/g)!.length) continue;
    out.push(...plain(text.slice(from, m.index)), ...refs.flatMap((r, i): Piece[] => (i ? [{ text: " " }, r] : [r])));
    from = m.index + m[0].length;
  }
  return [...out, ...plain(text.slice(from))];
}

const LONG = 32;
const cut = (t: string): string => (t.length <= LONG ? t : t.slice(0, LONG).replace(/\s+\S*$/, "") + "…");
const place = (where: Where, ref: string) => (Object.prototype.hasOwnProperty.call(where, ref) ? where[ref] : undefined);

/** What it is and where, in a few words. */
export function shortName(p: Ref, where: Where): string {
  if (p.ref.startsWith("d-")) {
    const at = p.name.lastIndexOf(" in ");
    const [file, project] = at < 0 ? [p.name, ""] : [p.name.slice(0, at), p.name.slice(at)];
    return file ? cut(file.slice(file.lastIndexOf("/") + 1)) + project : "a note";
  }
  const w = place(where, p.ref);
  const name = w?.called || (p.name && cut(p.name)) || (p.ref.startsWith("s-") ? "a session" : "a question");
  return name + (w ? " in " + w.project : "");
}

/** All that is known of it. A title or a question is what a session says. */
export function fullName(p: Ref, where: Where): string {
  const kind = { s: "A session", q: "A question", d: "A note" }[p.ref[0] as "s" | "q" | "d"];
  const project = place(where, p.ref)?.project;
  return `${kind}${project ? " in " + project : ""}, ${p.ref}${p.name ? ". " + (p.ref.startsWith("d-") ? "" : "It says: ") + p.name : ""}${p.opens ? "" : ". It cannot be opened from here any more"}`;
}

/** `then`: what follows it without a space stays on its line. `pair`: only a space, and then another one. A button is made of it only in the page. */
const mark = (p: Ref, where: Where, then: string, pair: boolean): string =>
  `<span class="psn-ref-in${pair ? " is-pair" : ""}"><span class="psn-ref${p.opens ? "" : " is-gone"}" data-ref="${escapeHtml(p.ref)}" title="${escapeHtml(fullName(p, where))}">${escapeHtml(shortName(p, where))}</span>${escapeHtml(then)}</span>`;

let look: Look = { at: 0, since: 0, known: {}, where: {} };

export interface Words {
  html(text: string, l: Look): string;
}

export function answers(code?: (text: string, lang: string) => string): Words {
  const made = maker(code, (md) => {
    // The last rule: what is a link, and what is code, is known by then.
    md.core.ruler.push("refs", (state) => {
      for (const block of state.tokens) {
        if (block.type !== "inline" || !block.children) continue;
        let links = 0;
        block.children = block.children.flatMap((t) => {
          if (t.type === "link_open") links++;
          else if (t.type === "link_close") links--;
          if (t.type !== "text" || links) return [t];
          const all = parts(t.content, look);
          if (!all.some((p) => "ref" in p)) return [t];
          return all.map((p, i) => {
            const before = all[i - 1];
            const own = new state.Token("ref" in p ? "ref" : "text", "", 0);
            own.level = t.level;
            if ("text" in p) own.content = before && "ref" in before ? p.text.slice(ends(p.text).length) : p.text;
            else {
              const next = all[i + 1];
              own.markup = p.ref;
              own.meta = { html: mark(p, look.where, next && "text" in next ? ends(next.text) : "", !!next && "text" in next && next.text === " " && !!all[i + 2]) };
            }
            return own;
          });
        });
      }
    });
    md.renderer.rules.ref = (all, i) => (all[i].meta as { html: string }).html;
  });
  return {
    html(text, l) {
      look = l;
      return made.html(text);
    },
  };
}
const ends = (t: string): string => /^[.,;:!?)\]…]*/.exec(t)![0];

/** The same for a voice: no marks, and a reference by its name. */
export const spoken = (html: string): string => wordsOf(html.replace(/<div class="tk-code-head">.*?<\/div>/g, "")).replace(/\n{2,}/g, "\n").trim();

// ---------------------------------------------------------------- while it is being written

/** The marks that begin a line, before its words. */
const LEAD = String.raw`[\s>]*(?:(?:[-*+]|\d{1,9}[.)])\s+)*`;
const FENCE = new RegExp(`^${LEAD}(\`{3,}|~{3,})(.*)$`);
const MARKS = new RegExp(String.raw`^${LEAD}(?:[-*+_=#\x60~|>:]+|\d{1,9}[.)]?)?\s*$`);

/**
 * An answer that still grows, as far as it is known what it will be. A line that has only marks yet, or
 * the head of a table, waits for the next words: "Beds" and then "-" would be a heading for a moment. What is bold or code is closed.
 */
export function held(text: string): string {
  const at = text.lastIndexOf("\n") + 1;
  const lines = text.slice(0, at).split("\n").slice(0, -1);
  const line = text.slice(at);
  let fence = "";
  for (const l of lines) {
    const m = FENCE.exec(l);
    if (fence) fence = m && m[1].startsWith(fence) && !m[2].trim() ? "" : fence;
    // A line with more of the same marks in it is code inside a sentence.
    else if (m && !(m[1][0] === "`" && m[2].includes("`"))) fence = m[1];
  }
  const before = text.slice(0, at);
  if (fence) return /^[\s>]*[`~]+\s*$/.test(line) ? before : text;
  // A table is none before its second line is whole.
  const row = (l: string | undefined) => l !== undefined && /^\s*\|/.test(l);
  if (row(line) || (!line && row(lines[lines.length - 1]))) {
    let first = lines.length;
    while (row(lines[first - 1])) first--;
    const whole = lines.slice(first);
    if (whole.length < 2) return lines.slice(0, first).map((l) => l + "\n").join("");
  }
  if (MARKS.test(line) || FENCE.test(line)) return before;
  return before + inside(line);
}

/** The last line, with nothing half in it. */
function inside(line: string): string {
  // What stands in code is no mark: `see` is the line without it, as long as the line.
  let see = line;
  let close = "";
  for (let from = 0; ; ) {
    const open = /`+/.exec(line.slice(from));
    if (!open) break;
    const [begin, mark] = [from + open.index, open[0]];
    const rest = line.slice(begin + mark.length);
    const end = [...rest.matchAll(/`+/g)].find((m) => m[0] === mark);
    if (!end) {
      if (!rest.replace(/`/g, "").trim()) line = line.slice(0, begin);
      else {
        // The first of two closing marks.
        if (mark.length > 1) line = line.replace(/`+$/, "");
        close = mark;
      }
      see = see.slice(0, begin) + "x".repeat(line.length - begin);
      break;
    }
    from = begin + mark.length + end.index + mark.length;
    see = see.slice(0, begin) + "x".repeat(from - begin) + see.slice(from);
  }
  const take = (from: number, to = line.length) => {
    line = line.slice(0, from) + line.slice(to);
    see = see.slice(0, from) + see.slice(to);
  };
  // A whole link is done.
  see = see.replace(/\[[^\]]*\]\([^)]*\)/g, (l) => "x".repeat(l.length));
  const half = /(^|[^\w-])(?:https?:\/\/\S*|www\.\S*|https?:?\/?|[sqd]-[0-9a-f]*)$/.exec(see);
  const open = /!?\[([^\]]*)$/.exec(see);
  const to = /!?\[([^\]]*)\]\([^)]*$/.exec(see) ?? /!?\[([^\]]*)\]$/.exec(see);
  if (open) {
    if (/^\s*(?:[sqd]-[0-9a-f]{4,32}[\s,;]+)*(?:[sqd](?:-[0-9a-f]*)?)?\s*$/.test(open[1])) take(open.index);
    else take(open.index, open.index + open[0].length - open[1].length);
  } else if (to && !new RegExp(`^${GROUP.source}$`).test(to[0])) {
    const words = to.index + to[0].indexOf("[") + 1;
    take(words + to[1].length);
    take(to.index, words);
  } else if (half) take(half.index + half[1].length);
  if (!close && /(?:^|[^*])\*$/.test(see)) take(line.length - 1);
  line += close;
  see += "x".repeat(close.length);
  if ((see.match(/\*\*/g) ?? []).length % 2) {
    const last = see.lastIndexOf("**");
    if (see.slice(last + 2).trim()) line = line.trimEnd() + "**";
    else take(last);
  }
  return line;
}
