// One line of buttons that never wraps: what does not fit is under "⋯" at its end, with all that a right click offers.
import "./fit.css";
import { h } from "../dom";
import { fits } from "./fit-pure";
import { icon } from "./icons";
import { openMenu, type MenuItem, type MenuLine } from "./menu";

export type At = Pick<MouseEvent, "clientX" | "clientY">;
export interface Entry {
  el: HTMLElement;
  /** As the menu names it, when it is not in the line. */
  label: string;
  /** `at`: where a menu of its own would lie. */
  open(at: At): void;
  /** What a right click offers. In a menu nothing can be clicked that way, so the menu leads there. */
  menu?(): MenuLine[];
}

const GAP = 4;

/** `more`: what else the menu at the end has. Without that, and when all fits, there is no such button. */
export function lineOf(cls: string, name: string, more: () => MenuLine[]): { el: HTMLElement; set(first: HTMLElement | null, all: Entry[]): void } {
  const row = h("div", { class: "fit-row" });
  const end = h("button", { class: "ses-icon-btn fit-more", type: "button", title: name, "aria-label": name, "aria-haspopup": "menu" }, icon("more"));
  const el = h("div", { class: "fit-line " + cls }, row, end);
  let all: Entry[] = [];
  let lead: HTMLElement | null = null;
  let shown = 0;
  let had = "";

  const measure = () => {
    if (!el.offsetParent) return;
    for (const e of all) e.el.classList.remove("fit-out");
    end.classList.remove("fit-out");
    const own = (x: HTMLElement) => x.getBoundingClientRect().width;
    const room = row.clientWidth - (lead ? own(lead) + GAP : 0);
    shown = fits(all.map((e) => own(e.el)), GAP, room);
    all.forEach((e, i) => e.el.classList.toggle("fit-out", i >= shown));
    end.classList.toggle("fit-out", shown === all.length && more().length === 0 && !all.some((e) => e.menu));
  };
  const at = () => {
    const r = end.getBoundingClientRect();
    return [r.left, r.bottom + 2] as const;
  };
  const place = (): At => ({ clientX: at()[0], clientY: at()[1] });
  end.addEventListener("click", () => {
    const out: MenuItem[] = all.slice(shown).map((e) => ({ label: e.label, action: () => e.open(place()) }));
    const change = all.filter((e) => e.menu);
    const items: MenuLine[] = [
      ...out,
      ...more().map((m, i) => (i === 0 && out.length && "action" in m ? { ...m, separatorBefore: true } : m)),
      ...(change.length ? [{ label: "Change a button...", separatorBefore: true, action: () => openMenu(...at(), change.map((e) => ({ label: e.label, action: () => openMenu(...at(), e.menu!()) }))) }] : []),
    ];
    openMenu(...at(), items);
  });
  // Another width, or another size of text, which the height follows.
  new ResizeObserver(() => {
    const now = el.clientWidth + " " + el.clientHeight;
    if (now === had) return;
    had = now;
    measure();
  }).observe(el);

  return {
    el,
    set(first, next) {
      lead = first;
      all = next;
      row.replaceChildren(...(first ? [first] : []), ...next.map((e) => e.el));
      for (const e of next) {
        e.el.addEventListener("click", (ev) => e.open(ev));
        if (e.menu) e.el.addEventListener("contextmenu", (ev) => (ev.preventDefault(), openMenu(ev.clientX, ev.clientY, e.menu!())));
      }
      measure();
    },
  };
}
