// What is new in Claude Code: compares the names on its public pages with compat/claude-code.json.
// It reads, compares and writes one file. It starts no session and asks no model.
//
//   node scripts/claude-watch/compare.mjs <folder with the pages> [news.json]   what is new
//   node scripts/claude-watch/compare.mjs <folder with the pages> --names       the names of this version, for compat/names.json
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.join(path.dirname(fileURLToPath(import.meta.url)), "../..");
/** The files that the workflow puts into the folder, and where they come from. */
export const PAGES = {
  "commands.md": "https://code.claude.com/docs/en/commands.md",
  "keybindings.md": "https://code.claude.com/docs/en/keybindings.md",
  "tools-reference.md": "https://code.claude.com/docs/en/tools-reference.md",
  "settings-reference.md": "https://code.claude.com/docs/en/settings-reference.md",
  "changelog.md": "https://code.claude.com/docs/en/changelog.md",
  "claude-code.d.ts": "https://raw.githubusercontent.com/anthropics/claude-code/main/mods/types/claude-code.d.ts",
};
/** Behaviour that the view rests on. A line about it is news, also without a new name. */
const MATTERS = /\b(prompts?|queued?|permissions?|hooks?|transcripts?|mods?|7501|bracketed paste|keybindings?)\b/i;
const MOST_LINES = 200;
const LONGEST = 300;

const all = (text, re) => [...text.matchAll(re)].map((m) => m[1]);
const section = (text, from, to) => {
  const a = text.indexOf(from);
  if (a < 0) return "";
  const b = text.indexOf(to, a + from.length);
  return text.slice(a, b < 0 ? undefined : b);
};

/** One row may name several, and tells the other names of its command: "Aliases: `/reset`, `/new`", "Also available as `/tp`". */
function commands(row) {
  const [, first, about = ""] = row.split(/(?<!\\)\|/);
  const also = all(about, /\b(?:Alias(?:es)?:|Also available as) ((?:`\/[a-z:-]+`(?:, )?)+)/g).join(" ");
  return [...all(first, /`(\/[a-z][a-z0-9:-]*(?: (?:consent|revoke))?)/g), ...all(also, /`(\/[a-z:-]+)`/g)];
}

/** Every name that the pages give, as ids of the map. */
export function names(pages) {
  const ids = [
    ...pages["commands.md"].split("\n").filter((l) => /^\| `\//.test(l)).flatMap(commands).map((n) => "command:" + n),
    ...all(pages["keybindings.md"], /^\| `([a-zA-Z]+:[a-zA-Z]+)` \|/gm).map((n) => "key:" + n),
    // Only its first table: the later ones tell of other things.
    ...all(section(pages["tools-reference.md"], "| Tool |", "\n\n"), /^\| `([A-Z][A-Za-z]+)`/gm).map((n) => "tool:" + n),
    ...all(pages["settings-reference.md"], /^### `([a-zA-Z.]+)`/gm).map((n) => "setting:" + n),
    ...all(section(pages["claude-code.d.ts"], "export type EngineResultOf = {", "\n  };"), /^ {6}'([a-z]+\.[a-zA-Z]+)':/gm).map((n) => "event:" + n),
    ...all(/waitingFor\?: ('[^;]+);/.exec(pages["claude-code.d.ts"])?.[1] ?? "", /'([^']+)'/g).map((n) => "waiting:" + n),
  ];
  return [...new Set(ids)].sort();
}

const parts = (v) => v.split(".").map(Number);
export const newer = (a, b) => {
  const [x, y] = [parts(a), parts(b)];
  const i = x.findIndex((n, i) => n !== y[i]);
  return i >= 0 && x[i] > y[i];
};

/** The changelog by version, newest first. */
export function versions(changelog) {
  const out = [];
  for (const line of changelog.split("\n")) {
    const v = /^(?:\*\*|#+ )(\d+\.\d+\.\d+)(?:\*\*)?\s*$/.exec(line)?.[1];
    if (v) out.push({ version: v, lines: [] });
    else if (out.length && /^\s*[*-] /.test(line)) out.at(-1).lines.push(line.replace(/^\s*[*-] /, "").trim());
  }
  return out;
}

/** What the map does not know, what the pages no longer name, and the lines of the changelog that matter. */
export function compare(pages, map) {
  const now = names(pages);
  // Half a page would look as if everything were gone.
  const kinds = ["command", "key", "tool", "setting", "event", "waiting"];
  const empty = kinds.filter((k) => !now.some((id) => id.startsWith(k + ":")));
  if (empty.length) throw new Error("no names found for: " + empty.join(", ") + ". The pages have another form.");
  const known = new Map(map.entries.map((e) => [e.id, e]));
  const log = versions(pages["changelog.md"]);
  if (!log.length) throw new Error("no version found in the changelog");
  const since = log.filter((v) => newer(v.version, map.version));
  return {
    from: map.version,
    to: since[0]?.version ?? map.version,
    new: now.filter((id) => !known.has(id)),
    gone: [...known.values()].filter((e) => kinds.includes(e.id.split(":")[0]) && !e.gone && !e.unlisted && !now.includes(e.id)).map((e) => e.id),
    lines: since.flatMap((v) => v.lines.filter((l) => MATTERS.test(l)).map((l) => v.version + ": " + l.slice(0, LONGEST - 12))).slice(0, MOST_LINES),
  };
}

if (process.argv[1] && fs.realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [dir, to] = process.argv.slice(2);
  if (!dir) {
    console.error("compare.mjs <folder with the pages> [news.json | --names]");
    process.exit(2);
  }
  const pages = Object.fromEntries(Object.keys(PAGES).map((f) => [f, fs.readFileSync(path.join(dir, f), "utf8")]));
  if (to === "--names") {
    console.log(JSON.stringify({ version: versions(pages["changelog.md"])[0].version, names: names(pages) }, null, 1));
  } else {
    const news = compare(pages, JSON.parse(fs.readFileSync(path.join(ROOT, "compat/claude-code.json"), "utf8")));
    const text = JSON.stringify(news, null, 1) + "\n";
    if (to) fs.writeFileSync(to, text);
    console.log(text);
  }
}
