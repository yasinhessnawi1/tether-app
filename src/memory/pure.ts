// When a Mac is about to run out of memory, and what to say. Import-free, so it can be table-tested.

export interface Program { pid: number; name: string; bytes: number; session: number | null; folder: string | null }
export interface Memory { total: number; level: number; sessions: Record<string, number>; top: Program[] }

const GB = 1024 ** 3;

export const size = (b: number): string => (b >= GB ? (b / GB).toFixed(1) + " GB" : Math.round(b / 1024 ** 2) + " MB");

/** From here on a session's row shows what it uses. */
export const worthShowing = (b: number): boolean => b >= GB;

/**
 * 0: fine. 1: one program takes a large part while memory is short. 2: about to run out.
 * A single program near the size of the whole memory counts before the system complains:
 * it can grow faster than the system says so.
 */
export function danger(m: Memory): 0 | 1 | 2 {
  if (!m.total) return 0;
  const most = (m.top[0]?.bytes ?? 0) / m.total;
  if (m.level >= 4 || most >= 0.9) return 2;
  return most >= 0.6 || (m.level >= 2 && most >= 0.3) ? 1 : 0;
}

const last = (p: string) => p.slice(p.lastIndexOf("/") + 1);

/** "python3.11 uses 11.3 GB" and where: the session that started it, or else its folder. */
export function describe(p: Program, title: (pid: number) => string | null): string {
  const from = p.session === null ? null : title(p.session);
  return `${p.name} uses ${size(p.bytes)}` + (from ? ` in "${from}"` : p.folder ? ` in the folder ${last(p.folder)}` : "");
}
