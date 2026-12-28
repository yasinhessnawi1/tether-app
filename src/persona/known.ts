import { api, type PersonaGoes, type PersonaNote, type PersonaSaid, type PersonaShown } from "../api";
import { h } from "../dom";
import { calmButton } from "./button";
import { quiet } from "./parts";
import { goesLines, IN_HEAD, noteActs, noteLine, STAYS_WITH_CLAUDE, timeOf } from "./pure";
import { words } from "./talk";
import type { Look } from "./words";

const COUNT = 30;
/** So many characters of an answer stand open. */
const LONG = 240;
/** So long after the last letter it looks. */
const TYPED_MS = 250;

export interface KnownActs {
  id: string;
  close(): void;
  failed(e: unknown): void;
  /** Something went well, so what was said of the click before is over. */
  went(): void;
  /** For the line at the foot of the window. Without a word of the talk. */
  told(text: string): void;
  /** The person changed a note, or it is gone. */
  changed(notes: PersonaNote[]): void;
  /** Answers can be shown as they are meant: `update` once more. */
  loaded(): void;
  /** Claude's conversation ends, and the next message begins a new one. */
  anew(): Promise<unknown>;
}

export interface Known {
  el: HTMLElement;
  update(s: PersonaShown): void;
  focus(): void;
}

/**
 * What it knows: how the person wants it, and what was said. Everything can be forgotten here. All of it
 * is plain text.
 */
