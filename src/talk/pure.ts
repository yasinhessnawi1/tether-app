// What a session's page shows, worked out without a page, so that it can be tested as a table.

export type Kind = "person" | "claude" | "thinking" | "tool" | "result" | "shell" | "command" | "output" | "notice" | "compact" | "turn" | "unknown";

/** One row as the backend reads it from the transcript, see `talk/rows.rs`. */
export interface Row {
  id: string;
  /** ms since 1970; 0 when it is not known */
  at: number;
  kind: Kind;
  text?: string;
  name?: string;
  /** how a tool is shown */
  shape?: string;
  /** joins a tool and its result */
  call?: string;
  more?: Record<string, unknown> | null;
  failed?: boolean;
  pictures?: number;
  /** how long the text is when it was cut */
  whole?: number;
}

export type State = "starting" | "prompt" | "answers" | "asks" | "failed" | "ended";

export interface Facts {
  state: State;
  /** a command runs on beside the prompt */
  background: boolean;
  /** an agent or a workflow may run beside it; an older Tether does not say it */
  agents?: boolean;
  waitsFor: string | null;
  /** a card can answer what it waits for; null: Claude does not say what it is */
  card: boolean | null;
  session: string | null;
  cwd: string | null;
  branch: string | null;
  model: string | null;
  context: number | null;
  mode: string | null;
  version: string | null;
  newer: boolean;
  /** text comes as it is written, and a message can go while Claude works */
  live: boolean;
  /** nobody confirms that this conversation is the one that runs in the terminal */
  guessed: boolean;
  broken: string | null;
  /** why nothing of what was said is here, although it should be */
  missing: string | null;
  /** why text comes only once it is finished; `restart`: the same session started again would show it live */
  blocks: { why: string; restart: boolean } | null;
  /** what Claude suggests to say next */
  suggests?: string;
  /** words of this one stand in Claude's own box, and not the person's */
  theirs?: string;
  /** the line to the paired machine that runs it is down; only this page says so */
  away?: boolean;
}

/** Why a tab can have no page, for its menu: null when it can, empty when nobody would look for one there. */
export function pageNot(spec: { machine: string; args?: string[] } | undefined): string | null {
  if (!spec || spec.args?.[0] === "auth") return "";
  return spec.machine === "local" || spec.machine.startsWith("peer:") ? null : "not over ssh";
}

/** What stands on a page without a word of a conversation. Null: it is on its way. */
export function emptyText(f: Facts): { text: string; terminal: boolean } | null {
  if (f.missing) return { text: "Tether cannot find this conversation. " + f.missing, terminal: true };
  if (f.state === "prompt" || f.state === "failed") return { text: "Nothing was said in this session yet.", terminal: false };
  return f.state === "ended" ? { text: "Nothing of this session is here. It has ended.", terminal: true } : null;
}

/** What Claude writes now, from `from` on. */
export interface Part { id: number; from: number; to: number; text: string }

export interface Seen {
  rows: Row[];
  gone: string[];
  anew: boolean;
  /** An answer was lost: this is the end of the conversation once more, in place of all rows that are here. */
  again?: boolean;
  earlier: boolean;
  live: Part[];
  facts: Facts;
}

/** What stays of the rows that are here when the end of the conversation comes once more: those before it. */
export function above(had: readonly Row[], end: readonly Row[]): Row[] {
  const again = new Set(end.map((r) => r.id));
  const at = had.findIndex((r) => again.has(r.id));
  // Nothing in common: something between them would be missing.
  return at < 0 ? [] : had.slice(0, at);
}

/** The paired machine that runs the session did not answer. */
export interface Away { away: string }
export const isAway = (s: Seen | Away): s is Away => typeof (s as Away).away === "string";

/** A text that is not in the transcript yet. `to` is the backend's own measure of how much of it is here. */
export interface Live { id: number; to: number; text: string }

/** The texts as they are now. One that is no longer among the parts stands in the transcript. */
export const grown = (had: readonly Live[], parts: readonly Part[]): Live[] =>
  parts.map((p) => ({ id: p.id, to: p.to, text: (p.from ? (had.find((l) => l.id === p.id)?.text ?? "") : "") + p.text }));

const LIVE = "live-";
/** They are drawn as what they will be: Claude's words, in the order of the page. */
/** Words that Tether put there, for itself or for a persona. They say so in front. null: the person's own. */
export function fromTether(text: string): string | null {
  const said = /^\[From Tether(?:, not typed by the person)?\]\s*/.exec(text);
  return said && text.slice(said[0].length);
}

