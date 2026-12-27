import type { PersonaItem, PersonaPassed, PersonaProject, PersonaShown, Reported } from "../api";
import { h } from "../dom";
import { calmButton } from "./button";
import { accountLine, askedFor, countedLines, doingWord, kindWord, leftOut, movedUp, passedLine, rightsOf, stillLine, waitsOf } from "./pure";

export interface SideActs {
  /** Goes to what a short name stands for. */
  open(ref: string): void;
  quietStill(): void;
  /** null: they are for all, and stand at the one above. */
  settings: (() => void) | null;
  /** Shows who the keeper of this project would be. */
  keeper(project: { id: string; name: string }): void;
  /** Shows what sessions of this project may do without the person. */
  rights(project: { id: string; name: string }): void;
  /** Whether that part is open, when the person said so. */
  folded: { open: boolean | null };
  /** To give this one up. The same one each time. */
  leave: HTMLElement | null;
  /** Opens what it knows. */
  knows(): void;
  /** Changes the list, as the person's own wish. */
  list(op: "done" | "drop" | "order", ids: string[]): void;
  /** Deletes what a keeper left. */
  drop(note: PersonaPassed): void;
  /** Counting on or off, or all of it deleted. */
  count(op: "on" | "off" | "delete"): void;
  /** Where a new item is written. It is the same one each time, so what stands in it stays. */
  add: HTMLElement;
}

const small = (label: string, key: string, run: () => void) => h("button", { class: "ses-btn ses-small", type: "button", "data-key": key, onClick: run }, label);

const part = (title: string, r: Reported | undefined) => r && h("div", { class: "psn-note" }, h("h5", null, title), h("p", null, r.text));

