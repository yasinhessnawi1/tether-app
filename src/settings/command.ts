// What the settings say about `tether` in the person's own terminals on a Mac.
import type { CommandFound } from "../api";

export function commandText(f: CommandFound): string {
  switch (f.state) {
    case "found":
      return `Your own terminals find it: ${f.at}`;
    case "add":
      return `Your own terminals do not find it. This puts a link there, ${f.at}, and changes nothing else.`;
    case "other":
      return `Your own terminals find another program of that name, ${f.at}. It stays, so Tether adds nothing.`;
    case "taken":
      return `Your own terminals do not find it, and ${f.at} is something else. It stays, so Tether adds nothing.`;
    case "line":
      return `Your own terminals do not find it, and they look in no folder of your own. Add this line to ${f.file} yourself, then come back here:`;
    case "unknown":
      return "Your shell did not say where it looks for programs. Come back here to try again.";
    case "notInstalled":
      return "Move Tether to the folder Applications first.";
  }
}
