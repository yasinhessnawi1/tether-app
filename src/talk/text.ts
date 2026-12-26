// Claude's text as a page. It is foreign text: no HTML of it is taken over, nothing in it loads, and
// a link is no link of the page but a word that knows where it leads.
import MarkdownIt from "markdown-it";
import { visible } from "../notch/pure";

type Token = ReturnType<InstanceType<typeof MarkdownIt>["parse"]>[number];

const esc = (s: string): string => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/** So much behind the host, or in its name, can carry away what somebody wrote. A long title fits. */
const LONG_QUERY = 100;
const LONG_AFTER = 180;
const LONG_HOST = 50;

export type Goes = { to: "web"; url: string; host: string; ask: boolean } | { to: "file"; path: string; line?: number };

// Text that runs backwards, and what looks like nothing. In a conversation a space of another width is
// only a space, and the joiner inside an emoji belongs to it.
const UNSEEN = /[^\P{Cc}\n\t]|[\p{Cf}\p{Co}\p{Zl}\p{Zp}\u115F\u1160\u3164\uFFA0]/gu;
/** Foreign text with everything in it that hides, as in "<U+202E>". The last step before a text is shown or
 *  copied, and after everything that decodes it. */
export const seen = (s: string, mark: (c: string) => string = visible): string => s.replace(/\r\n?/g, "\n").replace(UNSEEN, (c, at: number, all: string) => (c === "\u200D" && joins(all, at) ? c : mark(c)));
const joins = (s: string, at: number): boolean => /[\p{Extended_Pictographic}\p{Emoji_Modifier}\uFE0F]$/u.test(s.slice(Math.max(0, at - 2), at)) && /^\p{Extended_Pictographic}/u.test(s.slice(at + 1, at + 3));

/** A path of this computer. Windows signs in at a foreign host when a program only looks at "\\host\x",
 *  however the slashes are mixed, and "\??\" is another way to write that. */
export const isHere = (path: string): boolean => !/^\s*[\\/](?:[\\/]|\?\?)/.test(path);

/** `name:` as in a web address, and not a drive, nor "notes.md:12". */
const hasScheme = (s: string): boolean => /^[a-z][a-z0-9+.-]+:/i.test(s) && !/^[\w-][\w.-]*\.\w+:\d+(?:[-:]\d+)*$/.test(s);
const leadsAway = (s: string): boolean => /\n/.test(s) || seen(s) !== s || hasScheme(s) || !isHere(s) || s.startsWith("#");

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

/** What a link is worth to who copies it: its address, when that is short enough to have been looked at. */
const target = (to: string): string | null => {
  const g = goes(to);
  return g && to.length <= LONG_QUERY && !(g.to === "web" && g.ask) ? to.trim() : null;
};

/** The text of a page for Copy, written anew from what the page shows, so nothing else can be in it: no
 *  definition that nobody uses, no title, and no address that was refused or is long. */
function written(tokens: readonly Token[]): string {
  const inline = (all: readonly Token[]): string => {
    let out = "";
    const links: string[] = [];
    for (const t of all) {
      if (t.type === "text") out += t.content;
      else if (t.type === "code_inline") out += "`" + t.content + "`";
      else if (t.type === "softbreak" || t.type === "hardbreak") out += "\n";
      else if (t.type === "image") out += "Picture: " + (t.content || "without a name");
      else if (t.type === "link_open") {
        links.push(String(t.attrGet("href") ?? ""));
        out += "\u0000";
      } else if (t.type === "link_close") {
        const at = out.lastIndexOf("\u0000");
        const words = out.slice(at + 1);
        const to = target(links.pop() ?? "");
        out = out.slice(0, at) + (to && to !== words ? `[${words}](${to})` : words);
      } else out += t.markup;
    }
    return out;
  };
  let out = "";
  /** What each line inside begins with: a quote, or the room under the mark of an entry. */
  const before: string[] = [];
  const counts: (number | null)[] = [];
  let mark: string | null = null;
  let cells: string[] | null = null;
  /** An empty line is due, after a line that began like this. */
  let due: string | null = null;
  const put = (text: string, gap: boolean) => {
    const lead = before.join("");
    const first = mark === null ? lead : before.slice(0, -1).join("");
    if (due !== null) {
      let n = 0;
      while (n < due.length && due[n] === first[n]) n++;
      out += first.slice(0, n).trimEnd() + "\n";
    }
    text.split("\n").forEach((l, n) => (out += ((n ? lead : first + (mark ?? "")) + l).trimEnd() + "\n"));
    mark = null;
    due = gap ? lead : null;
  };
  let head = "";
  for (const [n, t] of tokens.entries()) {
    const gap = !tokens[n + 1]?.hidden;
    switch (t.type) {
      case "heading_open": head = t.markup.startsWith("#") ? t.markup + " " : t.markup === "=" ? "# " : "## "; break;
      case "inline":
        if (cells) cells.push(inline(t.children ?? []).replace(/\n/g, " "));
        else put(head + inline(t.children ?? []), gap);
        head = "";
        break;
      case "fence": case "code_block": put("```" + t.info.trim() + "\n" + t.content.replace(/\n$/, "") + "\n```", true); break;
      case "hr": put("---", true); break;
      case "blockquote_open": before.push("> "); break;
      case "bullet_list_open": counts.push(null); break;
      case "ordered_list_open": counts.push(Number(t.attrGet("start") ?? 1)); break;
      case "list_item_open": {
        const c = counts[counts.length - 1];
        mark = c === null ? "- " : c + ". ";
        if (c !== null) counts[counts.length - 1] = c + 1;
        before.push(" ".repeat(mark.length));
        break;
      }
      case "blockquote_close": case "list_item_close": before.pop(); mark = null; break;
      case "bullet_list_close": case "ordered_list_close": counts.pop(); if (!counts.length) due ??= ""; break;
      case "tr_open": cells = []; break;
      case "tr_close": if (cells) put("| " + cells.join(" | ") + " |", false); cells = null; break;
      case "thead_close": put("|" + "---|".repeat(tokens.slice(0, n).reduce((c, x) => (x.type === "thead_open" ? 0 : c + (x.type === "th_open" ? 1 : 0)), 0)), false); break;
      case "table_close": due = before.join(""); break;
    }
  }
  return out.trim();
}

export interface Maker {
  /** The text as HTML of the page. */
  html(text: string): string;
  /** The same for Copy. */
  text(text: string): string;
}

/** `code`: marks the words of a program, as HTML; "" when it does not know the language. */
export function maker(code: (text: string, lang: string) => string = () => ""): Maker {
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
  // Cleaned on the way out, and not before: Markdown turns "&#x202E;" and "%E2%80%AE" into what they mean.
  return {
    html: (text) => seen(md.render(text), (c) => esc(visible(c))),
    text: (text) => seen(written(md.parse(text, {}))),
  };
}
