import "./waits.css";
import { h, relTime } from "../dom";
import type { Ask } from "../notch/pure";
import { drop, setSign, sign } from "../ui/icons";
import { openMenu, type MenuLine } from "../ui/menu";
import { drawn, Hold, laterNow, parseLater, putAside, queue, ROOM, ROWS, type FromList, type FromTab, type Kind, type Later, type Row, type Wait } from "./pure";

const LS_LATER = "tether.waits.later";

export interface WaitsHost {
  /** What waits by the list and by the tabs, as they know it now. */
  list(): FromList[];
  tabs(): FromTab[];
  /** Those of these sessions that the list can speak for now: read, and their machine answers. */
  known(keys: readonly string[]): string[];
  open(w: Wait): void;
  showQuestion(a: Ask): void;
  /** Others are put aside than before. `tabs`: their terminals here. */
  moved(tabs: string[]): void;
  /** Others wait than before, or in another order. */
  changed(): void;
  /** Down from the last row. */
  below(): void;
}

export interface Waits {
  el: HTMLElement;
  /** Something may have changed. */
  look(): void;
  asks(all: Ask[]): void;
  room(waits: boolean): void;
  /** The person has put this one aside, and it asks nothing new. */
  aside(key: string): boolean;
  /** Who waits now, the most urgent first. */
  now(): { key: string; tab: string | null; at: number; kind: Kind; title: string; text: string; error: boolean; open(): void }[];
  /** The times go on. */
  times(): void;
  /** The keyboard comes up from the list. False: nothing is here. */
  fromBelow(): boolean;
}

/** What each terminal here asks, for the session in it alone. */
let asked: ReadonlyMap<string, string> = new Map();
export const ownQuestion = (tab: string): string | null => asked.get(tab) ?? null;

/**
 * "Needs you", above the list. A row only leads to where it is asked: it never answers anything. It is the
 * person's alone, and `look` tells a session only how many there are, and its own question (drive/screen.ts).
 */
