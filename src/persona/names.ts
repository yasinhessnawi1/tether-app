import type { PersonaOne } from "../api";
import { h } from "../dom";
import { nameNote } from "./pure";

/** More than so many stand in a list. */
const ROW = 5;

export interface Names {
  el: HTMLElement;
  draw(all: PersonaOne[], front: string, awake: string[]): void;
}

/** The row of names above the talk: to whom the person turns. To look at one wakes nobody. */
export function mountNames(go: (id: string, stay: boolean) => void): Names {
  const el = h("div", { class: "psn-names", hidden: true });
  let as = "";
  return {
    el,
    draw(all, front, awake) {
      const now = JSON.stringify([all, front, awake]);
      if (now === as) return;
      as = now;
      el.hidden = all.length < 2;
      const had = el.contains(document.activeElement);
      const note = (o: PersonaOne) => nameNote(o, awake.includes(o.id));
      if (all.length > ROW) {
        const pick = h("select", { class: "ses-select", "aria-label": "Who you talk to" }, all.map((o) => h("option", { value: o.id }, o.name + (note(o) && ` (${note(o)})`))));
        pick.value = front;
        pick.addEventListener("change", () => go(pick.value, true));
        el.replaceChildren(pick);
        if (had) pick.focus();
        return;
      }
      const row = h("div", { class: "psn-tabs", role: "tablist", "aria-label": "Who you talk to" });
      for (const o of all) {
        const is = o.id === front;
        row.append(
          h(
            "button",
            { class: "psn-name" + (is ? " is-front" : ""), type: "button", role: "tab", "aria-selected": String(is), tabIndex: is ? 0 : -1, "data-id": o.id, onClick: () => go(o.id, false) },
            h("span", null, o.name),
            note(o) && h("span", { class: "psn-dim" }, note(o)),
          ),
        );
      }
      row.addEventListener("keydown", (e) => {
        const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
        const at = all.findIndex((o) => o.id === front);
        const to = e.key === "Home" ? all[0] : e.key === "End" ? all[all.length - 1] : step ? all[(at + step + all.length) % all.length] : null;
        if (!to || e.metaKey || e.ctrlKey || e.altKey) return;
        e.preventDefault();
        go(to.id, true);
      });
      el.replaceChildren(row);
      if (had) row.querySelector<HTMLElement>("[tabindex='0']")?.focus();
    },
  };
}
