// The menu bar shows what is on, and greys out what can do nothing now. The page knows both and tells it, after
// everything that may have changed them; only what is new goes over.

export interface MenuState { id: string; /** It has a tick; null for a line that never has one. */ on: boolean | null; can: boolean }

/** What the menu was told last. No page in here, so that it can be tested as a table. */
export class Told {
  private readonly was = new Map<string, string>();

  /** Those of `now` that stand otherwise than it was told. */
  news(now: readonly MenuState[]): MenuState[] {
    return now.filter((s) => {
      const text = s.on + " " + s.can;
      if (this.was.get(s.id) === text) return false;
      this.was.set(s.id, text);
      return true;
    });
  }

  /** It may stand otherwise by now: this line, or all of them. */
  forget(id?: string): void {
    if (id === undefined) this.was.clear();
    else this.was.delete(id);
  }
}

const SOON_MS = 50;

export interface MenuBar {
  /** Something may have changed. */
  look(): void;
  /** This line was pressed, and the system has turned its tick by itself. */
  pressed(id: string): void;
}

export function mountMenuBar(now: () => MenuState[], show: (lines: MenuState[]) => Promise<unknown>, wrong: (e: unknown) => void): MenuBar {
  const told = new Told();
  let timer = 0;
  // One after the other, or an older one could come last.
  let turn: Promise<unknown> = Promise.resolve();
  const send = () => {
    timer = 0;
    const lines = told.news(now());
    if (!lines.length) return;
    turn = turn
      .then(() => show(lines))
      .catch((e: unknown) => {
        told.forget();
        wrong(e);
      });
  };
  const look = () => void (timer ||= window.setTimeout(send, SOON_MS));
  for (const kind of ["click", "keyup", "focusin", "tether:modal"]) document.addEventListener(kind, look, true);
  // A web page in a tab takes the keyboard from this one.
  for (const kind of ["focus", "blur"]) window.addEventListener(kind, look);
  look();
  return {
    look,
    pressed(id) {
      told.forget(id);
      look();
    },
  };
}