export function mountWaits(host: WaitsHost): Waits {
  let asks: Ask[] = [];
  let room = false;
  let later: Later = parseLater(localStorage.getItem(LS_LATER));
  /** When each was first seen, for those that do not say since when. */
  const seen = new Map<string, number>();
  let waiting: Wait[] = [];
  let put: Wait[] = [];
  let rows: Row[] = [];
  let all = false;
  let as = "";
  let stop = "";
  let timer = 0;
  /** What the list and the tabs know of those put aside. */
  let told = JSON.stringify([Object.keys(later).sort(), []]);
  let sidebar: HTMLElement | null = null;
  const hold = new Hold();

  const title = h("h2", { class: "wts-title" }, "Needs you");
  const list = h("div", { class: "wts-list", role: "list" });
  const foot = h("div", { class: "wts-foot" });
  const el = h("section", { class: "wts", "aria-label": "Needs you", "data-agent": "never" }, title, list, foot);
  el.hidden = true;

  const store = (next: Later) => {
    const now = JSON.stringify(next);
    if (now === JSON.stringify(later)) return;
    later = next;
    try {
      localStorage.setItem(LS_LATER, now);
    } catch {
      /* until the next start */
    }
  };

  const who = (all: Wait[]) => all.map((w) => w.key + " " + (w.tab ?? "")).join("\n");
  const look = () => {
    const now = Date.now();
    const found = queue({ asks, list: host.list(), tabs: host.tabs(), room }, seen);
    const there = new Set(found.map((w) => w.key));
    for (const k of seen.keys()) if (!there.has(k)) seen.delete(k);
    for (const w of found) {
      if (!seen.has(w.key)) seen.set(w.key, now);
      w.at ||= seen.get(w.key)!;
    }
    const keys = Object.keys(later);
    if (keys.length) store(laterNow(later, found, new Set([...host.known(keys), ROOM]), now));
    asked = new Map(found.flatMap((w) => (w.tab === null ? [] : [[w.tab, w.text] as const])));
    const before = who(waiting);
    waiting = found.filter((w) => !later[w.key]);
    put = found.filter((w) => later[w.key]);
    const tabs = put.flatMap((w) => (w.tab === null ? [] : [w.tab]));
    const which = JSON.stringify([Object.keys(later).sort(), tabs]);
    if (which !== told) {
      told = which;
      host.moved(tabs);
    }
    if (who(waiting) !== before) host.changed();
    draw();
  };

  /** As it is now: one that asks again in the same words has the same row, and another mark. */
  const today = (w: Wait) => waiting.find((x) => x.key === w.key) ?? w;
  const away = (w: Wait) => {
    store(putAside(later, today(w), Date.now()));
    look();
  };
  const back = () => {
    hold.typed(); // asked for, so nothing holds it
    store({});
    look();
  };

  const isGone = (w: Wait) => rows.some((r) => r.gone && r.wait.key === w.key);
  const menu = (w: Wait, x: number, y: number) => {
    const items: MenuLine[] = [
      { facts: [{ name: w.title, text: w.text, private: true }] },
      { label: w.key === ROOM ? "Open the room" : "Go to it", agent: "never", action: () => host.open(today(w)) },
      ...(w.ask ? [{ label: "Show the question", agent: "never" as const, action: () => host.showQuestion(w.ask!) }] : []),
      { label: "Later", agent: "never", disabled: isGone(w), action: () => away(w) },
    ];
    openMenu(x, y, items);
  };

  const rowEl = ({ wait: w }: Row, fresh: boolean): HTMLElement => {
    const mark = sign(w.error ? "error" : "needs");
    if (fresh && !w.error) drop(mark);
    const go = h(
      "button",
      { class: "wts-go", type: "button", tabIndex: -1 },
      mark,
      h("span", { class: "wts-name" }, w.title),
      h("span", { class: "wts-time" }, relTime(w.at)),
      h("span", { class: "wts-text", title: w.text }, w.text),
    );
    go.addEventListener("click", () => host.open(today(w)));
    const aside = h("button", { class: "ses-btn ses-small wts-later", type: "button", tabIndex: -1, title: "Leave it for now (L). It comes back when it asks something new.", "aria-label": "Later: " + w.title }, "Later");
    aside.addEventListener("click", () => isGone(w) || away(w));
    const row = h("div", { class: "wts-row", role: "listitem", "data-wait": w.key }, go, aside);
    row.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      menu(w, e.clientX, e.clientY);
    });
    return row;
  };
  const rowsNow = () => [...list.children] as HTMLElement[];
  const goOf = (row: HTMLElement | undefined) => row?.querySelector<HTMLElement>(".wts-go");
  const setStop = () => {
    const now = rowsNow();
    const at = now.find((r) => r.dataset.wait === stop) ?? now[0];
    for (const r of now) goOf(r)!.tabIndex = r === at ? 0 : -1;
  };

  const draw = () => {
    window.clearTimeout(timer);
    const left = hold.left(Date.now());
    el.dataset.count = String(waiting.length);
    if (waiting.length <= ROWS) all = false;
    const next = drawn(rows.map((r) => r.wait), waiting, left > 0, all);
    if (left > 0) {
      // Looked at again when nothing moves any more; a button that is down says itself when it is let go.
      if (left < Infinity) timer = window.setTimeout(draw, left + 20);
      // The same elements, or a click that has begun would be lost.
      const now = rowsNow();
      next.forEach((r, i) => {
        if (!r.gone || rows[i].gone) return;
        rows[i] = r;
        as = "";
        now[i].classList.add("is-gone");
        setSign(now[i].querySelector<HTMLElement>(".sign")!, "ready");
      });
      return times();
    }
    const more = waiting.length - next.length;
    const now = JSON.stringify([next.map(({ wait: w }) => [w.key, w.title, w.text, w.error, w.tab, w.ask?.id]), more, all, put.map((w) => w.title)]);
    rows = next;
    if (now === as) return times();
    const had = new Set(rowsNow().map((r) => r.dataset.wait));
    as = now;
    const at = document.activeElement;
    const mine = rowsNow().findIndex((r) => r.contains(at));
    const key = rowsNow()[mine]?.dataset.wait;
    const inFoot = foot.contains(at);
    list.replaceChildren(...next.map((r) => rowEl(r, !had.has(r.wait.key))));
    title.hidden = list.hidden = !next.length;
    const line = (text: string, hint: string, run: () => void) => {
      const b = h("button", { class: "wts-more", type: "button", title: hint }, text);
      b.addEventListener("click", run);
      return b;
    };
    const unfold = () => {
      all = !all;
      hold.typed();
      draw();
    };
    foot.replaceChildren(
      ...(more > 0 || all ? [line(more > 0 ? more + " more" : "Show fewer", "", unfold)] : []),
      ...(put.length ? [line(put.length + " later", "Bring back: " + put.map((w) => w.title).join(", "), back)] : []),
    );
    el.hidden = !next.length && !put.length;
    el.classList.toggle("is-empty", !next.length);
    setStop();
    if (key !== undefined) {
      const to = rowsNow().find((r) => r.dataset.wait === key) ?? rowsNow()[Math.min(mine, next.length - 1)];
      if (to) goOf(to)!.focus({ preventScroll: true });
      else host.below();
    } else if (inFoot) (foot.querySelector<HTMLElement>("button") ?? goOf(rowsNow()[0]))?.focus({ preventScroll: true });
  };

  const times = () => {
    rowsNow().forEach((r, i) => {
      const t = r.querySelector(".wts-time")!;
      const text = rows[i] ? relTime(rows[i].wait.at) : "";
      if (t.textContent !== text) t.textContent = text;
    });
  };

  el.addEventListener("focusin", (e) => {
    const row = (e.target as Element).closest<HTMLElement>(".wts-row");
    if (!row) return;
    stop = row.dataset.wait!;
    setStop();
  });
  list.addEventListener("keydown", (e) => {
    const now = rowsNow();
    const at = now.findIndex((r) => r.contains(e.target as Node));
    if (at < 0 || e.metaKey || e.ctrlKey || e.altKey || e.isComposing) return;
    const go = (i: number) => goOf(now[i])?.focus();
    if (e.key === "ArrowDown") at === now.length - 1 ? host.below() : go(at + 1);
    else if (e.key === "ArrowUp") go(Math.max(0, at - 1));
    else if (e.key === "Home") go(0);
    else if (e.key === "End") go(now.length - 1);
    else if (e.key.toLowerCase() === "l" && !e.repeat) rows[at].gone || away(rows[at].wait);
    else if (e.key === "ArrowRight" || (e.shiftKey && e.key === "F10")) {
      const r = now[at].getBoundingClientRect();
      menu(rows[at].wait, r.left + 24, r.bottom);
    } else return;
    e.preventDefault();
  });

  // What holds the rows: a hand that moves in the sidebar. Only the time is kept, so it costs nothing.
  const watch = () => {
    sidebar = el.closest<HTMLElement>(".lay-sidebar") ?? el;
    sidebar.addEventListener("pointermove", () => hold.moved(Date.now()), { passive: true });
    sidebar.addEventListener("pointerdown", () => hold.pressed(Date.now(), true), { passive: true, capture: true });
    const up = () => {
      if (hold.left(Date.now()) !== Infinity) return;
      hold.pressed(Date.now(), false);
      draw();
    };
    window.addEventListener("pointerup", up, true);
    window.addEventListener("pointercancel", up, true);
    window.addEventListener("blur", up);
    window.addEventListener(
      "keydown",
      () => {
        if (!hold.left(Date.now())) return;
        hold.typed();
        // After the key has done its work.
        window.setTimeout(draw, 0);
      },
      true,
    );
  };
  window.setTimeout(watch, 0);

  return {
    el,
    look,
    asks(next) {
      asks = next;
      look();
    },
    room(waits) {
      if (waits === room) return;
      room = waits;
      look();
    },
    aside: (key) => key in later,
    now: () => waiting.map((w) => ({ key: w.key, tab: w.tab, at: w.at, kind: w.kind, title: w.title, text: w.text, error: w.error, open: () => host.open(today(w)) })),
    times,
    fromBelow() {
      const last = goOf(rowsNow().pop());
      last?.focus();
      return !!last;
    },
  };
}
