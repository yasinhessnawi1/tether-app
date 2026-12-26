// Claude's text as a page. It is foreign text: no HTML of it is taken over, nothing in it loads, and
// a link is no link of the page but a word that knows where it leads.
import MarkdownIt from "markdown-it";
import { visible } from "../notch/pure";

const esc = (s: string): string => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/** A longer query can carry away what somebody wrote. */
const LONG_QUERY = 100;

export type Goes = { to: "web"; url: string; host: string; ask: boolean } | { to: "file"; path: string; line?: number };

/** Where a link leads; null for one that does nothing. */
export function goes(raw: string): Goes | null {
  const at = raw.trim();
  if (/^https?:\/\//i.test(at)) {
    try {
      const u = new URL(at);
      return { to: "web", url: u.href, host: u.host, ask: u.search.length + u.hash.length > LONG_QUERY || !!u.username || !!u.password };
    } catch {
      return null;
    }
  }
  // Another scheme, another computer, a place in the page.
  if (!at || /^[a-z][a-z0-9+.-]+:/i.test(at) || /^(\/\/|\\\\|#)/.test(at)) return null;
  let path: string;
  try {
    path = decodeURIComponent(at);
  } catch {
    return null;
  }
  if (/[\u0000-\u001f\u007f]/.test(path)) return null;
  const line = /^(.+?)(?:#L|:)(\d+)(?:[-:]\S*)?$/.exec(path);
  return line ? { to: "file", path: line[1], line: Number(line[2]) } : { to: "file", path };
}

const link = (to: string, text: string): string => {
  const g = goes(to);
  if (!g) return text;
  const says = text.replace(/<[^>]*>/g, "").toLowerCase();
  const host = g.to === "web" && !says.includes(g.host.toLowerCase()) ? ` <span class="tk-host">${esc(visible(g.host))}</span>` : "";
  return `<a role="link" tabindex="0" data-to="${esc(to.trim())}" title="${esc(visible(to.trim().slice(0, 300)))}">${text}</a>${host}`;
};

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
    const [open, end = ""] = link(to, "\u0000" + esc(text)).split("\u0000" + esc(text));
    // The words themselves come after this, and the rest when the link closes.
    tokens[close < 0 ? tokens.length - 1 : close].meta = { end };
    return open.replace("\u0000", "");
  };
  rules.link_close = (tokens, i) => (tokens[i].meta as { end?: string } | null)?.end ?? "";
  // Loading a picture tells its server that somebody reads this.
  rules.image = (tokens, i) => {
    const t = tokens[i];
    return link(String(t.attrGet("src") ?? ""), "Picture: " + esc(t.content || "without a name"));
  };
  const block = (text: string, lang: string): string => {
    const name = lang.trim().split(/\s+/)[0] ?? "";
    return `<div class="tk-code"><div class="tk-code-head"><span>${esc(name.slice(0, 40))}</span></div><pre><code>${code(text, name) || esc(text)}</code></pre></div>\n`;
  };
  rules.fence = (tokens, i) => block(tokens[i].content, tokens[i].info);
  rules.code_block = (tokens, i) => block(tokens[i].content, "");
  rules.table_open = () => '<div class="tk-table"><table>\n';
  rules.table_close = () => "</table></div>\n";
  return (text) => md.render(text);
}
