// What the news about Claude Code say to whoever has the source of Tether. Without page or backend, so it can
// be table-tested. The news are foreign text: they are shown as somebody's words and go nowhere else.
import { clean, newer, type News } from "../../scripts/claude-watch/form.mjs";
import { quoted } from "../ui/messages-pure";

export interface SourceNews {
  /** A checkout of Tether here. */
  folder: string;
  /** "owner/name" on GitHub, where the news and the source for the session come from. */
  repository: string;
  /** The newest Claude Code that a checkout here is made for. */
  known: string;
  /** The folder for that session is there already. */
  begun: boolean;
  text: string;
}

const LINES = 8;

/** What Tether is made for: a checkout here may lag behind the published one, which the news were compared with. */
export const madeFor = (n: News, found: SourceNews): string => (newer(n.from, found.known) ? n.from : found.known);

/** The news that are worth a word; null: none. Throws when they have not the form of news. */
export function offer(found: SourceNews | null, skipped: string | null): News | null {
  if (!found) return null;
  const n = clean(found.text);
  const over = skipped === n.to || found.begun || !newer(n.to, madeFor(n, found));
  return over ? null : n;
}

const count = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;
const BENCH = {
  passed: "The tests of Tether passed with it.",
  failed: "The tests of Tether failed with it.",
  "not run": "The tests of Tether have not run with it.",
};

/** The question to the person: what is known, and what a yes does. */
export function question(n: News, found: SourceNews, account: string): string {
  const more = n.lines.length - LINES;
  return [
    `Tether is made for ${madeFor(n, found)}. In ${n.to}: ${count(n.new.length, "new name")}, ${count(n.gone.length, "name")} gone. ${BENCH[n.bench]}`,
    n.lines.length ? "\nFrom its changelog:\n" + n.lines.slice(0, LINES).map(quoted).join("\n") + (more > 0 ? `\nand ${count(more, "more line")}` : "") : "",
    `\nA session under ${account} would work in a fresh copy of ${found.repository} from GitHub, in a new folder beside ${found.folder}. It is told to propose only, and not to push, merge or publish. You read what it made.`,
  ].filter(Boolean).join("\n");
}
