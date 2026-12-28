import type { PersonaAct, PersonaItem, PersonaPassed, PersonaProject, PersonaSession, PersonaShown, Reported } from "../api";
import { h } from "../dom";
import type { Sign } from "../ui/icons";
import { calmButton } from "./button";
import { fold, line, quiet, type Folds } from "./parts";
import { accountLine, actLine, askedFor, busyOf, countedLines, doingWord, kindWord, leftOut, movedUp, passedLine, projectSays, rightsOf, shortTime, stillLine, timeOf, waitsOf } from "./pure";

export interface SideActs {
  /** Goes to what a short name stands for. */
  open(ref: string): void;
  quietStill(): void;
  /** null: they are for all, and stand at the one above. */
  settings: (() => void) | null;
  /** The words of a note as a page. null: not loaded yet. */
  noted: ((text: string, cut: boolean) => Node) | null;
  /** Shows who the keeper of this project would be. */
  keeper(project: { id: string; name: string }): void;
  /** Shows what sessions of this project may do without the person. */
  rights(project: { id: string; name: string }): void;
  /** Which lines are open, when the person said so. */
  folds: Folds;
  /** To give this one up. The same one each time. */
  leave: HTMLElement | null;
  /** Opens what it knows. */
  knows(): void;
  /** Changes the list, as the person's own wish. */
  list(op: "done" | "drop" | "order", ids: string[]): void;
  /** Ends what a persona set going. */
  stop(act: PersonaAct): void;
  /** Deletes what a keeper left. */
  drop(note: PersonaPassed): void;
  /** Counting on or off, or all of it deleted. */
  count(op: "on" | "off" | "delete"): void;
  /** Where a new item is written. It is the same one each time, so what stands in it stays. */
  add: HTMLElement;
  /** Opens our list with the keyboard in that field. */
  write(): void;
}

const small = (label: string, key: string, run: () => void) => h("button", { class: "tk-quiet", type: "button", "data-key": key, onClick: run }, label);

const SIGNS: Record<PersonaSession["doing"], Sign> = { works: "work", rests: "ready", "rests, with work in the background": "work", asks: "needs", "broke off": "error", ended: "ended", "not known": "closed" };
/** After a name and a comma. */
const low = (t: string, is: boolean) => (is ? t.charAt(0).toLowerCase() + t.slice(1) : t);
/** A session, as it stands in its project and among those that do something now. The whole times stand in its title. */
function session(s: PersonaSession, key: string, acts: SideActs, project?: string): HTMLElement {
  const [now, limit] = [Date.now(), s.limit_until];
  return line(
    key,
    {
      sign: limit && s.doing !== "asks" ? "limit" : SIGNS[s.doing] ?? "closed",
      text: s.title || "Without a title",
      about: [project, project && s.doing === "works" ? "" : low(doingWord(s.doing), !!project), limit && `at its limit until ${shortTime(limit, now)}`, s.account, s.machine, shortTime(s.last_worked, now)].filter(Boolean).join(", "),
      title: `Last work ${s.last_worked}${limit ? `, at its limit until ${limit}` : ""}`,
    },
    () => acts.open(s.id),
  );
}

const part = (title: string, r: Reported | undefined, acts: SideActs) => r && h("div", { class: "psn-note" }, h("h5", null, title), acts.noted ? h("div", { class: "tk-words" }, acts.noted(r.text, !!r.cut)) : h("p", null, r.text));

function project(p: PersonaProject, only: boolean, acts: SideActs): HTMLElement {
  const n = p.notes;
  return fold(
    acts.folds,
    "project " + p.id,
    { title: p.name, says: projectSays(p, Date.now()), open: only, class: "psn-project" },
    p.more_waits != null && h("div", { class: "psn-dim" }, `${p.more_waits} more wait.`),
    ...p.sessions.map((s) => session(s, s.id, acts)),
    p.more_sessions != null && h("div", { class: "psn-dim" }, `${p.more_sessions} more ${p.more_sessions === 1 ? "session" : "sessions"}.`),
    !p.sessions.length && h("div", { class: "psn-dim" }, "No session in the last month."),
    n
      ? h(
          "div",
          { class: "psn-notes" },
          part("Now", n.now, acts),
          part("Needs you", n.needs_you, acts),
          h("div", { class: "psn-dim", title: n.changed }, `${n.now || n.needs_you ? "From" : "Its notes stand in"} ${n.file}, changed ${shortTime(n.changed, Date.now())}.${n.older_than_the_work ? " Sessions have worked since then." : ""}`),
        )
      : null,
  );
}

