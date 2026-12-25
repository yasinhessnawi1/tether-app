// Rules main.ts applies when it opens, closes and quits. No page or backend, so they can be table-tested.
import { machineName } from "./names";

export interface LiveLike { pid: number; kind: string }

/** A session hosted by Claude Code's supervisor (`claude --bg`). The registry writes "bg". */
export function isBackground(live: LiveLike | null | undefined): boolean {
  return !!live && (live.kind === "bg" || live.kind === "background");
}

export type OpenPlan =
  /** Nobody runs it: Tether hosts it, same id. Remote Control is added by the backend. */
  | { kind: "resume"; args: string[] }
  /** A process Tether did not start hosts it: nothing is started, nothing is resumed. */
  | { kind: "elsewhere"; pid: number; bridgeSessionId: string | null; background: boolean };

/**
 * How to open a listed session that has no tab in Tether. Asked only after the caller
 * has ruled out a tab of its own. Never a fork and never a new id: a session that is not
 * running resumes as itself. A session that is live in another process (interactive or
 * background) is not resumed beside it, which would make a second writer and take its
 * Remote Control away; the user is offered its claude.ai page or to move it here.
 */
export function openPlan(s: { sessionId: string; live: (LiveLike & { bridgeSessionId?: string | null }) | null }): OpenPlan {
  if (s.live) {
    return { kind: "elsewhere", pid: s.live.pid, bridgeSessionId: s.live.bridgeSessionId ?? null, background: isBackground(s.live) };
  }
  return { kind: "resume", args: ["--resume", s.sessionId] };
}

/** Over ssh there is no Tether on the other side that refuses a second copy: the page itself has to look before it opens one. */
export const rowIsAll = (machine: string): boolean => machine !== "local" && !machine.startsWith("peer:");

/** The process that runs this conversation now, under whatever account; null when none does. */
export function runBy<L>(rows: readonly { sessionId: string; live: L | null }[], s: { sessionId: string }): L | null {
  return rows.find((r) => r.sessionId === s.sessionId && r.live)?.live ?? null;
}

/**
 * Whether Claude is asked again who is signed in once the program of a tab has ended. That starts a
 * large program for every account, so only after a sign-in, or when a session ended by itself in
 * good order: /logout does that. Without a code nobody knows.
 */
export function asksAccounts(end: { login: boolean; closed: boolean; code: number | null }): boolean {
  return end.login || (!end.closed && (end.code === null || end.code === 0));
}

/** The question for a session that runs elsewhere. */
export function elsewhereText(p: { pid: number; bridgeSessionId: string | null; background: boolean }, machine: string): string {
  const where = (p.background ? "in the background" : "in another terminal") + (machine === "local" ? "" : " on " + machineName(machine));
  const lines = ["This session is running " + where + " (pid " + p.pid + "). Tether will not start a second copy of it."];
  if (!p.background) lines.push("", "End it there and continue here: what it does right now stops, the conversation is kept, and Tether opens it here.");
  if (p.bridgeSessionId) {
    lines.push("", "Open on claude.ai: use the same session there, as the web, desktop app and phone do.");
  } else {
    lines.push(
      "",
      "Remote Control is off in that terminal, so claude.ai cannot show it. Type /remote-control there to turn it on, then try again.",
    );
  }
  lines.push(
    "",
    "I end it myself: " +
      (p.background ? "end the background session where you manage it" : "type /exit in the other terminal") +
      "; Tether then resumes the same session here, with Remote Control on. It gets a new claude.ai link, because the old one is archived when the session ends.",
  );
  return lines.join("\n");
}

/** True when `claude <args>` runs a subcommand (`auth login`) and not a conversation. */
export function isSubcommand(args: readonly string[] | undefined | null): boolean {
  return !!args && args.length > 0 && !args[0].startsWith("-");
}

/** Subtitle of a tab: the account, with the machine in front when it is not this Mac. */
export function tabSubtitle(machine: string, account: string | null | undefined, folder: string): string {
  const what = account || folder;
  return machine === "local" ? what : machineName(machine) + " · " + what;
}

export type Pane = "claude" | "editor" | "shell";

/** Which panes Cmd+W tries, in order: the one with the keyboard focus, else whatever has a tab. */
export function closeOrder(focused: Pane | null): Pane[] {
  return focused ? [focused] : ["claude", "editor", "shell"];
}

const count = (n: number, one: string, many: string) => n + " " + (n === 1 ? one : many);

/**
 * The quit question, or null when nothing would be lost and the app can just exit.
 * `running`: something runs that can also be left running.
 */
export function quitQuestion(c: { claude: number; shell: number; dirty: number; elsewhere?: number; persona?: { name: string; answers: boolean; draft: boolean } }): { text: string; running: boolean } | null {
  const running: string[] = [];
  if (c.claude > 0) running.push(count(c.claude, "Claude session", "Claude sessions"));
  if (c.shell > 0) running.push(count(c.shell, "shell", "shells"));
  if (c.elsewhere) running.push(count(c.elsewhere, "terminal", "terminals") + " in use from another device");
  const lines: string[] = [];
  if (running.length) {
    const plural = c.claude + c.shell + (c.elsewhere ?? 0) !== 1;
    lines.push(
      running.join(" and ") + (plural ? " are" : " is") + " running.",
      "",
      "Keep running: work goes on in the background, and Tether shows " + (plural ? "them" : "it") + " again when you open it.",
      "Stop: work under way is interrupted." + (c.claude > 0 ? " Claude sessions can be resumed later." : ""),
    );
  }
  if (c.dirty > 0) {
    if (lines.length) lines.push("");
    lines.push(count(c.dirty, "file has", "files have") + " unsaved changes that will be lost.");
  }
  const p = c.persona;
  if (p && (p.answers || p.draft)) {
    if (lines.length) lines.push("");
    if (p.answers) lines.push(p.name + " is not kept running: it stops where it is, and you can send that message again later.");
    if (p.draft) lines.push("What you have written to " + p.name + " and not sent will be lost.");
  }
  return lines.length ? { text: lines.join("\n"), running: running.length > 0 } : null;
}
