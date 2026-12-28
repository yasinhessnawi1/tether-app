import { h } from "../dom";
import { icon, sign, type Sign } from "../ui/icons";

/** A button without a frame, for what is not the next step. */
export const quiet = <T extends HTMLElement>(button: T): T => {
  button.className = "tk-quiet";
  return button;
};

/** What the person opened and closed, by the key of its line. The side is drawn anew at each change, and this stays. */
export interface Folds {
  get(key: string): boolean | undefined;
  /** undefined: as it is by itself. */
  set(key: string, open: boolean | undefined): void;
}

/** More lines than this are of projects that are gone. */
const MOST = 200;
/** Of one persona, also after a restart. Only the keys of lines are kept, and no name. */
export function foldsOf(id: string): Folds {
  const store = "tether.persona.lines." + id;
  let all: Record<string, unknown> = {};
  try {
    all = Object(JSON.parse(localStorage.getItem(store) ?? "{}"));
  } catch {
    /* each as it is by itself */
  }
  const own = (key: string) => (Object.prototype.hasOwnProperty.call(all, key) ? all[key] : undefined);
  return {
    get: (key) => (typeof own(key) === "boolean" ? (own(key) as boolean) : undefined),
    set(key, open) {
      delete all[key];
      if (open !== undefined) all[key] = open;
      try {
        localStorage.setItem(store, JSON.stringify(Object.fromEntries(Object.entries(all).slice(-MOST))));
      } catch {
        /* until the restart */
      }
    },
  };
}

/** A line that opens. `says`: what of it matters while it is closed. */
export function fold(folds: Folds, key: string, o: { title: string; says?: string; warns?: boolean; open?: boolean; class?: string }, ...inside: (Node | false | null)[]): HTMLDetailsElement {
  const el = h(
    "details",
    { class: "psn-fold " + (o.class ?? ""), open: folds.get(key) ?? o.open ?? false },
    h("summary", { "data-key": "fold " + key }, icon("closed"), h("span", { class: "psn-title" }, o.title), " ", o.says && h("span", { class: "psn-says" + (o.warns ? " is-warned" : ""), title: o.says }, o.says)),
    h("div", { class: "psn-in" }, inside),
  );
  // Before it opens or closes. A `toggle` comes later, also for one that was only made open.
  el.querySelector("summary")!.addEventListener("click", () => folds.set(key, !el.open));
  return el;
}

/** Something that opens where it is: all of the line is the button. */
export const line = (key: string, o: { sign?: Sign; text: string; about: string; title?: string }, run: () => void): HTMLButtonElement =>
  h("button", { class: "psn-line", type: "button", "data-key": key, title: o.title, onClick: run }, o.sign && sign(o.sign), h("span", { class: "psn-what" }, h("span", null, o.text), " ", h("span", { class: "psn-dim" }, o.about)));