export const liveRows = (all: readonly Live[]): Row[] => all.filter((l) => l.text.trim()).map((l) => ({ id: LIVE + l.id, at: 0, kind: "claude", text: l.text }));
export const isLive = (id: string): boolean => id.startsWith(LIVE);

/** What came of a message or of Stop, see `talk/send.rs`. */
export type Outcome = "sent" | "handed" | "stands" | "asks" | "works" | "typed" | "unproven" | "nokey" | "version" | "busy" | "ended" | "stopped" | "emptied" | "back" | "runs" | /** the line broke: it may have arrived */ "unsure" | /** there is no line, and nothing was sent */ "line";

// ---------------------------------------------------------------- blocks

/** One call of a tool with what came of it. */
export interface Step { row: Row; result: Row | null }
export interface Work { kind: "work"; id: string; steps: Step[] }
export type Block = { kind: "said" | "text" | "note" | "ran" | "compact" | "turn" | "unknown"; id: string; row: Row; out?: Row[] } | Work;

/** The rows as the blocks of a page. Work between two texts is one block. */
export function blocks(rows: readonly Row[]): Block[] {
  const results = new Map<string, Row>();
  for (const r of rows) if (r.kind === "result" && r.call) results.set(r.call, r);
  const calls = new Set(rows.flatMap((r) => (r.kind === "tool" && r.call ? [r.call] : [])));
  const out: Block[] = [];
  let work: Work | null = null;
  for (const row of rows) {
    if (row.kind === "tool" || row.kind === "thinking" || (row.kind === "result" && !calls.has(row.call ?? ""))) {
      if (!work) {
        work = { kind: "work", id: row.id, steps: [] };
        out.push(work);
      }
      work.steps.push(row.kind === "result" ? { row, result: row } : { row, result: (row.call && results.get(row.call)) || null });
      continue;
    }
    if (row.kind === "result") continue;
    if (row.kind === "turn") {
      if (typeof row.more?.ms === "number") out.push({ kind: "turn", id: row.id, row });
      work = null;
      continue;
    }
    const before = out[out.length - 1];
    if (row.kind === "unknown") {
      // One line for all that stand together, and the work around them goes on.
      if (before?.kind === "unknown") (before.out ??= []).push(row);
      else out.push({ kind: "unknown", id: row.id, row });
      continue;
    }
    work = null;
    if (row.kind === "output") {
      // What a command printed stands under it.
      if (before?.kind === "ran") (before.out ??= []).push(row);
      else out.push({ kind: "note", id: row.id, row });
      continue;
    }
    if (row.kind === "compact" && row.name === "summary" && before?.kind === "compact") {
      (before.out ??= []).push(row);
      continue;
    }
    const kind = ({ person: "said", claude: "text", notice: "note", shell: "ran", command: "ran", compact: "compact" } as const)[row.kind];
    out.push({ kind, id: row.id, row });
  }
  return out;
}

/** What stands in a block of lines nobody knows, each name once. */
export const newKinds = (b: Exclude<Block, Work>): string[] => unknowns([b.row, ...(b.out ?? [])]);

/** Changes when the block has to be drawn anew. */
export const stamp = (b: Block): string =>
  b.kind === "work" ? b.steps.map((s) => s.row.id + (s.result ? "+" : "")).join() : b.id + "|" + (b.out?.length ?? 0) + "|" + (b.row.text?.length ?? 0);

/** How it went, as the terminal has it too: one that failed counts for all, and what has no result yet is open. A thought is neither. */
export function went(steps: readonly Step[]): "failed" | "open" | "ok" | null {
  const did = steps.filter((s) => s.row.kind !== "thinking");
  if (!did.length) return null;
  return did.some((s) => s.result?.failed) ? "failed" : did.some((s) => !s.result) ? "open" : "ok";
}

// ---------------------------------------------------------------- work in one line

const str = (v: unknown): string => (typeof v === "string" ? v : "");
const count = (n: number, one: string, many = one + "s"): string => n + " " + (n === 1 ? one : many);

interface Patch { oldStart?: number; newStart?: number; lines?: unknown }

/** The parts of a change, as Claude wrote them down. */
export function patchOf(result: Row | null): { from: number; lines: string[] }[] {
  const all = result?.more?.structuredPatch;
  if (!Array.isArray(all)) return [];
  return all.map((p: Patch) => ({ from: Number(p?.newStart) || 1, lines: Array.isArray(p?.lines) ? p.lines.filter((l): l is string => typeof l === "string") : [] }));
}

