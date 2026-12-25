import type { PersonaProject, PersonaShown, Reported } from "../api";
import { h } from "../dom";
import { accountLine, doingWord, kindWord, leftOut, stillLine } from "./pure";

export interface SideActs {
  /** Goes to what a short name stands for. */
  open(ref: string): void;
  quietStill(): void;
  settings(): void;
}

const small = (label: string, key: string, run: () => void) => h("button", { class: "ses-btn ses-small", type: "button", "data-key": key, onClick: run }, label);

const part = (title: string, r: Reported | undefined) => r && h("div", { class: "psn-note" }, h("h5", null, title), h("p", null, r.text));

function project(p: PersonaProject, acts: SideActs): HTMLElement {
  const n = p.notes;
  return h(
    "section",
    { class: "psn-project", "aria-label": p.name },
    h("h3", null, p.name),
    p.waits.map((w) =>
      h("div", { class: "psn-wait is-" + w.kind }, h("div", { class: "psn-what" }, h("div", null, w.ask), h("div", { class: "psn-dim" }, `${kindWord(w)}, since ${w.since}`)), small("Open", w.id, () => acts.open(w.id))),
    ),
    p.more_waits != null && h("div", { class: "psn-dim" }, `${p.more_waits} more wait.`),
    p.sessions.map((s) =>
      h(
        "div",
        { class: "psn-session" },
        h("div", { class: "psn-what" }, h("div", null, s.title || "Without a title"), h("div", { class: "psn-dim" }, h("b", { class: "psn-doing is-" + s.doing.replace(" ", "-") }, doingWord(s.doing)), `, ${s.account}, ${s.machine}, last work ${s.last_worked}`, s.limit_until && `, at its limit until ${s.limit_until}`)),
        small("Open", s.id, () => acts.open(s.id)),
      ),
    ),
    p.more_sessions != null && h("div", { class: "psn-dim" }, `${p.more_sessions} more ${p.more_sessions === 1 ? "session" : "sessions"}.`),
    !p.sessions.length && !p.waits.length && h("div", { class: "psn-dim" }, "No session in the last month."),
    n &&
      h(
        "div",
        { class: "psn-notes" },
        part("Now", n.now),
        part("Needs you", n.needs_you),
        h("div", { class: "psn-dim" }, `${n.now || n.needs_you ? "From" : "Its notes stand in"} ${n.file}, changed ${n.changed}.${n.older_than_the_work ? " Sessions have worked since then." : ""}`),
      ),
  );
}

/** The overview: what stands still, then each project with what waits, its sessions and its notes. */
export function side(s: PersonaShown, acts: SideActs): HTMLElement {
  const o = s.overview;
  const line = stillLine(s.still, Date.now());
  return h(
    "div",
    { class: "psn-page" },
    h("div", { class: "psn-head" }, h("h2", null, s.bounds?.name ?? ""), h("span", { class: "psn-dim psn-at" }), small("Settings", "settings", acts.settings)),
    s.whyNot && h("p", { class: "psn-dim" }, s.whyNot),
    line !== null &&
      h(
        "section",
        { class: "psn-still", "aria-label": "Stands still" },
        h("div", { class: "psn-what" }, line),
        small("Not this kind", "quiet", acts.quietStill),
        s.still.slice(0, 5).map((x) => h("div", { class: "psn-session" }, h("div", { class: "psn-what" }, x.name + ": " + (x.title || "Without a title")), small("Open", "still " + x.id, () => acts.open(x.id)))),
        s.still.length > 5 && h("div", { class: "psn-dim" }, `${s.still.length - 5} more.`),
      ),
    o.projects.map((p) => project(p, acts)),
    leftOut(o).map((t) => h("div", { class: "psn-dim" }, t)),
    o.accounts.length > 0 && h("section", { class: "psn-project", "aria-label": "Accounts" }, h("h3", null, "Used of each account"), o.accounts.map((a) => h("div", null, accountLine(a), h("span", { class: "psn-dim" }, ", as of " + a.as_of)))),
  );
}
