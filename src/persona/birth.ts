import { api, type PersonaDraft } from "../api";
import { h } from "../dom";
import { calmButton } from "./button";

/** What the person says that the project is for, in characters. The same as in Rust. */
const GOAL = 300;
const WAIT_MS = 400;

export interface Birth {
  el: HTMLElement;
  focus(): void;
}

/** Who the keeper of a project would be, to read before there is one. Only the button makes it, and exactly the one that stands here. */
export function mountBirth(project: { id: string; name: string }, acts: { close(): void; born(id: string): void; failed(e: unknown): void; went(): void }): Birth {
  let looked = 0;
  let wait: number | null = null;
  let making = false;

  const goal = h("input", { class: "ses-input", type: "text", maxLength: GOAL, "aria-label": `What ${project.name} is for`, placeholder: "In a line, if you like" });
  const text = h("div", null, h("p", { class: "psn-dim" }, "Looking."));
  const foot = h("div", { class: "psn-foot" });
  const cancel = h("button", { class: "ses-btn ses-small", type: "button", onClick: acts.close }, "Cancel");
  foot.append(cancel);

  const lines = (title: string, all: string[]) => [h("h5", null, title), h("ul", { class: "psn-lines" }, all.map((l) => h("li", null, l)))];
  const make = async (d: PersonaDraft, of: string) => {
    if (making) return;
    making = true;
    acts.went();
    try {
      acts.born(await api.personaBirth(project.id, of, d.sha));
    } catch (e) {
      acts.failed(e);
      void look();
    } finally {
      making = false;
    }
  };
  const look = async () => {
    const n = ++looked;
    const of = goal.value;
    // What stood here is not what would be made now.
    foot.replaceChildren(cancel);
    try {
      const d = await api.personaDraft(project.id, of);
      if (n !== looked) return;
      const c = d.character;
      text.replaceChildren(
        h("h3", null, d.name),
        h("p", null, c.role),
        ...c.background.map((l) => h("p", null, l)),
        ...lines("It keeps to", [...c.constraints, ...d.shared]),
        ...lines("It knows of itself", c.self_facts),
        ...lines("It thinks that", c.worldview),
      );
      foot.replaceChildren(calmButton("Create this keeper", () => void make(d, of)), cancel);
    } catch (e) {
      if (n === looked) acts.failed(e);
    }
  };
  goal.addEventListener("input", () => {
    looked++;
    foot.replaceChildren(cancel);
    if (wait !== null) window.clearTimeout(wait);
    wait = window.setTimeout(() => void look(), WAIT_MS);
  });
  void look();

  const el = h(
    "div",
    { class: "psn-page psn-birth" },
    h("h2", null, `A keeper for ${project.name}`),
    h("p", { class: "psn-dim" }, "It looks after this one project and is told nothing of the others, neither their names nor how many there are. It thinks on the same accounts, with the same model and the same switch. One is awake at a time; one that sleeps uses nothing. It finds what you told the one above all projects about this one, but not what that one answered."),
    h("h3", null, `What ${project.name} is for`),
    h("div", { class: "psn-add" }, goal),
    text,
    foot,
  );
  // Escape leads back, as on the other pages.
  el.addEventListener("keydown", (e) => {
    if (e.key !== "Escape" || e.isComposing) return;
    e.preventDefault();
    e.stopPropagation();
    acts.close();
  });
  return { el, focus: () => goal.focus() };
}

/** At the end of a keeper's side: the person wants it no more. It is asked once. */
export function leaving(run: () => void): HTMLElement {
  const el = h("section", { class: "psn-leave", "aria-label": "This keeper" });
  const rest = () => {
    el.replaceChildren(h("button", { class: "ses-btn ses-small", type: "button", onClick: ask }, "Give up this keeper"));
  };
  const back = () => {
    rest();
    el.querySelector("button")?.focus();
  };
  const ask = () => {
    const no = h("button", { class: "ses-btn ses-small", type: "button", onClick: back }, "Leave it");
    el.replaceChildren(
      h(
        "div",
        { class: "psn-sure" },
        h("div", null, "It goes to sleep and out of the row of names, and its character is deleted. What you two said stays on this computer, and is there when you create one for this project again."),
        h("div", { class: "psn-foot" }, calmButton("Give it up", () => { rest(); run(); }), no),
      ),
    );
    no.focus();
  };
  el.addEventListener("keydown", (e) => {
    if (e.key !== "Escape" || e.isComposing || !el.querySelector(".psn-sure")) return;
    e.preventDefault();
    e.stopPropagation();
    back();
  });
  rest();
  return el;
}
