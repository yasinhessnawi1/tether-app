// What Claude asks, above the box of its page: the same questions as in the Questions tab, at the notch and on
// the phone, answered the same way. The first answer counts, wherever it is given.
import { api, type AskAnswer } from "../api";
import { h } from "../dom";
import { answers, beside, details, DOUBT, linesBelow, questionsOf, visible, waysOf, wants, yesOrNo, type Ask, type Way } from "../notch/pure";
import { drawForm, formOf, givenIn, type Values } from "./form";

export interface CardHands {
  /** The terminal, for the person who asked for it. */
  terminal(): void;
  /** An answer did not go through. */
  failed(why: unknown): void;
  answered(): void;
  /** What the person has put into it so far. It outlives the card. */
  values(): Values;
  open(url: string): Promise<void>;
}

/** The text, and how much of it still lies below. */
function exact(text: string): Node[] {
  const box = h("pre", { class: "tk-pre is-exact", tabIndex: 0 }, text);
  const more = h("p", { class: "tk-more" });
  const look = () => {
    const n = linesBelow(box, 20, 8);
    more.textContent = n ? (n === 1 ? "1 more line below" : n + " more lines below") : "";
  };
  box.addEventListener("scroll", look);
  new ResizeObserver(look).observe(box);
  return [box, more];
}

/** Which one it is, when there are more. */
export function count(card: HTMLElement, n: number, all: number): void {
  const of = card.querySelector<HTMLElement>(".tk-of");
  if (!of) return;
  of.hidden = all < 2;
  of.textContent = `${n} of ${all}`;
}

