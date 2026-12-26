// The second half of the watch gets what the first half found as foreign text: it was made from web pages,
// on a machine that ran a new program. Only what has the form of news gets through.
//
//   node scripts/claude-watch/news.mjs <found.json> <news.json>
import fs from "node:fs";
import { fileURLToPath } from "node:url";
import { clean } from "./form.mjs";

if (process.argv[1] && fs.realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [from, to] = process.argv.slice(2);
  fs.writeFileSync(to, JSON.stringify(clean(fs.readFileSync(from, "utf8")), null, 1) + "\n");
}