export function changed(step: Step): { file: string; plus: number; minus: number } | null {
  if (step.row.shape !== "change" || !step.result || step.result.failed) return null;
  const input = step.row.more ?? {};
  const file = str(input.file_path) || str(input.notebook_path);
  const lines = patchOf(step.result).flatMap((p) => p.lines);
  // A new file has no parts: all of it is new.
  if (!lines.length && str(input.content)) return { file, plus: str(input.content).replace(/\n$/, "").split("\n").length, minus: 0 };
  return { file, plus: lines.filter((l) => l[0] === "+").length, minus: lines.filter((l) => l[0] === "-").length };
}

export function lasted(ms: number): string {
  const s = Math.round(ms / 1000);
  if (s < 60) return s + " s";
  const m = Math.round(s / 60);
  return m < 60 ? m + " min" : Math.floor(m / 60) + " h" + (m % 60 ? " " + (m % 60) + " min" : "");
}

/** The line at the end of an answer. */
export function turnLine(row: Row, done: string): string {
  const { ms, agents } = row.more ?? {};
  return ["Worked for " + lasted(Number(ms)), done && "done " + done, typeof agents === "number" && agents > 0 && count(agents, "agent") + " still at work then"].filter(Boolean).join(" · ");
}

/** "Read 6 files, ran 2 commands, changed 2 files · +31 −6" */
export function summary(b: Work): string {
  const files = new Set<string>();
  const changes = new Set<string>();
  let commands = 0, web = 0, agents = 0, others = 0, thought = 0, plus = 0, minus = 0, failed = 0;
  for (const s of b.steps) {
    const input = s.row.more ?? {};
    if (s.result?.failed) failed++;
    if (s.row.kind === "thinking") thought++;
    else if (s.row.shape === "command") commands++;
    else if (s.row.shape === "file") files.add(str(input.file_path) || str(input.pattern) || s.row.id);
    else if (s.row.shape === "web") web++;
    else if (s.row.shape === "agent") agents++;
    else if (s.row.shape === "change") {
      const c = changed(s);
      if (c) {
        changes.add(c.file);
        plus += c.plus;
        minus += c.minus;
      } else others++;
    } else others++;
  }
  const parts = [
    files.size && "read " + count(files.size, "file"),
    commands && "ran " + count(commands, "command"),
    changes.size && "changed " + count(changes.size, "file"),
    web && "looked " + (web === 1 ? "once" : web + " times") + " on the web",
    agents && "gave work to " + count(agents, "agent"),
    others && count(others, parts0(b) ? "step" : "other step"),
    thought && b.steps.length === thought && "thought",
  ].filter(Boolean) as string[];
  const text = parts.join(", ");
  return [text[0]?.toUpperCase() + text.slice(1), plus + minus > 0 && `+${plus} −${minus}`, failed && failed + " failed"].filter(Boolean).join(" · ");
}
/** Nothing in it has a name of its own. */
const parts0 = (b: Work): boolean => !b.steps.some((s) => ["command", "file", "change", "web", "agent"].includes(s.row.shape ?? ""));

const MCP = /^mcp__(.+?)__(.+)$/;
const oneLine = (s: string): string => s.replace(/\s+/g, " ").trim();

/** A step in one line: what was done, and with what. */
export function stepLine(row: Row): { what: string; with: string } {
  const i = row.more ?? {};
  if (row.kind === "thinking") return { what: "Thought", with: oneLine(row.text ?? "").slice(0, 200) };
  const name = row.name ?? "";
  const m = MCP.exec(name);
  const file = str(i.file_path) || str(i.notebook_path) || str(i.path);
  const known: Record<string, { what: string; with: string }> = {
    Read: { what: "Read", with: file },
    Glob: { what: "Looked for", with: str(i.pattern) },
    Grep: { what: "Searched", with: str(i.pattern) + (str(i.path) ? " in " + str(i.path) : "") },
    Write: { what: "Wrote", with: file },
    Edit: { what: "Changed", with: file },
    NotebookEdit: { what: "Changed", with: file },
    WebFetch: { what: "Opened", with: str(i.url) },
    WebSearch: { what: "Searched", with: str(i.query) },
    AskUserQuestion: { what: "Asked", with: Array.isArray(i.questions) ? i.questions.map((q) => str((q as Record<string, unknown> | null)?.question)).join(" ") : "" },
    ExitPlanMode: { what: "Planned", with: oneLine(str(i.plan)).slice(0, 200) },
  };
  if (Object.prototype.hasOwnProperty.call(known, name)) return known[name];
  if (row.shape === "command") return { what: "Ran", with: str(i.command) };
  if (row.shape === "agent") return { what: name === "Skill" ? "Skill" : "Agent", with: str(i.description) || str(i.skill) || str(i.name) || oneLine(str(i.prompt)).slice(0, 200) };
  const first = Object.values(i).find((v): v is string => typeof v === "string" && v !== "");
  return { what: m ? m[1].replace(/_/g, " ") : name || "Result", with: (m ? m[2].replace(/_/g, " ") + " " : "") + oneLine(first ?? "").slice(0, 200) };
}