function item(i: PersonaItem, all: PersonaItem[], s: PersonaShown, acts: SideActs): HTMLElement {
  const about = s.projects.find((p) => p.id === i.project)?.name;
  const by = i.clicked ? "" : `added by ${s.name || "it"}`;
  const act = (label: string, what: string, op: "done" | "drop" | "order", ids: string[]) =>
    h("button", { class: "tk-quiet", type: "button", "data-key": `${op} ${i.id}`, "aria-label": `${what}: ${i.text}`, title: what, onClick: () => acts.list(op, ids) }, label);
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
  const row = (p: PersonaPassed) => h("div", { class: "psn-session" }, h("div", { class: "psn-what" }, h("div", null, p.text), h("div", { class: "psn-dim" }, passedLine(p, above, Date.now()))), quiet(calmButton("Delete", () => acts.drop(p), "passed " + p.id)));
  const [first, rest] = [s.passed.slice(0, 5), s.passed.slice(5)];
  const newest = Math.max(...s.passed.map((p) => p.at));
  return fold(
    acts.folds,
    "passed",
    { title, says: `${s.passed.length} ${s.passed.length === 1 ? "note" : "notes"}, ${timeOf(newest, Date.now())}`, class: "psn-passed" },
    ...first.map(row),
    rest.length > 0 && h("details", null, h("summary", { class: "psn-dim", "data-key": "passed more" }, `${rest.length} more`), rest.map(row)),
    h("div", { class: "psn-dim" }, `Their own words, not yours. They allow nothing and wake nobody. What ${above} got may still be in its talk after you delete it here.`),
  );
}

/** What was done while the person was away. A Stop counts for the session, also while its words are on their way. */
function done(s: PersonaShown, acts: SideActs): HTMLElement | null {
  if (!s.acts.length) return null;
  const now = Date.now();
  const row = (a: PersonaAct) => {
    const name = [a.title ?? "A session that is not here any more", s.projects.find((p) => p.id === a.project)?.name].filter(Boolean).join(", ");
    return h("div", { class: "psn-session" }, h("div", { class: "psn-what" }, h("div", null, name), h("div", { class: "psn-dim" }, actLine(a, now))), (a.state === "told" || a.state === "will") && quiet(calmButton("Stop", () => acts.stop(a), "act " + a.n)));
  };
  const [first, rest] = [s.acts.slice(0, 5), s.acts.slice(5)];
  const works = s.acts.filter((a) => a.works).length;
  return fold(
    acts.folds,
    "acts",
    { title: "Told to go on without you", says: works ? `${works} ${works === 1 ? "works" : "work"} now` : timeOf(s.acts[0].at, now), open: works > 0, class: "psn-did" },
    ...first.map(row),
    rest.length > 0 && h("details", null, h("summary", { class: "psn-dim", "data-key": "acts more" }, `${rest.length} more`), rest.map(row)),
  );
}

/** What Tether counts for itself, so that the person sees it, can stop it and can delete it. */
function counted(s: PersonaShown, acts: SideActs): HTMLElement | null {
  const c = s.counted;
  if (!c) return null;
  const lines = countedLines(c);
  return fold(
    acts.folds,
    "counted",
    { title: "Counted on this computer", says: !c.on ? "off" : lines.length ? "sums of each day" : "nothing yet", class: "psn-counted" },
    ...lines.map((t) => h("div", null, t)),
    !lines.length && h("div", { class: "psn-dim" }, c.on && s.on ? "Nothing yet." : "Nothing."),
    h("div", { class: "psn-dim" }, `${!c.on ? "Counting is off. " : s.on ? "" : `It counts only while ${s.name || "it"} is switched on. `}Only sums of each day over all sessions here, also in projects without a tick, in persona/counted.json: no text, no command, no name. Nothing is done because of them, and ${s.name || "it"} is not told.`),
    h(
      "div",
      { class: "psn-acts" },
      quiet(calmButton(c.on ? "Stop counting" : "Count again", () => acts.count(c.on ? "off" : "on"), "count")),
      // Also a file that cannot be read can be deleted.
      (c.since !== null || s.problem !== null) && quiet(calmButton("Delete what was counted", () => acts.count("delete"), "uncount")),
    ),
  );
}

/** For which of the ticked projects there could be one of its own. Nothing is made here: the button shows who it would be. */
function keepers(s: PersonaShown, acts: SideActs): HTMLElement | null {
  const { first, rest } = askedFor(s.projects);
  if (!first.length && !rest.length) return null;
  const row = (p: PersonaShown["projects"][number]) =>
    h("div", { class: "psn-session" }, h("div", { class: "psn-what" }, h("div", null, p.name), h("div", { class: "psn-dim" }, p.sessions ? `${p.sessions} ${p.sessions === 1 ? "session" : "sessions"} in the last month` : "No session in the last month")), small("See who it would be", "keeper " + p.id, () => acts.keeper(p)));
  return fold(
    acts.folds,
    "keepers",
    { title: "Which project gets a persona of its own?", class: "psn-keepers" },
    h("p", { class: "psn-dim" }, "A keeper knows one project and nothing of the others. There is none until you create it."),
    ...first.map(row),
    rest.length > 0 && h("details", null, h("summary", { class: "psn-dim", "data-key": "keepers more" }, `${rest.length} more`), rest.map(row)),
  );
}

