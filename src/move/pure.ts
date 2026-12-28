import type { Before, Shelved } from "../api";
import { slashes } from "../dom";

/** The same place below the home folder over there; else a folder of the same name in it. */
export function proposed(cwd: string, home: string, there: string): string {
  const [c, h, t] = [cwd, home, there].map((p) => slashes(p).replace(/\/+$/, ""));
  if (h && c.startsWith(h + "/")) return t + c.slice(h.length);
  return t + "/" + (c.split("/").pop() || "project");
}

/** A move that ended with an error. Whether the session arrived is not always known, so only the error says it. */
export const brokeLine = (title: string, to: string, why: string): string => `Moving "${title}" to ${to}: ${why}`;

/** What the project over there lost to the one that came. */
export function replacedLine(n: number): string {
  if (!n) return "";
  return (n === 1 ? "1 file there was replaced and is kept" : `${n} files there were replaced and are kept`) + ': right-click the session, "Files from before the move".';
}

/** Where the files are that a move replaced. */
export function beforeLine(b: Before): string {
  const line = `${b.files === 1 ? "The file" : `The ${b.files} files`} from before the last move: ${b.path}`;
  return b.unsure ? line + " (this project has several folders, and they may be from another one)" : line;
}

/** How many questions of this session wait on the shelf of the machine it leaves, or have an answer it has not read. */
export function onShelf(all: Pick<Shelved, "by" | "answer" | "withdrawn" | "heard">[], session: string): number {
  return all.filter((q) => q.by.session === session && (q.answer ? !q.heard : q.withdrawn === null)).length;
}

/** The shelf does not move, and the session reads its answers only there. */
export function shelfLine(n: number, here: string): string {
  if (!n) return "";
  const what = n === 1 ? "1 question of this session is on the shelf and stays" : `${n} questions of this session are on the shelf and stay`;
  return `${what} on ${here}. It cannot read an answer to that from the other machine: tell it there yourself.`;
}

/** What stayed behind, in one line: git ignores it, and keys are often among it. `plain`: the
 * project has no git, and there the names decide. */
export function leftLine(left: string[], plain = false): string {
  if (!left.length) return "";
  const shown = left.slice(0, 5).join(", ");
  const why = plain ? "Not moved, because it looks like a key, can be made again, leads out of the folder, or is in a .gitignore: " : "Not moved, because git ignores it: ";
  return why + shown + (left.length > 5 ? ` and ${left.length - 5} more` : "") + ".";
}
