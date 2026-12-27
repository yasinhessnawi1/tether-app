// The one menu of the app. It takes the keyboard while it is open and gives it back: arrows, Home, End, first
// letters, Enter, Escape. What cannot be used now stays readable, and says why in its own words.
import "./menu.css";
import { h } from "../dom";
import { isModalOpen, pageMoved } from "../sessions/modal";
import { icon } from "./icons";
import { startsWith, stepIn } from "./menu-pure";
import { refocus } from "./refocus";
import { madeNow, who } from "./who";

export interface MenuItem {
  label: string;
  action: () => void;
  disabled?: boolean;
  separatorBefore?: boolean;
  /** A choice, and whether it holds: it gets a tick. */
  on?: boolean;
  /** What a session may do with this entry, whatever holds for the menu, see drive/pure. */
  agent?: "free" | "each" | "never";
}
/** What the lines below it are about. */
export interface MenuHeading {
  heading: string;
}
/** Lines that only say something. `private`: a session does not read it. */
export interface MenuFacts {
  facts: { name: string; text: string; private?: boolean }[];
}
export type MenuLine = MenuItem | MenuHeading | MenuFacts;

/** Letters typed closer together than this are one word. */
const TYPING_MS = 700;
const EDGE = 4;

let shut: (() => void) | null = null;
/** Where the open menu lies. */
let at: DOMRect | null = null;

/** Something of the page has to be seen here, where a web view would lie over it. */
export function covered(r: { x: number; y: number; width: number; height: number }): boolean {
  return isModalOpen() || (at !== null && at.left < r.x + r.width && at.right > r.x && at.top < r.y + r.height && at.bottom > r.y);
}

function line(it: MenuLine, ticks: boolean): HTMLElement {
  if ("heading" in it) return h("div", { class: "ses-menu-head", role: "presentation" }, it.heading);
  if ("facts" in it)
    return h(
      "dl",
      { class: "ses-menu-facts" },
      it.facts.map((f) => h("div", f.private ? { "data-private": "" } : null, h("dt", null, f.name), h("dd", null, f.text))),
    );
  const row = h("button", { class: "ses-menu-item", type: "button", role: it.on === undefined ? "menuitem" : "menuitemcheckbox" }, ticks && h("span", { class: "ses-menu-tick" }, it.on && icon("tick")), h("span", null, it.label));
  if (it.disabled) row.disabled = true;
  if (it.on !== undefined) row.setAttribute("aria-checked", String(it.on));
  if (it.agent) row.dataset.agent = it.agent;
  return row;
}

/** At a place in the window. A click beside it, Escape, and another window in front close it. `agent`: what a session may press in it without a yes. */
export function openMenu(x: number, y: number, items: MenuLine[], agent: "ask" | "each" | "never" = "each"): () => void {
  shut?.();
  const menu = h("div", { class: "ses-menu", role: "menu", "data-agent": agent, tabIndex: -1 });
  madeNow(menu);
  const before = document.activeElement;
  let typed = "";
  let typedAt = 0;
  const close = () => {
    if (shut !== close) return;
    shut = null;
    at = null;
    const had = menu.contains(document.activeElement);
    menu.remove();
    pageMoved();
    if (had) refocus(before);
    document.removeEventListener("mousedown", onDown, true);
    window.removeEventListener("keydown", onKey, true);
    window.removeEventListener("blur", close);
    window.removeEventListener("resize", close);
  };
  const onDown = (e: MouseEvent) => {
    if (!menu.contains(e.target as Node)) close();
  };
  const usable = () => Array.from(menu.querySelectorAll<HTMLButtonElement>(".ses-menu-item:not(:disabled)"));
  const onKey = (e: KeyboardEvent) => {
    const eaten = () => {
      e.preventDefault();
      e.stopPropagation();
    };
    if (e.key === "Escape") {
      eaten();
      return close();
    }
    // One that a session opened has no keys: the person types somewhere else.
    if (!menu.contains(document.activeElement) || e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.key === "Tab") {
      eaten();
      return close();
    }
    const rows = usable();
    const now = rows.indexOf(document.activeElement as HTMLButtonElement);
    let to = stepIn(rows.length, now, e.key);
    if (to === null && e.key.length === 1 && (e.key !== " " || (typed && e.timeStamp - typedAt < TYPING_MS))) {
      typed = e.timeStamp - typedAt < TYPING_MS ? typed + e.key : e.key;
      typedAt = e.timeStamp;
      to = startsWith(rows.map((r) => r.textContent ?? ""), now, typed);
      eaten();
    }
    if (to === null) return;
    eaten();
    rows[to]?.focus();
  };

  const ticks = items.some((it) => "on" in it && it.on !== undefined);
  for (const it of items) {
    if ("separatorBefore" in it && it.separatorBefore && menu.firstChild) menu.appendChild(h("div", { class: "ses-menu-sep", role: "separator" }));
    const el = line(it, ticks);
    if ("action" in it)
      el.addEventListener("click", () => {
        close();
        try {
          it.action();
        } catch (err) {
          console.error(err);
        }
      });
    menu.appendChild(el);
  }
  menu.addEventListener("contextmenu", (e) => e.preventDefault());
  document.body.appendChild(menu);
  const r = menu.getBoundingClientRect();
  const left = Math.max(EDGE, Math.min(x, window.innerWidth - r.width - EDGE));
  const top = Math.max(EDGE, Math.min(y, window.innerHeight - r.height - EDGE));
  menu.style.left = left + "px";
  menu.style.top = top + "px";
  at = new DOMRect(left, top, r.width, r.height);
  shut = close;
  pageMoved();
  document.addEventListener("mousedown", onDown, true);
  window.addEventListener("keydown", onKey, true); // before a dialog that it lies over
  window.addEventListener("blur", close);
  window.addEventListener("resize", close);
  if (who().person) menu.focus({ preventScroll: true });
  return close;
}