/** What sessions may do in turns that the person did not begin. Nothing is given here. */
function rights(s: PersonaShown, acts: SideActs): HTMLElement | null {
  const { first, rest } = rightsOf(s);
  if (!first.length && !rest.length) return null;
  const given = first.filter((p) => s.rights[p.id] === "given");
  const row = (p: PersonaShown["projects"][number]) => {
    const is = s.rights[p.id];
    const says = is === "given" ? h("b", { class: "psn-warned" }, "Sessions may push, merge and deploy to test") : is === "ended" ? "Ended when Tether started again" : "Nothing is given";
    return h("div", { class: "psn-session" }, h("div", { class: "psn-what" }, h("div", null, p.name), h("div", { class: "psn-dim" }, says)), small("See the card", "right " + p.id, () => acts.rights(p)));
  };
  return fold(
    acts.folds,
    "rights",
    { title: "What sessions may do without you", says: given.length ? "given in " + given.map((p) => p.name).join(", ") : first.length ? "ended when Tether started again" : "nothing is given", warns: given.length > 0, class: "psn-may" },
    ...first.map(row),
    ...(rest.length > 0 && (first.length || rest.length > 3) ? [h("details", null, h("summary", { class: "psn-dim", "data-key": "rights more" }, `${rest.length} ${rest.length === 1 ? "project" : "projects"} without a right`), rest.map(row))] : rest.map(row)),
  );
}

/** What waits for the person and what works stands open. Everything else is a line that says the most important of it, and opens. */
export function side(s: PersonaShown, acts: SideActs): HTMLElement {
  const o = s.overview;
  const now = Date.now();
  const still = stillLine(s.still, now);
  const waits = waitsOf(o);
  const busy = busyOf(o);
  const more = o.projects.reduce((n, p) => n + (p.more_waits ?? 0), 0);
  const left = leftOut(o);
  const top = (title: string, none: string | false, ...inside: (Node | false)[]) => h("section", { "aria-label": title }, h("div", { class: "psn-top" }, h("h3", null, title), none && h("span", { class: "psn-dim" }, none)), inside);
  const rest = [
    o.accounts.length > 0 && fold(acts.folds, "accounts", { title: "Used of each account", says: o.accounts.map(accountLine).join(" · ") }, ...o.accounts.map((a) => h("div", null, accountLine(a), h("span", { class: "psn-dim", title: a.as_of }, ", as of " + shortTime(a.as_of, now))))),
    acts.settings && keepers(s, acts),
    rights(s, acts),
    counted(s, acts),
  ].filter((x) => !!x);
  return h(
    "div",
    { class: "psn-page psn-side" },
    h("div", { class: "psn-head" }, h("h2", null, s.name), h("span", { class: "psn-dim psn-at" }), small("What it knows", "knows", acts.knows), acts.settings && small("Settings", "settings", acts.settings)),
    top(
      "Waits for you",
      !waits.length && !busy.asks.length && !more && "nothing",
      ...waits.map((w) => line(w.id, { sign: "needs", text: w.ask, about: `${w.project}, ${low(kindWord(w), !w.called)}, ${shortTime(w.since, now)}`, title: "Since " + w.since }, () => acts.open(w.id))),
      ...busy.asks.map((b) => session(b, "busy " + b.id, acts, b.project)),
      more > 0 && h("div", { class: "psn-dim" }, `${more} more wait.`),
    ),
    top("Works now", !busy.now.length && "nothing", ...busy.now.map((b) => session(b, "busy " + b.id, acts, b.project))),
    h(
      "div",
      { class: "psn-folds" },
      h(
        "div",
        { class: "psn-list-line" },
        fold(
          acts.folds,
          "list",
          // What the person put there is not hidden from them.
          { title: "On our list", says: s.list.length ? s.list.map((i) => i.text).join(" · ") : "nothing yet", open: s.list.some((i) => i.clicked) },
          h("ol", { class: "psn-ours" }, s.list.map((i) => item(i, s.list, s, acts))),
          acts.add,
        ),
        h("button", { class: "tk-quiet", type: "button", "aria-label": "Add something to our list", "data-key": "write", onClick: acts.write }, "Add"),
      ),
      still !== null &&
        fold(
          acts.folds,
          "still",
          { title: "Stands still", says: still, class: "psn-still" },
          h("div", null, still),
          ...s.still.slice(0, 5).map((x) => line("still " + x.id, { sign: "ready", text: x.title || "Without a title", about: x.name }, () => acts.open(x.id))),
          s.still.length > 5 && h("div", { class: "psn-dim" }, `${s.still.length - 5} more.`),
          acts.settings && h("div", { class: "psn-acts" }, small("Not this kind", "quiet", acts.quietStill)),
        ),
      done(s, acts),
      passed(s, acts),
    ),
    (o.projects.length > 0 || left.length > 0) &&
      h("section", { class: "psn-folds", "aria-label": "Projects" }, h("h3", null, "Projects"), o.projects.map((p) => project(p, o.projects.length === 1, acts)), left.length > 0 && h("div", { class: "psn-dim psn-left" }, left.join(" "))),
    rest.length > 0 && h("section", { class: "psn-folds", "aria-label": "More" }, h("h3", null, "More"), rest),
    acts.leave,
  );
}
