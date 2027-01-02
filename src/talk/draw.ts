// The blocks of a session's page as elements. What stands in them is foreign text: it goes in as text,
// or as HTML that `text.ts` made and the sanitizer has seen.
import { isPlace } from "./back";
import { h, type Child } from "../dom";
import { visible } from "../notch/pure";
import { HERE } from "../platform";
import { quoteView, under, type SayHands } from "../say";
import { unquoted } from "../say/pure";
import { changed, givenTo, newKinds, patchOf, stepLine, summary, turnLine, went, type Block, type Row, type Step } from "./pure";
import { goes, seen, type Goes } from "./text";

export interface Hands {
  html(text: string): DocumentFragment;
  open(to: Goes): void;
  copy(text: string): void;
  /** The buttons at each message. Not where nobody can answer: in the work of an agent. */
  say?: SayHands;
  /** Claude's words, as far as the page shows them */
  plain(text: string): string;
  /** The person wants to see where this link leads, and to copy that. */
  address(to: Goes): void;
  /** the whole text of a row that was cut */
  whole(row: Row): void;
  /** The person wants to go back to before this message of theirs. */
  back?(row: Row): void;
  /** what the person has unfolded, by id */
  unfolded: Set<string>;
  /** all of it is unfolded */
  all: boolean;
}

const button = (label: string, title: string, run: () => void): HTMLElement => {
  const b = h("button", { class: "tk-quiet", type: "button", title }, label);
  b.addEventListener("click", (e) => {
    e.preventDefault();
    run();
  });
  return b;
};

/** Folded until the person opens it; its inside is made only then. */
function fold(cls: string, id: string, hands: Hands, head: Child[], inside: () => Child[]): HTMLElement {
  const d = h("details", { class: cls }, h("summary", null, head));
  let made = false;
  const make = () => {
    if (made) return;
    made = true;
    d.append(h("div", { class: cls + "-in" }, inside()));
  };
  if (hands.all || hands.unfolded.has(id)) {
    make();
    d.open = true;
  }
  d.addEventListener("toggle", () => {
    if (d.open) hands.unfolded.add(id);
    else hands.unfolded.delete(id);
    make();
  });
  return d;
}

const size = (bytes: number): string => (bytes < 1_000_000 ? Math.round(bytes / 1000) + " KB" : (bytes / 1_000_000).toFixed(1) + " MB");
const rest = (row: Row, hands: Hands): Child => !!row.whole && button(`Show all of it (${size(row.whole)})`, "This is the beginning", () => hands.whole(row));
const pictures = (row: Row): Child => !!row.pictures && h("div", { class: "tk-faint" }, row.pictures === 1 ? "1 picture" : row.pictures + " pictures");
const plain = (text: string, cls = ""): HTMLElement => h("pre", { class: ("tk-pre " + cls).trim() }, seen(text));

/** Claude's words. A click on a link asks `goes` again: only that decides. */
export function words(text: string, hands: Hands): HTMLElement {
  const el = h("div", { class: "tk-words" }, hands.html(text));
  for (const head of el.querySelectorAll<HTMLElement>(".tk-code-head")) head.append(button("Copy", "Copy this code", () => hands.copy(head.nextElementSibling?.textContent ?? "")));
  const press = (e: Event) => {
    const a = (e.target as Element | null)?.closest<HTMLElement>("a");
    if (!a || !el.contains(a)) return;
    e.preventDefault();
    const to = goes(a.dataset.to ?? "");
    if (to) hands.open(to);
  };
  el.addEventListener("click", press);
  el.addEventListener("contextmenu", (e) => {
    const a = (e.target as Element).closest<HTMLElement>("a");
    const to = a && goes(a.dataset.to ?? "");
    if (!to) return;
    e.preventDefault();
    hands.address(to);
  });
  el.addEventListener("keydown", (e) => e.key === "Enter" && press(e));
  return el;
}

function diff(step: Step): Child[] {
  return patchOf(step.result).map((p) =>
    h("div", { class: "tk-diff" }, p.lines.map((l) => h("div", { class: l[0] === "+" ? "is-new" : l[0] === "-" ? "is-gone" : "" }, seen(l) || " "))),
  );
}

