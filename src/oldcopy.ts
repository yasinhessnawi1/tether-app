// A file of another machine that does not answer is shown as it was fetched last. The person is told so.

/** So long nothing more is said about one machine: a page with ten pictures asks for all of them at once. */
const QUIET = 3_000;

export class OldCopies {
  private last = new Map<string, number>();
  /** Set once by the window. `changed`: when this state of the file was written. */
  tell: ((machine: string, path: string, changed: number) => void) | null = null;

  /** `old`: null for a file that is as it is over there. */
  saw(machine: string, path: string, old: number | null, now = Date.now()): void {
    const before = this.last.get(machine);
    if (old === null || (before !== undefined && now - before < QUIET)) return;
    this.last.set(machine, now);
    this.tell?.(machine, path, old);
  }
}

export const oldCopies = new OldCopies();

export function oldCopyText(machine: string, path: string, changed: number): string {
  const at = new Date(changed).toLocaleString(undefined, { day: "numeric", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit" });
  return `${machine} does not answer. "${path.split(/[\\/]/).pop()}" is shown as it was fetched last, written ${at}. It may be older than the file over there.`;
}
