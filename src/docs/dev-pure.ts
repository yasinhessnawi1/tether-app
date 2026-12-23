// Rules of a project's dev server. No DOM and no backend, so they can be table-tested.
import { webAddress } from "../remote/pure";
import { HERE } from "../platform";

/** How a project starts. Without a `url` it is an app with a window of its own. */
export interface DevServer { command: string; url: string | null; }

/** The port of a server on this computer; null for any other address. */
export function localPort(url: string): number | null {
  const ok = webAddress(url);
  if (!ok) return null;
  const u = new URL(ok);
  if (!/^(localhost|127\.0\.0\.1|\[::1\]|.+\.localhost)$/.test(u.hostname)) return null;
  return Number(u.port) || (u.protocol === "https:" ? 443 : 80);
}

/** What was typed, or found by Claude, as a server that can be saved; a text says what is wrong. */
export function devServer(command: string, address: string): DevServer | string {
  const c = command.trim();
  if (!c) return "Write the command that starts it.";
  // it is typed into a shell: a line break would run something the person did not see
  if (/[\x00-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/.test(c) || c.length > 1000) return "The command must be one plain line.";
  if (!address.trim()) return { command: c, url: null };
  const url = webAddress(address);
  if (!url || localPort(url) === null) return "The address must be on " + HERE + ", such as localhost:3000.";
  return { command: c, url };
}

/** The file Claude leaves its answer in; null when it is no answer. */
export function foundServer(text: string): DevServer | null {
  try {
    const v = JSON.parse(text) as { command?: unknown; url?: unknown } | null;
    if (!v || typeof v.command !== "string") return null;
    const s = devServer(v.command, typeof v.url === "string" ? v.url : "");
    return typeof s === "string" ? null : s;
  } catch {
    return null;
  }
}

/** A first guess from `package.json` and the lock file beside it; the person sees it before it is used. */
export function guessServer(packageJson: string, files: readonly string[]): { command: string; address: string } | null {
  let scripts: Record<string, unknown>;
  try {
    scripts = (JSON.parse(packageJson) as { scripts?: Record<string, unknown> } | null)?.scripts ?? {};
  } catch {
    return null;
  }
  const name = ["dev", "start", "serve"].find((n) => typeof scripts[n] === "string");
  if (!name) return null;
  const has = (f: string) => files.includes(f);
  const tool = has("pnpm-lock.yaml") ? "pnpm" : has("yarn.lock") ? "yarn" : has("bun.lock") || has("bun.lockb") ? "bun" : "npm";
  const line = String(scripts[name]);
  const port = /(?:--port|-p)[ =](\d{2,5})\b/.exec(line)?.[1] ?? (/\bnext\b/.test(line) ? "3000" : /\bvite\b/.test(line) ? "5173" : "");
  return { command: `${tool} run ${name}`, address: port && "localhost:" + port };
}

export function parseServers(raw: string | null): Record<string, DevServer> {
  const out: Record<string, DevServer> = {};
  try {
    const v: unknown = JSON.parse(raw ?? "{}");
    if (!v || typeof v !== "object" || Array.isArray(v)) return out;
    for (const [k, s] of Object.entries(v as Record<string, Partial<DevServer> | null>)) {
      const ok = typeof s?.command === "string" ? devServer(s.command, typeof s.url === "string" ? s.url : "") : "";
      if (typeof ok !== "string") out[k] = ok;
    }
  } catch {
    /* none */
  }
  return out;
}

/** What the small session is asked. It only looks: Tether starts the server, after the person has seen the command. */
export function findPrompt(answerFile: string): string {
  return (
    "Find out how this project's development server (or its desktop app) is started on this computer. Read the README, package files and scripts. " +
    "Do not start anything, install anything or change any file of the project. " +
    `Then write one JSON object to ${answerFile}: {"command": "<one shell line, run from this folder>", "url": "<the local address it answers on, or null for a desktop app>"}. ` +
    "If it needs a step first, such as installing packages, say so in one sentence here and leave it out of the command."
  );
}
