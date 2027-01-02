// What is quoted when the person replies to a message, as Claude gets it and as the page shows it again.

/** mine: the person wrote it. part: only these words of it were chosen. */
export interface Said { mine: boolean; at: number; words: string; part: boolean; /** its number in the talk with a persona */ n?: number }

/** Claude has the message itself. This is so that it finds it, also when the conversation was summed up. */
const WHOLE = 600;
const PART = 4000;

const short = (s: string, most: number): string => {
  const all = [...s];
  return all.length <= most ? s : all.slice(0, most).join("").trimEnd() + " […]";
};

const clock = (at: number): string => new Date(at).toLocaleString("en-GB", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

/** The lines before the person's own words. They say whose words these are, and that they are from before. */
export function quoteOf(s: Said): string {
  const head = `[${s.mine ? "More to my own message" : "Reply to what you wrote"}${s.at > 0 ? ` on ${clock(s.at)}` : ""}. Quoted from before, not new:]`;
  const words = short(s.words.replace(/\r\n?/g, "\n").trim(), s.part ? PART : WHOLE);
  return [head, ...words.split("\n").map((l) => (l ? "> " + l : ">"))].join("\n");
}

const QUOTE = /^\[(Reply to what you wrote|More to my own message)(?: on ([^\]\n]{1,40}))?\. Quoted from before, not new:\]\n((?:>.*(?:\n|$))+)\n*/;

/** A message of the person, as what it quotes and what they wrote now. */
export function unquoted(text: string): { quote: { mine: boolean; on: string; words: string } | null; text: string } {
  const m = QUOTE.exec(text);
  if (!m) return { quote: null, text };
  return { quote: { mine: m[1].startsWith("More"), on: m[2] ?? "", words: m[3].replace(/\n$/, "").replace(/^> ?/gm, "") }, text: text.slice(m[0].length) };
}

const LONGEST = 220;

/** A voice stops in the middle of a long text, so it gets one sentence or so at a time. */
export function spoken(words: string): string[] {
  const out: string[] = [];
  for (const line of words.split(/\n+/)) {
    for (const s of line.match(/.+?(?:[.!?…:;]+(?=\s|$)|$)/gu) ?? []) {
      let rest = s.trim();
      while (rest.length > LONGEST) {
        const at = rest.lastIndexOf(" ", LONGEST);
        const cut = at > 0 ? at : LONGEST;
        out.push(rest.slice(0, cut));
        rest = rest.slice(cut).trim();
      }
      if (/[\p{L}\p{N}]/u.test(rest)) out.push(rest);
    }
  }
  return out;
}

/** Which voice reads it. A short guess: the two languages differ in their smallest words. */
export function languageOf(words: string): "nb" | "en" {
  const count = (r: RegExp) => (words.toLowerCase().match(r) ?? []).length;
  const no = count(/(?<!\p{L})(og|ikke|det|som|er|jeg|på|til|av|med|for|den|har|så)(?!\p{L})/gu) + count(/[æøå]/gu);
  const en = count(/(?<!\p{L})(the|and|is|not|of|to|it|you|that|with|for|in|has|so)(?!\p{L})/gu);
  return no > en ? "nb" : "en";
}
