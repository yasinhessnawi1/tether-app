/**
 * What a session may do with something on screen:
 * free: it only looks around. ask: the person is asked, and may say "always" for this session.
 * each: the person is asked every time. never: this is the person's alone.
 */
export type Tier = "free" | "ask" | "each" | "never";

/** Text for a prompt or a field. A control character in it could press Enter by itself. */
export const plain = (s: string): string => s.replace(/\r\n?/g, "\n").replace(/[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/g, "");

export const tierOf = (mark: string | undefined | null): Tier => (mark === "free" || mark === "ask" || mark === "never" ? mark : "each");

/** One of these can be seen: it is not hidden and has a size. Where it is does not matter, it may scroll in. */
export const onShow = (all: readonly { shown: boolean; width: number; height: number }[]): boolean => all.some((x) => x.shown && x.width > 0 && x.height > 0);

export type Step = { do: string; [k: string]: unknown };

export interface Thing { at: number; kind: string; name: string }

const flat = (s: string): string => s.replace(/\s+/g, " ").trim().toLowerCase();

/** The one thing with this name: the whole name first, then its first part, then its beginning, then any part of it. */
export function byName<T extends { name: string }>(all: readonly T[], name: string): T[] {
  const want = flat(name);
  if (!want) return [];
  const tests: ((n: string) => boolean)[] = [(n) => n === want, (n) => n.split(" · ")[0] === want, (n) => n.startsWith(want), (n) => n.includes(want)];
  for (const t of tests) {
    const some = all.filter((x) => t(flat(x.name)));
    if (some.length) return some;
  }
  return [];
}

/** What `look` says of "Needs you": how many there are, and what the session that looks asks itself. Never what others ask. */
export const waitText = (n: number, own: string | null): string => (n === 1 ? "1 session needs" : n + " sessions need") + " the person." + (own ? " You ask: " + own : "");

/**
 * How long the session still listens. It hears after 170 s that time is up (drive.rs) and looks for
 * itself what was done: nothing may be done after that. Less here, for the way between machines.
 */
export const HEARD_MS = 160_000;
export const left = (since: number, now: number): number => Math.max(0, since + HEARD_MS - now);

/** Does steps in order until one fails or time is up. `run` gives what the session is told; `wrong` words what it threw. */
export async function doSteps(steps: readonly unknown[], since: number, clock: () => number, run: (s: unknown) => Promise<string>, wrong: (e: unknown) => string): Promise<{ out: string[]; wrong: boolean }> {
  const out: string[] = [];
  for (const [i, s] of steps.entries()) {
    const head = steps.length > 1 ? `${i + 1}. ` : "";
    const rest = steps.length - i - 1;
    const after = rest ? ` The ${rest === 1 ? "step" : rest + " steps"} after this ${rest === 1 ? "was" : "were"} not done.` : "";
    if (!left(since, clock())) return { out: [...out, head + LATE + after], wrong: true };
    try {
      out.push(head + (await run(s)));
    } catch (e) {
      return { out: [...out, head + wrong(e) + after], wrong: true };
    }
  }
  return { out, wrong: false };
}
export const LATE = "Time was up, so it was not done.";

/** In the place of the cards in the tab Questions. */
export const CARDS_TEXT = "What sessions ask is the person's alone. Your own questions: shelf_read.";

export const listed = (all: readonly Thing[]): string => all.slice(0, 12).map((t) => `[${t.at}] ${t.kind} "${t.name}"`).join(", ") + (all.length > 12 ? ", …" : "");

export interface Row { sessionId: string; title: string; profileName: string; cwd: string; machine: string; updatedAt: number; live?: { status: string } | null }

/** Sessions whose id begins with this, or else the ones it names. */
export function findSessions<T extends Row>(all: readonly T[], what: string): T[] {
  const want = flat(what);
  if (!want) return [];
  const id = want.length >= 6 ? all.filter((s) => s.sessionId.toLowerCase().startsWith(want)) : [];
  return id.length ? id : byName(all.map((s) => ({ s, name: s.title })), what).map((x) => x.s);
}

export function sessionLine(s: Row, machine: string, home: string): string {
  const dir = home && (s.cwd === home || s.cwd.startsWith(home + "/")) ? "~" + s.cwd.slice(home.length) : s.cwd;
  return `${s.sessionId.slice(0, 8)}  "${s.title.replace(/\s+/g, " ").slice(0, 90)}"  ${s.profileName}  ${machine}  ${dir}  ${s.live ? s.live.status : "closed"}`;
}

/** What `show` knows, and where it is. */
export const VIEWS: Record<string, { side?: "files" | "prs" | "shelf"; sessions?: string }> = {
  "files": { side: "files" },
  "pull requests": { side: "prs" },
  "questions": { side: "shelf" },
  "accounts": { sessions: "Accounts" },
  "projects": { sessions: "Projects" },
  "recent": { sessions: "Recent" },
  "devices": { sessions: "Devices" },
  "remote": { sessions: "Remote" },
};

export const HELP = `Steps, done in order until one fails:
{"do":"look"}                              the window as text. Numbers in [ ] can be pressed. "part" gives one of: top, sessions, side, apps, tabs, editor, terminals, dialog
{"do":"picture"}                           the window as an image, after the person agrees. Web pages in tabs are not in it
{"do":"show","what":"questions"}           one of: ${Object.keys(VIEWS).join(", ")}
{"do":"tab","name":"Fix login"}            brings an open tab to the front
{"do":"sessions","find":"login"}           all sessions of all accounts and machines; "find" is optional
{"do":"open","session":"Fix login"}        a session, by title or the beginning of its id
{"do":"open","file":"/path","line":12}     a file; "machine" when it is not on this computer
{"do":"open","folder":"/path"}             the file list on this folder
{"do":"open","url":"https://…"}            a web page in a tab
{"do":"account","session":"Fix login","to":"Work"}   goes on with this session under another account
{"do":"idea","text":"…"}                   the New idea dialog with this text; press "Find its place" next
{"do":"give","session":"Fix login","text":"…"}       types into a session's prompt. The person sends it.
{"do":"press","name":"Recent"}             a button, tab, row or link; or "at": its number from look
{"do":"menu","name":"Fix login"}           the right-click menu of a session, tab, file or pull request; press an entry next
{"do":"fill","name":"Folder","text":"…"}   a field or a list of choices
{"do":"close"}                             the menu or dialog in front
{"do":"wait","for":"Moved to"}             until this text is in the window; or "ms", at most 20000
{"do":"toast","text":"…"}                  a short note to the person
{"do":"call","text":"…"}                   says one short sentence aloud. Only when the person ticked "Call me when it stops" on your tab, and for what matters
Searching the list: press "Search sessions", then fill "Search sessions".
Refresh, and Accounts & machines: press "More of the sidebar", then the line; the second opens the settings, with a button for each part. An empty session: press "New", then "Empty session…". A web page of the project or an app that does not fit in its line: "More links of this project", "More apps".
Moving a session to another machine: menu on the session, press "Move to <machine>", fill what is needed, press "Move".
Settings are the person's to change. You may open and read them. Only accounts and machines have buttons there for you, and the person is asked at each press. For the rest tell them the part and the entry.
What is in the menu bar (theme and size of text, same settings, the phone, checking the connections, the Agents tab, the memory map) only the person can press: tell them the menu and the line.
Of a dialog or menu that you did not open, look says only that it is open.
The person is asked before something changes, and may say no. Do not repeat what was refused.
Answers to questions, permissions and confirmations, and everything in a terminal or web page, are the person's alone.`;

export function wrongStep(s: unknown): string | null {
  if (!s || typeof s !== "object" || typeof (s as Step).do !== "string") return 'Each step is an object with "do".';
  return null;
}