export function card(a: Ask, hands: CardHands): HTMLElement {
  const el = h("section", { class: "tk-card selectable", "data-agent": "never", "aria-label": wants(a) });
  const head = h("h2", null, h("span", { class: "tk-of", hidden: true }), a.tool === "ExitPlanMode" ? "Claude has a plan" : wants(a), a.agent && h("small", null, " agent " + visible(a.agent)));
  if (a.sent !== null) {
    // Not "answered": Claude has not said yet that it was taken.
    el.classList.add("is-sent");
    el.append(head, h("p", null, "Sent: " + visible(a.sent)));
    return el;
  }
  const answer = async (how: AskAnswer): Promise<boolean> => {
    if (el.inert) return false;
    el.inert = true;
    try {
      await api.askAnswer(a.id, how);
      hands.answered();
      return true;
    } catch (e) {
      hands.failed(e);
      return false;
    } finally {
      el.inert = false;
    }
  };
  const btn = (label: string, run: () => void, main = false): HTMLButtonElement => {
    const b = h("button", { class: "btn" + (main ? " btn-primary" : ""), type: "button" }, label);
    b.addEventListener("click", run);
    return b;
  };
  const { yes, words, no, terminal } = waysOf(a);
  const way = (w: Way, said?: string) => answer({ kind: "way", way: w.id, words: said });
  const toTerminal = terminal
    ? h("button", { class: "tk-quiet", type: "button", title: "This card goes, and the terminal alone asks", onClick: () => void way(terminal).then((done) => done && hands.terminal()) }, terminal.label)
    : h("button", { class: "tk-quiet", type: "button", onClick: () => hands.terminal() }, "Go to the terminal");
  const field = (hint: string, enter: () => void): HTMLInputElement => {
    const f = h("input", { class: "tk-field", type: "text", placeholder: hint, "aria-label": hint });
    f.addEventListener("keydown", (e) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        f.blur();
      } else if (e.key === "Enter" && !e.isComposing) enter();
    });
    return f;
  };

  const form = formOf(a);
  if (form) {
    head.append(h("small", null, " a tool server, for this session"));
    const accept = async (content: Record<string, unknown>): Promise<string | null> => {
      if (el.inert) return null;
      el.inert = true;
      try {
        await api.askAnswer(a.id, { kind: "form", content });
        hands.answered();
        return null;
      } catch (e) {
        return e instanceof Error ? e.message : String(e);
      } finally {
        el.inert = false;
      }
    };
    el.append(head, ...drawForm(form, hands.values(), a.machine !== "local", { accept, open: (url) => hands.open(url), others: no.map((w) => btn(w.label, () => void way(w))), terminal: toTerminal }));
    return el;
  }

  const qs = questionsOf(a);
  if (qs) {
    const values = hands.values();
    const { chosen, own } = givenIn(values, qs);
    const one = qs.length === 1 && !qs[0].multi;
    const send = () => {
      const all = answers(qs, chosen, own);
      if (all) void answer({ kind: "choose", answers: all });
    };
    const go = btn("Send", send, true);
    const fit = () => void (go.disabled = !answers(qs, chosen, own));
    const parts = qs.map((q) => {
      const all = q.options.map((o, i) => {
        const b = h("button", { class: "tk-choice", type: "button" }, h("kbd", null, String(i + 1)), h("span", null, visible(o.label), o.description && h("small", null, visible(o.description))));
        b.addEventListener("click", () => {
          // This one alone is the answer. When it does not go through, nothing is left chosen that is not seen.
          if (one) return void answer({ kind: "choose", answers: { [q.question]: o.label } });
          const now = chosen.get(q.question) ?? [];
          chosen.set(q.question, !q.multi ? [o.label] : now.includes(o.label) ? now.filter((l) => l !== o.label) : [...now, o.label]);
          values.set("chosen " + q.question, chosen.get(q.question)!);
          press();
          fit();
        });
        return b;
      });
      const press = () => !one && all.forEach((x, n) => x.setAttribute("aria-pressed", String(!!chosen.get(q.question)?.includes(q.options[n].label))));
      press();
      const text = field("Something else", send);
      text.value = own.get(q.question) ?? "";
      text.addEventListener("input", () => {
        own.set(q.question, text.value);
        values.set("own " + q.question, text.value);
        fit();
      });
      const box = h("div", { class: "tk-question" }, h("p", { class: "tk-ask" }, q.header && h("b", null, visible(q.header) + " "), visible(q.question), q.multi && h("small", null, " (more than one is fine)")), all, text);
      // A number chooses, when the keyboard is on this question and in no field.
      box.addEventListener("keydown", (e) => {
        if (e.target instanceof HTMLInputElement || e.metaKey || e.ctrlKey || e.altKey || !/^[1-9]$/.test(e.key)) return;
        all[Number(e.key) - 1]?.click();
      });
      return box;
    });
    fit();
    const more = beside(a);
    el.append(head, ...parts, ...(more ? exact(more) : []), h("div", { class: "tk-acts" }, go, toTerminal));
    return el;
  }

  let what: Node[];
  if (a.long) what = [h("p", null, "It is too long to show here. Read it in the terminal.")];
  // Word for word, a plan too: as a page it could hide what a yes agrees to.
  else what = exact(details(a));
  const about = !a.long && (a.tool === "Bash" || a.tool === "PowerShell") ? (a.input as { description?: unknown } | null)?.description : null;
  if (typeof about === "string" && about.trim()) what.push(h("p", { class: "tk-of-claude" }, "Claude's own words for it: " + visible(about)));
  el.append(head, ...what);
  if (a.doubt) el.append(h("p", { class: "tk-warn" }, DOUBT));
  if (a.ways.length) {
    const why = words && field(a.tool === "ExitPlanMode" ? "What to change in it" : "Why not, or what to do instead", () => why!.value.trim() && void way(words, why!.value.trim()));
    if (why) {
      const values = hands.values();
      why.value = String(values.get("why") ?? "");
      why.addEventListener("input", () => values.set("why", why.value));
    }
    // Beyond this once: what it changes stands under its name.
    const more = yes.filter((w) => w.what);
    el.append(
      ...more.map((w) => h("button", { class: "tk-choice", type: "button", onClick: () => void way(w) }, h("span", null, w.label, h("small", null, visible(w.what))))),
      ...(why && words ? [h("div", { class: "tk-own" }, why, btn(words.label, () => void way(words, why.value.trim() || undefined)))] : []),
      h("div", { class: "tk-acts" }, yes.filter((w) => !w.what).map((w) => btn(w.label, () => void way(w), w.main)), no.map((w) => btn(w.label, () => void way(w))), toTerminal),
    );
  } else {
    el.append(h("div", { class: "tk-acts" }, yesOrNo(a) && [btn("Allow once", () => void answer({ kind: "allow" }), true), btn("No", () => void answer({ kind: "deny" }))], toTerminal));
  }
  return el;
}
