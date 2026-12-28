// The parts at the left of a settings window, for this device and for another one.
import { h } from "../dom";
import { stepIn } from "../ui/menu-pure";
import { who } from "../ui/who";

export function partsNav(all: readonly (readonly [id: string, name: string])[], go: (id: string) => void): { el: HTMLElement; mark(id: string): void; focus(id: string): void } {
  const names = all.map(([id, name]) => {
    const b = h("button", { type: "button", "data-agent": "free" }, name);
    b.addEventListener("click", () => {
      // A click alone gives no button the keyboard on a Mac.
      if (who().person) b.focus();
      go(id);
    });
    return b;
  });
  const el = h("nav", { "aria-label": "Parts of the settings" }, names);
  el.addEventListener("keydown", (e) => {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    const to = stepIn(names.length, names.indexOf(document.activeElement as HTMLButtonElement), e.key);
    if (to === null) return;
    e.preventDefault();
    names[to].focus();
    go(all[to][0]);
  });
  return {
    el,
    mark: (id) => names.forEach((b, i) => (all[i][0] === id ? b.setAttribute("aria-current", "true") : b.removeAttribute("aria-current"))),
    focus: (id) => names[all.findIndex(([x]) => x === id)]?.focus(),
  };
}
