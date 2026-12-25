import { listen } from "@tauri-apps/api/event";
import { api } from "../api";
import { before, changed, changedBefore, read, remembered, signature, whole, type Change, type Entries, type Mine } from "./pure";

/** What the old keys held when they were last looked at. */
const LS_BEFORE = "tether.own.before";
/** Longer than any disk takes. After it the window opens with what was there before. */
const START_MS = 4000;

let all: Entries = [];
let now: Mine = read(all);
const hear = new Set<() => void>();
let unsaid: string[] = [];
let say = (text: string): void => void unsaid.push(text);
/** Everything that goes to the file, one after the other. */
let turn: Promise<unknown> = Promise.resolve();
let writing = 0;
let missed = false;

const get = (key: string): string | null => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};

function set(next: Entries): void {
  all = next;
  now = read(all);
}

/** Another state of the file. Whoever shows something of it hears that only when it is another one. */
function take(next: Entries): void {
  if (signature(next) === signature(all)) return;
  set(next);
  for (const f of hear) f();
}

const inTurn = <T>(f: () => Promise<T>): Promise<T> => {
  const p = turn.then(f);
  turn = p.catch(() => undefined);
  return p;
};

function reload(): void {
  void inTurn(async () => {
    const shown = await api.ownOpen(null);
    // A change made meanwhile is not in it yet: read again after that one is written.
    if (writing > 0) missed = true;
    else take(shown.all);
  }).catch(() => undefined); // what is on screen stands
}

/** The settings, before anything is drawn. Never rejects: then those from before are used. */
export async function loadOwn(): Promise<void> {
  const old = before(get);
  const kept = old.map((o): Entries[number] => [o.kind, o.key, o.value]);
  let done = false;
  let late = false;
  const open = inTurn(async () => {
    const shown = await api.ownOpen(old);
    const since = changedBefore(get(LS_BEFORE), old);
    if (since.length) await api.ownPut(since);
    try {
      localStorage.setItem(LS_BEFORE, remembered(old));
    } catch {
      /* what an older Tether changes is then not seen */
    }
    const next = changed(shown.all, since);
    if (late) take(next);
    else set(next);
    done = true;
    if (shown.damaged) say("Tether's own settings could not be read. The file was kept as " + shown.damaged + ", and the settings from before are back. Sharing is off.");
  }).catch((e: unknown) => {
    say("Tether's own settings could not be read: " + String(e));
  });
  await Promise.race([open, new Promise<void>((r) => window.setTimeout(r, START_MS))]);
  if (!done) set(kept);
  late = true;
}

/** From now on: what another Tether changed, and what goes wrong. */
export function followOwn(trouble: (text: string) => void): void {
  say = trouble;
  for (const text of unsaid) trouble(text);
  unsaid = [];
  listen("tether://own", reload).then(reload, (e: unknown) => void api.log("error", "listen own: " + String(e)));
}

export const mine = (): Mine => now;

/** Counts at once here; the file follows. */
export function putOwn(some: Change[]): void {
  if (!some.length) return;
  const changes = whole(some);
  set(changed(all, changes));
  writing++;
  void inTurn(() => api.ownPut(changes))
    .catch((e: unknown) => say("This could not be saved: " + String(e)))
    .then(() => {
      writing--;
      if (writing > 0 || !missed) return;
      missed = false;
      reload();
    });
}

/** `f` hears when the settings changed other than through `putOwn` here. */
export function onOwn(f: () => void): void {
  hear.add(f);
}
