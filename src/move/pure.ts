import { slashes } from "../dom";

/** The same place below the home folder over there; else a folder of the same name in it. */
export function proposed(cwd: string, home: string, there: string): string {
  const [c, h, t] = [cwd, home, there].map((p) => slashes(p).replace(/\/+$/, ""));
  if (h && c.startsWith(h + "/")) return t + c.slice(h.length);
  return t + "/" + (c.split("/").pop() || "project");
}

/** What the project over there lost to the one that came. */
export function replacedLine(n: number): string {
  if (!n) return "";
  return (n === 1 ? "1 file there was replaced and is kept" : `${n} files there were replaced and are kept`) + ': right-click the session, "Files from before the move".';
}

/** What stayed behind, in one line: git ignores it, and keys are often among it. `plain`: the
 * project has no git, and there the names decide. */
export function leftLine(left: string[], plain = false): string {
  if (!left.length) return "";
  const shown = left.slice(0, 5).join(", ");
  const why = plain ? "Not moved, because it looks like a key, can be made again, leads out of the folder, or is in a .gitignore: " : "Not moved, because git ignores it: ";
  return why + shown + (left.length > 5 ? ` and ${left.length - 5} more` : "") + ".";
}
