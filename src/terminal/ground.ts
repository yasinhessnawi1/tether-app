// What a program hears about the ground it writes on. One that adapts to light and dark asks at its start, and can
// ask to be told of a change (mode 2031). xterm.js 6 knows neither. Import-free, so the answers can be tested.

type Mode = "dark" | "light";

export class Ground {
  /** The program wants to hear of a change. */
  private wants = false;

  constructor(private mode: Mode) {}

  /** `CSI ? … h` and `l`. The other modes in it are for the terminal. */
  set(modes: readonly (number | number[])[], on: boolean): void {
    if (modes.includes(2031)) this.wants = on;
  }

  /** The program is gone, or the terminal starts anew. */
  forget(): void {
    this.wants = false;
  }

  /** `CSI ? 2031 $ p`: that the mode is known, and whether it is on. Null for a question about another one. */
  known(modes: readonly (number | number[])[]): string | null {
    return modes[0] === 2031 ? `\x1b[?2031;${this.wants ? 1 : 2}$y` : null;
  }

  /** `CSI ? 996 n`: is it dark? Null for another question. */
  asked(what: readonly (number | number[])[]): string | null {
    return what[0] === 996 ? this.said() : null;
  }

  /** The ground is this now. What to tell the program, null for nothing: it does not listen, or nothing changed. */
  is(mode: Mode): string | null {
    const changed = mode !== this.mode;
    this.mode = mode;
    return changed ? this.again() : null;
  }

  /** What was sent while old output was read again never arrived: tell a program that listens once more. */
  again(): string | null {
    return this.wants ? this.said() : null;
  }

  private said(): string {
    return `\x1b[?997;${this.mode === "dark" ? 1 : 2}n`;
  }
}