function project(p: PersonaProject, acts: SideActs): HTMLElement {
  const n = p.notes;
  return h(
    "section",
    { class: "psn-project", "aria-label": p.name },
    h("h3", null, p.name),
    p.more_waits != null && h("div", { class: "psn-dim" }, `${p.more_waits} more wait.`),
    p.sessions.map((s) =>
      h(
        "div",
        { class: "psn-session" },
        h("div", { class: "psn-what" }, h("div", null, s.title || "Without a title"), h("div", { class: "psn-dim" }, h("b", { class: "psn-doing is-" + s.doing.split(",")[0].replace(" ", "-") }, doingWord(s.doing)), `, ${s.account}, ${s.machine}, last work ${s.last_worked}`, s.limit_until && `, at its limit until ${s.limit_until}`)),
        small("Open", s.id, () => acts.open(s.id)),
      ),
    ),
    p.more_sessions != null && h("div", { class: "psn-dim" }, `${p.more_sessions} more ${p.more_sessions === 1 ? "session" : "sessions"}.`),
    !p.sessions.length && h("div", { class: "psn-dim" }, "No session in the last month."),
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

function item(i: PersonaItem, all: PersonaItem[], s: PersonaShown, acts: SideActs): HTMLElement {
  const about = s.projects.find((p) => p.id === i.project)?.name;
  const by = i.clicked ? "" : `added by ${s.name || "it"}`;
  const act = (label: string, what: string, op: "done" | "drop" | "order", ids: string[]) =>
    h("button", { class: "ses-btn ses-small", type: "button", "data-key": `${op} ${i.id}`, "aria-label": `${what}: ${i.text}`, title: what, onClick: () => acts.list(op, ids) }, label);
  return h(
    "li",
    { class: "psn-session" },
    h("div", { class: "psn-what" }, h("div", null, i.text), (about || by) && h("div", { class: "psn-dim" }, [about, by].filter(Boolean).join(", "))),
    i !== all[0] && act("Up", "Move it up", "order", movedUp(all.map((x) => x.id), i.id)),
    act("Done", "It is done", "done", [i.id]),
    act("Drop", "Take it off the list", "drop", [i.id]),
  );
}

/** What keepers left for the one above all. Each is what a program says, and it stands here so that the person can see it. */
function passed(s: PersonaShown, acts: SideActs): HTMLElement | null {
  if (!s.passed.length) return null;
  const above = s.everyone.find((o) => o.id === "varde")?.name || "the one above";
  const title = s.id === "varde" ? "Notes from keepers" : `Left for ${above}`;
  const row = (p: PersonaPassed) => h("div", { class: "psn-session" }, h("div", { class: "psn-what" }, h("div", null, p.text), h("div", { class: "psn-dim" }, passedLine(p, above, Date.now()))), calmButton("Delete", () => acts.drop(p), "passed " + p.id));
  const [first, rest] = [s.passed.slice(0, 5), s.passed.slice(5)];
  return h(
    "section",
    { class: "psn-passed", "aria-label": title },
    h("h3", null, title),
    first.map(row),
    rest.length > 0 && h("details", null, h("summary", { class: "psn-dim", "data-key": "passed more" }, `${rest.length} more`), rest.map(row)),
    h("div", { class: "psn-dim" }, `Their own words, not yours. They allow nothing and wake nobody. What ${above} got may still be in its talk after you delete it here.`),
  );
}

/** What Tether counts for itself, so that the person sees it, can stop it and can delete it. */
function counted(s: PersonaShown, acts: SideActs): HTMLElement | null {
  const c = s.counted;
  if (!c) return null;
  const lines = countedLines(c);
  return h(
    "section",
    { class: "psn-project psn-counted", "aria-label": "Counted on this computer" },
    h("h3", null, "Counted on this computer"),
    lines.map((t) => h("div", null, t)),
    !lines.length && h("div", { class: "psn-dim" }, c.on && s.on ? "Nothing yet." : "Nothing."),
    h("div", { class: "psn-dim" }, `${!c.on ? "Counting is off. " : s.on ? "" : `It counts only while ${s.name || "it"} is switched on. `}Only sums of each day over all sessions here, also in projects without a tick, in persona/counted.json: no text, no command, no name. Nothing is done because of them, and ${s.name || "it"} is not told.`),
    h(
      "div",
      { class: "psn-asks" },
      calmButton(c.on ? "Stop counting" : "Count again", () => acts.count(c.on ? "off" : "on"), "count"),
      // Also a file that cannot be read can be deleted.
      (c.since !== null || s.problem !== null) && calmButton("Delete what was counted", () => acts.count("delete"), "uncount"),
    ),
  );
}

/** For which of the ticked projects there could be one of its own. Nothing is made here: the button shows who it would be. */
function keepers(s: PersonaShown, acts: SideActs): HTMLElement | null {
  const { first, rest } = askedFor(s.projects);
  if (!first.length && !rest.length) return null;
  const row = (p: PersonaShown["projects"][number]) =>
    h("div", { class: "psn-session" }, h("div", { class: "psn-what" }, h("div", null, p.name), h("div", { class: "psn-dim" }, p.sessions ? `${p.sessions} ${p.sessions === 1 ? "session" : "sessions"} in the last month` : "No session in the last month")), small("See who it would be", "keeper " + p.id, () => acts.keeper(p)));
  // Asked openly until there is one. After that it is there to be opened.
  const el = h(
    "details",
    { class: "psn-keepers", open: acts.folded.open ?? s.everyone.length < 2 },
    h("summary", { "data-key": "keepers" }, "Which project gets a persona of its own?"),
    h("p", { class: "psn-dim" }, "A keeper knows one project and nothing of the others. There is none until you create it."),
    first.map(row),
    rest.length > 0 && h("details", null, h("summary", { class: "psn-dim", "data-key": "keepers more" }, `${rest.length} more`), rest.map(row)),
  );
  el.addEventListener("toggle", (e) => {
    if (e.target === el) acts.folded.open = el.open;
  });
  return el;
}

/** What sessions may do in turns that the person did not begin. Nothing is given here. */
function rights(s: PersonaShown, acts: SideActs): HTMLElement | null {
  const { first, rest } = rightsOf(s);
  if (!first.length && !rest.length) return null;
  const row = (p: PersonaShown["projects"][number]) => {
    const is = s.rights[p.id];
    const says = is === "given" ? h("b", { class: "psn-warned" }, "Sessions may push, merge and deploy to test") : is === "ended" ? "Ended when Tether started again" : "Nothing is given";
    return h("div", { class: "psn-session" }, h("div", { class: "psn-what" }, h("div", null, p.name), h("div", { class: "psn-dim" }, says)), small("See the card", "right " + p.id, () => acts.rights(p)));
  };
  return h(
    "section",
    { class: "psn-project psn-may", "aria-label": "What sessions may do without you" },
    h("h3", null, "What sessions may do without you"),
    first.map(row),
    rest.length > 0 && (first.length || rest.length > 3 ? h("details", null, h("summary", { class: "psn-dim", "data-key": "rights more" }, `${rest.length} ${rest.length === 1 ? "project" : "projects"} without a right`), rest.map(row)) : rest.map(row)),
  );
}

/** Our list, what waits for the person, what stands still, then each project with its sessions and notes. */
export function side(s: PersonaShown, acts: SideActs): HTMLElement {
  const o = s.overview;
  const line = stillLine(s.still, Date.now());
  const waits = waitsOf(o);
  const more = o.projects.reduce((n, p) => n + (p.more_waits ?? 0), 0);
  return h(
    "div",
    { class: "psn-page" },
    h("div", { class: "psn-head" }, h("h2", null, s.name), h("span", { class: "psn-dim psn-at" }), small("What it knows", "knows", acts.knows), acts.settings && small("Settings", "settings", acts.settings)),
    h("section", { "aria-label": "On our list" }, h("h3", null, "On our list"), !s.list.length && h("div", { class: "psn-dim" }, "Nothing yet."), h("ol", { class: "psn-ours" }, s.list.map((i) => item(i, s.list, s, acts))), acts.add),
    h(
      "section",
      { "aria-label": "Waits for you" },
      h("h3", null, "Waits for you"),
      !waits.length && h("div", { class: "psn-dim" }, "Nothing."),
      waits.map((w) => h("div", { class: "psn-wait is-" + w.kind }, h("div", { class: "psn-what" }, h("div", null, w.ask), h("div", { class: "psn-dim" }, `${w.project}, ${kindWord(w)}, since ${w.since}`)), small("Open", w.id, () => acts.open(w.id)))),
      more > 0 && h("div", { class: "psn-dim" }, `${more} more wait.`),
    ),
    line !== null &&
      h(
        "section",
        { class: "psn-still", "aria-label": "Stands still" },
        h("h3", null, "Stands still"),
        h("div", { class: "psn-what" }, line),
        acts.settings && small("Not this kind", "quiet", acts.quietStill),
        s.still.slice(0, 5).map((x) => h("div", { class: "psn-session" }, h("div", { class: "psn-what" }, x.name + ": " + (x.title || "Without a title")), small("Open", "still " + x.id, () => acts.open(x.id)))),
        s.still.length > 5 && h("div", { class: "psn-dim" }, `${s.still.length - 5} more.`),
      ),
    passed(s, acts),
    acts.settings && keepers(s, acts),
    o.projects.map((p) => project(p, acts)),
    leftOut(o).map((t) => h("div", { class: "psn-dim" }, t)),
    o.accounts.length > 0 && h("section", { class: "psn-project", "aria-label": "Accounts" }, h("h3", null, "Used of each account"), o.accounts.map((a) => h("div", null, accountLine(a), h("span", { class: "psn-dim" }, ", as of " + a.as_of)))),
    rights(s, acts),
    counted(s, acts),
    acts.leave,
  );
}