// ---------------------------------------------------------------- since you looked

/** What came after a block that was the last when the person left. */
export function since(all: readonly Block[], last: string | null): { before: string; text: string } | null {
  const at = last === null ? -1 : all.findIndex((b) => b.id === last);
  const rest = at < 0 ? [] : all.slice(at + 1);
  if (!rest.length) return null;
  const answers = rest.filter((b) => b.kind === "text").length;
  const files = new Set(rest.flatMap((b) => (b.kind === "work" ? b.steps.flatMap((s) => changed(s)?.file ?? []) : []))).size;
  const questions = rest.flatMap((b) => (b.kind === "work" ? b.steps.filter((s) => s.row.name === "AskUserQuestion") : [])).length;
  const parts = [answers && count(answers, "message"), files && count(files, "changed file"), questions && count(questions, "question")].filter(Boolean);
  return { before: rest[0].id, text: "Since you looked" + (parts.length ? ": " + parts.join(", ") : "") };
}

// ---------------------------------------------------------------- the head

export function stateWord(f: Facts, cards: number): { text: string; needs: boolean } {
  if (f.away) return { text: "No line", needs: false };
  switch (f.state) {
    case "starting": return { text: "Starting", needs: false };
    case "answers": return { text: "Working", needs: false };
    case "asks": return { text: cards ? "Needs you" : "Needs you in the terminal", needs: true };
    case "failed": return { text: "Broke off", needs: true };
    case "ended": return { text: "Ended", needs: false };
    default: return { text: f.background ? "Ready, something runs beside it" : "Ready", needs: false };
  }
}

/** What to say where the page may show another conversation than its terminal. */
export const unsure = (f: Facts): string => (f.guessed && f.state !== "starting" && f.state !== "ended" ? "May be an older conversation than the one in the terminal" : "");

/** The names of what this Tether does not know, for the count. */
export const unknowns = (rows: readonly Row[]): string[] => [...new Set(rows.flatMap((r) => (r.kind === "unknown" && r.name ? [r.name] : [])))];

// ---------------------------------------------------------------- find

/** What was given to a tool, as its step shows it. Nothing of it is left out: who reads a step has seen it. */
export function givenTo(row: Row): string {
  if (row.kind !== "tool") return "";
  const all = Object.entries(row.more ?? {});
  const line = ([k, v]: [string, unknown]) => k + ": " + (typeof v === "string" ? v : JSON.stringify(v, null, 1));
  const command = row.shape === "command" ? row.more?.command : null;
  if (typeof command !== "string") return all.map(line).join("\n");
  return [command, ...all.filter(([k]) => k !== "command").map(line)].join("\n");
}

const stepShows = (s: Step): string => [Object.values(stepLine(s.row)).join(" "), s.row.kind === "thinking" ? s.row.text : givenTo(s.row), s.result?.text, ...patchOf(s.result).flatMap((p) => p.lines)].filter(Boolean).join("\n");

/** The blocks that show these words, in the order of the page. `shows`: what Claude's text is on the page.
 *  What the page does not show is not found either, or it would point at nothing. */
export function found(all: readonly Block[], words: string, shows: (text: string) => string): string[] {
  const w = words.trim().toLowerCase();
  if (!w) return [];
  const of = (b: Block): string => {
    if (b.kind === "work") return b.steps.map(stepShows).join("\n");
    const text = b.row.text ?? "";
    if (b.kind === "text") return shows(text);
    if (b.kind === "unknown") return newKinds(b).join("\n");
    const out = (b.out ?? []).map((o) => (b.kind === "compact" ? shows(o.text ?? "") : (o.text ?? "")));
    return [b.kind === "ran" ? b.row.name : "", b.kind === "compact" && b.row.name === "summary" ? shows(text) : text, ...out].join("\n");
  };
  return all.filter((b) => of(b).toLowerCase().includes(w)).map((b) => b.id);
}

/** So near to the end counts as at the end. */
const NEAR = 40;
/** `left`: what lies below the window. `grew`: how much of it the line "Working" has added since the page was at its end. */
export const isAtEnd = (left: number, grew = 0): boolean => left - Math.max(0, grew) < NEAR;