export function mountKnown(acts: KnownActs): Known {
  let notes: PersonaNote[] = [];
  let notesAs = "";
  let name = "It";
  let said: PersonaSaid[] = [];
  /** What the person is asked about: a message, or a note. */
  let asked: { n: number; goes: PersonaGoes } | { note: string } | null = null;
  let acting = false;
  let looked = 0;
  let wait: number | null = null;

  const back = h("button", { class: "tk-quiet", type: "button", onClick: acts.close }, "Back");
  const after = h("div", { role: "status" });
  const forNotes = h("div", null);
  const find = h("input", { class: "ses-input", type: "search", "aria-label": "Find in what was said", placeholder: "Find in what was said" });
  const list = h("div", null);
  const none = h("div", { class: "psn-dim" }, "Looking.");
  const more = h("button", { class: "tk-quiet psn-earlier", type: "button", hidden: true, onClick: () => void look(true) }, "Show older ones");
  const el = h(
    "div",
    { class: "psn-page psn-known" },
    h("div", { class: "psn-head" }, h("h2", { class: "psn-at" }, "What it knows"), back),
    after,
    h("section", { "aria-label": "How you want it" }, h("h3", null, "How you want it"), forNotes),
    h("section", { "aria-label": "What was said" }, h("h3", null, "What was said"), h("div", { class: "psn-add" }, find), none, list, more),
  );

  const run = async (what: () => Promise<unknown>) => {
    if (acting) return;
    acting = true;
    try {
      await what();
      acts.went();
    } catch (e) {
      acts.failed(e);
    } finally {
      acting = false;
    }
  };

  /** The keyboard stays where it was, or goes to what took that place. */
  const drawn = (into: HTMLElement, all: HTMLElement[]) => {
    const key = into.contains(document.activeElement) ? (document.activeElement as HTMLElement).dataset.key : undefined;
    into.replaceChildren(...all);
    if (key) [...into.querySelectorAll<HTMLElement>("[data-key]")].find((b) => b.dataset.key === key)?.focus();
  };

  const ask = (into: HTMLElement, what: typeof asked) => {
    asked = what;
    drawNotes();
    drawSaid();
    into.querySelector<HTMLElement>(what ? ".psn-sure button" : "button")?.focus();
  };

  const sure = (lines: HTMLElement[], yes: () => void, no: () => void) =>
    h("div", { class: "psn-sure", role: "group", "aria-label": "Forget it?" }, lines, h("div", { class: "psn-foot" }, quiet(calmButton("Leave it", no, "leave")), calmButton("Forget it", yes, "forget it")));

  const p = (text: string) => h("p", null, text);
  const paths = (all: string[]) => h("ul", { class: "psn-paths" }, all.map((f) => h("li", null, f)));

  // ---------------------------------------------------------------- how the person wants it

  const change = (n: PersonaNote, what: "keep" | "back" | "use") => void run(async () => {
      try {
        await api.personaNote(acts.id, n.id, what);
      } finally {
        // Also when it is another one by now: the person sees what stands there.
        await look(false);
      }
    });

  const note = (n: PersonaNote): HTMLElement => {
    const open = asked !== null && "note" in asked && asked.note === n.id;
    return h(
      "div",
      { class: "psn-knows is-" + n.state },
      h("div", { class: "psn-typed" }, `“${n.quote}”`),
      h("div", { class: "psn-dim" }, `${name} took from it: ${n.text}`),
      h("div", { class: "psn-dim" }, noteLine(n, Date.now())),
      open
        ? sure([p("Your sentence and what it took from it are deleted here. The message it is from stays in the talk. You can have that forgotten below.")], () => void run(async () => {
            await api.personaForgetNote(acts.id, n.id);
            asked = null;
            acts.told("Forgotten.");
            await look(false);
            back.focus();
          }), () => ask(forNotes, null))
        : h(
            "div",
            { class: "psn-acts" },
            noteActs(n).map((a) => ((b) => (a.does === "back" ? quiet(b) : b))(calmButton(a.label, () => change(n, a.does), `${a.does} ${n.id}`))),
            quiet(calmButton("Forget", () => ask(forNotes, { note: n.id }), `forget ${n.id}`)),
          ),
    );
  };

  const drawNotes = () => {
    drawn(forNotes, notes.length ? notes.map(note) : [h("div", { class: "psn-dim" }, `Nothing yet. When you tell ${name} how you want something, it stands here.`)]);
  };

  // ---------------------------------------------------------------- what was said

  const forget = (s: PersonaSaid) => void run(async () => {
      let goes: PersonaGoes;
      try {
        goes = await api.personaForget(acts.id, s.n, s.at);
      } finally {
        // Also when a file could not be written: the message is gone all the same.
        asked = null;
        await look(false);
      }
      acts.told("Forgotten.");
      const anew = calmButton("Begin a new talk", () => void run(async () => {
          await acts.anew();
          after.replaceChildren(h("div", { class: "psn-sure" }, p("Forgotten. The next message begins a new talk.")));
          back.focus();
        }), "anew");
      after.replaceChildren(
        h(
          "div",
          { class: "psn-sure" },
          p("Forgotten. Tether has this message and its answer nowhere any more."),
          goes.transcripts.length > 0 && [p(STAYS_WITH_CLAUDE), paths(goes.transcripts)],
          goes.in_head && [p(IN_HEAD(name)), h("div", { class: "psn-foot" }, anew)],
        ),
      );
      el.parentElement?.parentElement?.scrollTo({ top: 0 });
      (goes.in_head ? anew : back).focus();
    });

  let made: Awaited<ReturnType<typeof words>> | null = null;
  let refsAs: string | null = null;
  /** What a short name opens now. One in an answer from before `since` opens nothing: it may be another thing today. */
  let refs: Look = { at: 0, since: Infinity, known: {}, where: {} };
  /** A long answer is one line that opens. */
  const answered = (text: string, s: PersonaSaid): HTMLElement => {
    const look: Look = { ...refs, at: s.at, then: s.names };
    const plain = made ? made.aloud(text, look) : text;
    if (!made || plain.length <= LONG) return h("div", { class: "psn-dim psn-typed" }, `${name}: ${plain}`);
    const all = h("div", { class: "tk-words" });
    made.fill(all, text, look, false);
    return h("details", { class: "psn-answered" }, h("summary", { class: "psn-dim" }, `${name}: ${plain.slice(0, LONG).replace(/\s+/g, " ").trim()} …`), all);
  };

  const one = (s: PersonaSaid): HTMLElement => {
    const goes = asked !== null && "n" in asked && asked.n === s.n ? asked.goes : null;
    return h(
      "div",
      { class: "psn-knows" },
      h("div", { class: "psn-session" }, h("div", { class: "psn-what" }, h("div", { class: "psn-typed" }, s.text), s.answer !== null && answered(s.answer, s), h("div", { class: "psn-dim" }, timeOf(s.at, Date.now()) + (s.pasted ? `, ${s.pasted} ${s.pasted === 1 ? "part" : "parts"} pasted` : ""))), !goes && quiet(calmButton("Forget", () => void run(async () => {
            const got = await api.personaGoes(acts.id, s.n);
            ask(list, { n: s.n, goes: got });
          }), `forget ${s.n}`))),
      goes &&
        sure(
          [...goesLines(goes, name).map(p), ...(goes.transcripts.length ? [p(STAYS_WITH_CLAUDE), paths(goes.transcripts)] : [])],
          () => forget(s),
          () => ask(list, null),
        ),
    );
  };

  const drawSaid = () => {
    drawn(list, said.map(one));
    none.hidden = said.length > 0;
    none.textContent = find.value.trim() ? "Nothing with these words." : "Nothing has been said yet.";
  };

  const look = async (older: boolean) => {
    const n = ++looked;
    const got = await api.personaKnown(acts.id, find.value.trim(), older ? (said.at(-1)?.n ?? null) : null, older ? COUNT : Math.min(100, Math.max(COUNT, said.length))).catch((e) => void acts.failed(e));
    if (!got || n !== looked) return;
    said = older ? [...said, ...got.said] : got.said;
    more.hidden = !got.more;
    notes = got.notes;
    notesAs = JSON.stringify(notes);
    drawNotes();
    drawSaid();
    acts.changed(notes);
  };

  find.addEventListener("input", () => {
    if (wait !== null) window.clearTimeout(wait);
    wait = window.setTimeout(() => ((asked = null), (said = []), void look(false)), TYPED_MS);
  });
  el.addEventListener("keydown", (e) => {
    if (e.key !== "Escape" || e.isComposing) return;
    e.preventDefault();
    e.stopPropagation();
    if (asked) ask("n" in asked ? list : forNotes, null);
    else acts.close();
  });
  void look(false);
  void words().then((w) => ((made = w), acts.loaded()), () => {});

  return {
    el,
    update(s) {
      name = s.name || "It";
      if (made) refs = { ...refs, since: s.since, known: s.places, where: made.whereOf(s.overview) };
      const as = JSON.stringify(s.notes);
      const ref = made ? JSON.stringify(s.places) : null;
      if (ref !== refsAs) {
        refsAs = ref;
        if (asked === null) drawSaid();
      }
      if (as === notesAs) return;
      notesAs = as;
      notes = s.notes;
      drawNotes();
    },
    focus: () => back.focus(),
  };
}