function stepInside(s: Step, hands: Hands): Child[] {
  const { row, result } = s;
  if (row.kind === "thinking") return [plain(row.text ?? "", "is-words"), rest(row, hands)];
  const given = givenTo(row);
  const out: Child[] = [];
  if (given) out.push(plain(given, "is-asked"));
  const change = row.shape === "change" ? diff(s) : [];
  if (change.length) out.push(...change, result?.more?.patchCut === true && h("div", { class: "tk-faint" }, "The change goes on. The file has all of it."));
  if (!result) out.push(h("div", { class: "tk-faint" }, "No result yet"));
  else if (!change.length || result.failed) out.push(result.text ? plain(result.text, result.failed ? "is-failed" : "") : !result.pictures && h("div", { class: "tk-faint" }, "It printed nothing"));
  if (result) out.push(pictures(result), rest(result, hands));
  return out;
}

/** Its colour is no more than a help: what failed says so in words too. */
const dot = (steps: readonly Step[]): HTMLElement => h("i", { class: "tk-dot is-" + (went(steps) ?? "none"), "aria-hidden": "true" });

function step(s: Step, hands: Hands): HTMLElement {
  const line = stepLine(s.row);
  const c = changed(s);
  const says = s.result?.failed ? "failed" : c && c.plus + c.minus > 0 ? `+${c.plus} −${c.minus}` : "";
  return fold("tk-step", s.row.id, hands, [dot([s]), h("span", { class: "tk-what" }, visible(line.what)), h("span", { class: "tk-with" }, visible(line.with)), says && h("em", { class: s.result?.failed ? "is-failed" : "" }, says)], () => stepInside(s, hands));
}

const time = (at: number): string => (at ? new Date(at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) : "");

export function draw(b: Block, hands: Hands): HTMLElement {
  if (b.kind === "work") {
    if (b.steps.length === 1) return h("div", { class: "tk-block tk-work is-one" }, step(b.steps[0], hands));
    return fold("tk-block tk-work", b.id, hands, [dot(b.steps), summary(b)], () => b.steps.map((s) => step(s, hands)));
  }
  const { row } = b;
  const text = row.text ?? "";
  const block = (cls: string, ...inside: Child[]) => h("div", { class: "tk-block " + cls }, inside);
  switch (b.kind) {
    case "said": {
      const { quote, text: own } = unquoted(text);
      return block("tk-said", row.at > 0 && h("time", null, time(row.at)), hands.back && isPlace(row) && h("span", { class: "tk-back-here" }, button("Go back to here", "Look at what would change, before anything does", () => hands.back!(row))), quote && quoteView(quote.mine, quote.on, seen(quote.words)), seen(own), pictures(row), rest(row, hands), hands.say && under({ mine: true, at: row.at, words: () => seen(own) }, hands.say));
    }
    case "text":
      return block("tk-text", words(text, hands), rest(row, hands), hands.say ? under({ mine: false, at: row.at, words: () => hands.plain(text) }, hands.say) : h("div", { class: "tk-under" }, button("Copy", "Copy this text", () => hands.copy(hands.plain(text)))));
    case "ran":
      return block("tk-ran", h("div", { class: "tk-line" }, seen(row.kind === "shell" ? "! " + text : row.name + " " + text)), (b.out ?? []).map((o) => plain(o.text ?? "", o.failed ? "is-failed" : "")));
    case "compact": {
      const n = (k: string) => (typeof row.more?.[k] === "number" ? Math.round((row.more[k] as number) / 1000) + "k" : null);
      const [from, to] = [n("before"), n("after")];
      const line = "The conversation was summed up here" + (from && to ? `: ${from} to ${to} tokens` : "");
      const all = row.name === "summary" ? [row] : (b.out ?? []);
      return all.length ? fold("tk-block tk-compact", b.id, hands, [line], () => all.map((r) => h("div", null, words(r.text ?? "", hands), rest(r, hands)))) : block("tk-compact", line);
    }
    case "turn":
      return block("tk-note is-small tk-turn", turnLine(row, time(row.at)));
    case "unknown":
      return block("tk-new", "Not shown, because Tether does not know it yet: " + newKinds(b).map(visible).join(", "));
    default:
      if (row.name === "stopped") return block("tk-note is-small", "Stopped");
      return block("tk-note" + (row.failed ? " is-failed" : ""), noteHead(row), plain(text, "is-words"), rest(row, hands));
  }
}

/** Who a notice is from, when it is neither Claude nor the person. */
function noteHead(row: Row): Child {
  if (row.more?.recap === true) return h("b", null, "Recap");
  if (row.kind === "output" || row.name === "note" || row.name === "error") return null;
  if (row.name === "lead") return h("b", null, "From the session that leads it");
  if (row.name === "background") return h("b", null, "From the background");
  return h("b", { title: `It did not come from you, and not from Claude in this session on ${HERE}` }, "Message from " + visible(row.name ?? "somewhere else"));
}
