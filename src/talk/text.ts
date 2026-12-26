// Claude's text as a page. It is foreign text: no HTML of it is taken over, nothing in it loads, and
// a link is no link of the page but a word that knows where it leads.
import MarkdownIt from "markdown-it";
import { visible } from "../notch/pure";

const esc = (s: string): string => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/** So much behind the host, or in its name, can carry away what somebody wrote. A long title fits. */
const LONG_QUERY = 100;
const LONG_AFTER = 180;
const LONG_HOST = 50;

export type Goes = { to: "web"; url: string; host: string; ask: boolean } | { to: "file"; path: string; line?: number };

// Text that runs backwards, and what looks like nothing. In a conversation a space of another width is
// only a space, and the joiner inside an emoji belongs to it.
const UNSEEN = /[^\P{Cc}\n\t]|[\p{Cf}\p{Co}\p{Zl}\p{Zp}\u115F\u1160\u3164\uFFA0]/gu;
/** Foreign text with everything in it that hides, as in "<U+202E>". */
export const seen = (s: string): string => s.replace(/\r\n?/g, "\n").replace(UNSEEN, (c, at: number, all: string) => (c === "\u200D" && joins(all, at) ? c : visible(c)));
const joins = (s: string, at: number): boolean => /[\p{Extended_Pictographic}\p{Emoji_Modifier}\uFE0F]$/u.test(s.slice(Math.max(0, at - 2), at)) && /^\p{Extended_Pictographic}/u.test(s.slice(at + 1, at + 3));

/** A path of this computer. Windows signs in at a foreign host when a program only looks at "\\host\x",
 *  however the slashes are mixed, and "\??\" is another way to write that. */
export const isHere = (path: string): boolean => !/^\s*[\\/](?:[\\/]|\?\?)/.test(path);

/** `name:` as in a web address, and not a drive, nor "notes.md:12". */
const hasScheme = (s: string): boolean => /^[a-z][a-z0-9+.-]+:/i.test(s) && !/^[\w-][\w.-]*\.\w+:\d+(?:[-:]\d+)*$/.test(s);
const leadsAway = (s: string): boolean => /[\u0000-\u001f\u007f-\u009f]/.test(s) || hasScheme(s) || !isHere(s) || s.startsWith("#");

/** Where a link leads; null for one that does nothing. */
export function goes(raw: string): Goes | null {
  const at = raw.trim();
  if (/^https?:\/\//i.test(at)) {
    try {
      const u = new URL(at);
      const query = u.search.length + u.hash.length;
      return { to: "web", url: u.href, host: u.host, ask: query > LONG_QUERY || u.pathname.length + query > LONG_AFTER || u.host.length > LONG_HOST || !!u.username || !!u.password };
    } catch {
      return null;
    }
  }
  if (!at || leadsAway(at)) return null;
  let path: string;
  try {
    path = decodeURIComponent(at).trim();
  } catch {
    return null;
  }
  // Again: what is opened is this, and the marks may have been written as "%2F".
  if (!path || leadsAway(path)) return null;
  const line = /^(.+?)(?:#L|:)(\d+)(?:[-:]\S*)?$/.exec(path);
  return line ? { to: "file", path: line[1], line: Number(line[2]) } : { to: "file", path };
}

/** The words of a link are an address, and exactly of this host. Other letters can look the same. */
function namesHost(words: string, host: string): boolean {
  const w = words.trim();
  if (!/^[!-~]+$/.test(w)) return false;
  try {
    const u = new URL(/^https?:\/\//i.test(w) ? w : "https://" + w);
    // The port of http is none for https.
    return u.host === host && !u.username && !u.password && !w.includes("\\");
  } catch {
    return false;
  }
}

/** `text`: its words as HTML. `words`: as they are read. */
const link = (to: string, text: string, words: string): string => {
  const g = goes(to);
  if (!g) return text;
  const host = g.to === "web" && !namesHost(words, g.host) ? ` <span class="tk-host">${esc(visible(g.host))}</span>` : "";
  return `<a role="link" tabindex="0" data-to="${esc(to.trim())}" title="${esc(visible(to.trim().slice(0, 300)))}">${text}</a>${host}`;
};

/** The words of a page's HTML that `maker` has made. */
export const wordsOf = (html: string): string =>
  html.replace(/<\/t[dh]>/g, "\t").replace(/<\/div>/g, "\n").replace(/<[^>]*>/g, "").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"').replace(/&amp;/g, "&");

/** What Copy takes: the text as it was written, or only what the page shows of it when it holds more. A
 *  definition nobody uses, a title or a long address could be meant for whom it is pasted to. */
export function copyOf(text: string, html: string): { text: string; left: boolean } {
  const shown = wordsOf(html);
  const split = (s: string): string[] => s.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? [];
  const has = new Map<string, number>();
  const targets = [...html.matchAll(/ data-to="([^"]*)"/g)].map((m) => wordsOf(m[1])).filter((to) => {
    const g = goes(to);
    return to.length <= LONG_QUERY && !!g && !(g.to === "web" && g.ask);
  });
  for (const w of split([shown, ...targets].join(" "))) has.set(w, (has.get(w) ?? 0) + 1);
  // The number of an entry is drawn by the page and is no word of it.
  const left = split(seen(text).replace(/^[ \t>]*\d+[.)][ \t]/gm, "")).some((w) => {
    const n = has.get(w) ?? 0;
    has.set(w, n - 1);
    return n < 1;
  });
  return left ? { text: shown.trim(), left } : { text: seen(text), left };
}

/** `code`: marks the words of a program, as HTML; "" when it does not know the language. */
export function maker(code: (text: string, lang: string) => string = () => ""): (text: string) => string {
  const md = new MarkdownIt({ html: false, linkify: true, typographer: false });
  // Which ones lead somewhere is decided above; a refused one would show its marks.
  md.validateLink = () => true;
  const { rules } = md.renderer;
  rules.link_open = (tokens, i) => {
    const close = tokens.findIndex((t, n) => n > i && t.type === "link_close" && t.level === tokens[i].level);
    const inner = tokens.slice(i + 1, close < 0 ? tokens.length : close);
    const to = String(tokens[i].attrGet("href") ?? "");
    const text = inner.map((t) => t.content).join("");
    const [open, end = ""] = link(to, "\u0000" + esc(text), text).split("\u0000" + esc(text));
    // The words themselves come after this, and the rest when the link closes.
    tokens[close < 0 ? tokens.length - 1 : close].meta = { end };
    return open.replace("\u0000", "");
  };
  rules.link_close = (tokens, i) => (tokens[i].meta as { end?: string } | null)?.end ?? "";
  // Loading a picture tells its server that somebody reads this.
  rules.image = (tokens, i) => {
    const t = tokens[i];
    return link(String(t.attrGet("src") ?? ""), "Picture: " + esc(t.content || "without a name"), "");
  };
  const block = (text: string, lang: string): string => {
    const name = lang.trim().split(/\s+/)[0] ?? "";
    // All that stands beside the marks, and not only the language.
    return `<div class="tk-code"><div class="tk-code-head"><span>${esc(lang.trim())}</span></div><pre><code>${code(text, name) || esc(text)}</code></pre></div>\n`;
  };
  rules.fence = (tokens, i) => block(tokens[i].content, tokens[i].info);
  rules.code_block = (tokens, i) => block(tokens[i].content, "");
  rules.table_open = () => '<div class="tk-table"><table>\n';
  rules.table_close = () => "</table></div>\n";
  return (text) => md.render(seen(text));
}
