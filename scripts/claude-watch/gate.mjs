// May a proposal for a new version of Claude Code go out without a person reading it? Only data may, and
// only what adds. It looks at the files that changed, never at what the proposal says about itself.
// Run it in the copy from main, not in the one of the proposal. Nothing uses it yet: a person reads all.
//
//   node scripts/claude-watch/gate.mjs <folder of the proposal> <commit it began from> <news.json>
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import { fileURLToPath } from "node:url";

const MAP = "compat/claude-code.json";
const EXAMPLE = /^src-tauri\/tests\/fixtures\/transcripts\/[a-z0-9.-]+\.jsonl$/;
/** The ways that need nothing built. */
const PLAIN = ["text", "terminal", "look", "gone"];
const FIELDS = ["id", "way", "bare", "since", "gone"];
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

/** What a changed map needs a person for. */
export function mapWaits(before, after, news) {
  const why = [];
  const named = new Set(news.new);
  const was = new Map(before.entries.map((e) => [e.id, e]));
  const ids = after.entries.map((e) => e.id);
  if (new Set(ids).size !== ids.length) why.push("a name has two entries");
  for (const e of after.entries) {
    const old = was.get(e.id);
    if (old) {
      if (!same(old, e)) why.push(`${e.id}: an entry was changed`);
    } else if (!named.has(e.id)) why.push(`${e.id}: not in the news`);
    else if (!PLAIN.includes(e.way) || (e.bare !== undefined && !PLAIN.includes(e.bare))) why.push(`${e.id}: "${e.way}" needs a control`);
    else if (Object.keys(e).some((k) => !FIELDS.includes(k))) why.push(`${e.id}: more than a way`);
  }
  for (const id of was.keys()) if (!ids.includes(id)) why.push(`${id}: an entry was taken out`);
  // A brake may be put on by itself, never let go.
  if (!before.off.every((o) => after.off.some((n) => same(o, n)))) why.push("an ability was switched on again");
  const rest = ({ entries: _e, off: _o, version: _v, ...more }) => more;
  if (!same(rest(before), rest(after))) why.push("another part of the map was changed");
  return why;
}

/** `changes`: how (A, M, D, ...) and which file. Empty: it may go. */
export function waits(changes, before, after, news) {
  const why = [];
  for (const { how, file } of changes) {
    if (file === MAP && how === "M") why.push(...mapWaits(before, after, news));
    else if (!(how === "A" && EXAMPLE.test(file))) why.push(`${file}: not only data that is added`);
  }
  return why;
}

if (process.argv[1] && fs.realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [dir, base, news] = process.argv.slice(2);
  if (!dir || !base || !news) {
    console.error("gate.mjs <folder of the proposal> <commit it began from> <news.json>");
    process.exit(2);
  }
  const git = (...args) => execFileSync("git", ["-C", dir, ...args], { encoding: "utf8", maxBuffer: 1 << 26 });
  // A renamed file is one that went and one that came. With -z a name may hold anything.
  const out = git("diff", "--no-ext-diff", "--no-renames", "--name-status", "-z", base, "HEAD").split("\0").filter(Boolean);
  const changes = Array.from({ length: out.length / 2 }, (_, i) => ({ how: out[2 * i], file: out[2 * i + 1] }));
  // A link in the place of an example would be read as the file that it names.
  const links = git("ls-tree", "-r", "-z", "HEAD").split("\0").filter((l) => /^(120000|160000) /.test(l)).map((l) => l.split("\t")[1]);
  const why = waits(changes, JSON.parse(git("show", `${base}:${MAP}`)), JSON.parse(git("show", `HEAD:${MAP}`)), JSON.parse(fs.readFileSync(news, "utf8")));
  why.push(...changes.filter((c) => links.includes(c.file)).map((c) => `${c.file}: a link`));
  console.log(why.length ? "It waits for a person:\n" + why.map((w) => "- " + w).join("\n") : "Only data was added.");
  process.exit(why.length ? 1 : 0);
}
