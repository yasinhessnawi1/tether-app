import { slashes } from "../dom";

/** The same place below the home folder over there; else a folder of the same name in it. */
export function proposed(cwd: string, home: string, there: string): string {
  const [c, h, t] = [cwd, home, there].map((p) => slashes(p).replace(/\/+$/, ""));
  if (h && c.startsWith(h + "/")) return t + c.slice(h.length);
  return t + "/" + (c.split("/").pop() || "project");
}

/** What stayed behind, in one line: git ignores it, and keys are often among it. */
export function leftLine(left: string[]): string {
  if (!left.length) return "";
  const shown = left.slice(0, 5).join(", ");
  return "Not moved, because git ignores it: " + shown + (left.length > 5 ? ` and ${left.length - 5} more` : "") + ".";
}
