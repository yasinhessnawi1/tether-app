// The form of a tool server on the page of its session. Tether itself has worked out the fields (`form.rs`), and checks
// the values once more before they go. Nothing is filled in by itself: what the server suggests is only shown.
import { h } from "../dom";
import { visible, type Ask, type Question } from "../notch/pure";

export type Kind = "text" | "number" | "whole" | "yesNo" | "one" | "some";
export interface Choice { value: string; label: string }
export interface Field { key: string; title: string; about: string; kind: Kind; required: boolean; min: number | null; max: number | null; format: string | null; choices: Choice[]; suggests: unknown }
export interface Form { server: string; message: string; fields: Field[]; url: string | null }
/** What the person has put in so far, by field: words as they were typed. */
export type Values = Map<string, string | boolean | string[]>;

/** What a card is drawn from. Its number is not in it: what is written in a card stays when another one comes or goes. */
export const cardIs = (a: Ask): string => JSON.stringify([a.away, a.sent, a.long, a.doubt, a.ways]);

/** What was put into a card with questions before it was drawn anew. */
export function givenIn(values: Values, qs: readonly Question[]): { chosen: Map<string, string[]>; own: Map<string, string> } {
  const chosen = new Map<string, string[]>();
  const own = new Map<string, string>();
  for (const { question: q } of qs) {
    const [c, o] = [values.get("chosen " + q), values.get("own " + q)];
    if (Array.isArray(c)) chosen.set(q, [...c]);
    if (typeof o === "string") own.set(q, o);
  }
  return { chosen, own };
}

const KINDS: readonly string[] = ["text", "number", "whole", "yesNo", "one", "some"];
const obj = (v: unknown): Record<string, unknown> => (v && typeof v === "object" ? (v as Record<string, unknown>) : {});
const num = (v: unknown): number | null => (typeof v === "number" ? v : null);

/** Null: a shape this build cannot show whole. It may come from another machine. */
export function formOf(a: Ask): Form | null {
  const i = obj(a.input);
  if (a.tool !== "Elicitation" || a.long || i.hidden !== false || typeof i.server !== "string" || typeof i.message !== "string" || !Array.isArray(i.fields)) return null;
  const fields: Field[] = [];
  for (const v of i.fields) {
    const f = obj(v);
    const choices = Array.isArray(f.choices) ? f.choices.map((c) => ({ value: obj(c).value, label: obj(c).label })) : null;
    if (typeof f.key !== "string" || typeof f.title !== "string" || typeof f.about !== "string" || !KINDS.includes(String(f.kind)) || !choices?.every((c): c is Choice => typeof c.value === "string" && typeof c.label === "string")) return null;
    fields.push({ key: f.key, title: f.title, about: f.about, kind: f.kind as Kind, required: f.required === true, min: num(f.min), max: num(f.max), format: typeof f.format === "string" ? f.format : null, choices, suggests: f.suggests ?? null });
  }
  return { server: i.server, message: i.message, fields, url: typeof i.url === "string" ? i.url : null };
}

/** The address of a tool server, or null when what is shown is not what a browser would open. */
export function addressOf(form: Form, far: boolean): string | null {
  try {
    const to = new URL(form.url ?? "");
    // One that leads to the computer itself means the one of the session.
    const own = /^(localhost|127\.|0\.0\.0\.0|\[::1\])/.test(to.hostname) || to.hostname.endsWith(".localhost");
    const same = to.href === form.url || to.href === form.url + "/";
    return /^https?:$/.test(to.protocol) && same && !to.username && !to.password && !(far && own) ? form.url : null;
  } catch {
    return null;
  }
}

/** What goes to the server. What was left empty is not in it, and `wrong` says what is still to do. */
export function contentOf(form: Form, values: Values): { content: Record<string, unknown> } | { wrong: string } {
  const content: Record<string, unknown> = {};
  for (const f of form.fields) {
    const v = values.get(f.key);
    const none = v === undefined || v === "" || (Array.isArray(v) && !v.length);
    if (none) {
      if (!f.required) continue;
      // No choice at all can be an answer, where none is needed.
      if (f.kind !== "some" || (f.min ?? 0) > 0) return { wrong: visible(f.title) + ": this is needed." };
    }
    if (f.kind === "number" || f.kind === "whole") {
      const n = String(v).trim();
      if (!/^[+-]?(\d+([.,]\d+)?|[.,]\d+)$/.test(n)) return { wrong: visible(f.title) + ": this takes a number." };
      content[f.key] = Number(n.replace(",", "."));
    } else content[f.key] = v ?? [];
  }
  return { content };
}

/** What a field takes, in a few words. */
export function hint(f: Field): string {
  const of = { text: " letters", some: " of these", number: "", whole: "", yesNo: "", one: "" }[f.kind];
  const some = (n: number) => n + (n === 1 && f.kind === "text" ? " letter" : of);
  const range = f.min !== null && f.max !== null ? (f.min === f.max ? "Exactly " + some(f.min) : f.min + " to " + some(f.max)) : f.min !== null ? "At least " + some(f.min) : f.max !== null ? "At most " + some(f.max) : f.kind === "whole" ? "A whole number" : f.kind === "number" ? "A number" : "";
  const looks = { email: "An e-mail address", uri: "An address, such as https://example.com", date: "A day, such as 2030-01-31", "date-time": "A time, such as 2030-01-31T09:30:00Z" }[f.format ?? ""] ?? "";
  return [range, looks].filter(Boolean).join(". ");
}

const labelOf = (f: Field, v: string): string => f.choices.find((c) => c.value === v)?.label ?? v;

/** The suggestion in words, and as the person would have put it in. */
export function suggested(f: Field): { says: string; is: string | boolean | string[] } | null {
  const v = f.suggests;
  if (v === null || v === undefined || v === "") return null;
  if (typeof v === "boolean") return { says: v ? "Yes" : "No", is: v };
  if (Array.isArray(v)) return v.length ? { says: v.map((x) => labelOf(f, String(x))).join(", "), is: v.map(String) } : null;
  return { says: labelOf(f, String(v)), is: String(v) };
}

/** Beyond this a list is one to open. */
const SIDE_BY_SIDE = 8;

/** One field. `send`: Enter in it. */
function row(f: Field, values: Values, send: () => void): HTMLElement {
  const id = "tk-form-" + Math.random().toString(36).slice(2);
  const says = h("small", { id: id + "-says" }, visible(f.about));
  const takes = h("small", { id: id + "-takes" }, hint(f));
  const by = { "aria-describedby": [f.about && says.id, takes.textContent && takes.id].filter(Boolean).join(" ") || null };
  const name = [visible(f.title), !f.required && h("small", null, " (if you like)")];
  const own = suggested(f);
  let control: HTMLElement;
  let show: () => void;
  const labelled = f.kind === "text" || f.kind === "number" || f.kind === "whole" || (f.kind === "one" && f.choices.length > SIDE_BY_SIDE);
  if (f.kind === "text" || f.kind === "number" || f.kind === "whole") {
    const input = h("input", { class: "tk-field", id, type: "text", autocomplete: "off", "aria-required": String(f.required), inputmode: f.kind === "number" ? "decimal" : f.kind === "whole" ? "numeric" : null, ...by });
    show = () => void (input.value = String(values.get(f.key) ?? ""));
    input.addEventListener("input", () => values.set(f.key, input.value));
    input.addEventListener("keydown", (e) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        input.blur();
      } else if (e.key === "Enter" && !e.isComposing) send();
    });
    control = input;
  } else if (labelled) {
    const list = h("select", { class: "tk-field", id, "aria-required": String(f.required), ...by }, h("option", { value: "" }, "Choose"), f.choices.map((c, i) => h("option", { value: String(i) }, visible(c.label))));
    show = () => void (list.value = String(f.choices.findIndex((c) => c.value === values.get(f.key))).replace("-1", ""));
    list.addEventListener("change", () => (list.value ? values.set(f.key, f.choices[Number(list.value)].value) : values.delete(f.key)));
    control = list;
  } else {
    const all: { is: string | boolean; label: string }[] = f.kind === "yesNo" ? [{ is: true, label: "Yes" }, { is: false, label: "No" }] : f.choices.map((c) => ({ is: c.value, label: visible(c.label) }));
    const chosen = (is: string | boolean) => {
      const v = values.get(f.key);
      return Array.isArray(v) ? v.includes(String(is)) : v === is;
    };
    const buttons = all.map(({ is, label }) => {
      const b = h("button", { class: "tk-choice", type: "button" }, label);
      b.addEventListener("click", () => {
        const v = values.get(f.key);
        // In the order they are shown. The same again takes it back.
        if (f.kind === "some") values.set(f.key, f.choices.map((c) => c.value).filter((c) => (c === is) !== (Array.isArray(v) && v.includes(c))));
        else if (v === is) values.delete(f.key);
        else values.set(f.key, is);
        show();
      });
      return b;
    });
    show = () => buttons.forEach((b, i) => b.setAttribute("aria-pressed", String(chosen(all[i].is))));
    control = h("div", { class: "tk-pills", role: "group", "aria-labelledby": id, ...by }, buttons);
  }
  show();
  const use = own && h("button", { class: "tk-quiet", type: "button", onClick: () => (values.set(f.key, own.is), show()) }, "Use it");
  if (use) use.setAttribute("aria-label", "Use the suggestion for " + visible(f.title));
  return h(
    "div",
    { class: "tk-form-row" },
    labelled ? h("label", { for: id }, name) : h("span", { id, class: "tk-form-name" }, name),
    f.about && says,
    control,
    takes.textContent && takes,
    own && h("small", { class: "tk-form-own" }, "Suggested: " + visible(own.says) + " ", use),
  );
}

export interface FormHands {
  /** An error leaves the form open. */
  accept(content: Record<string, unknown>): Promise<string | null>;
  open(url: string): Promise<void>;
  /** The other answers: no, not now, and the terminal. */
  others: HTMLElement[];
  terminal: HTMLElement;
}

export function drawForm(form: Form, values: Values, far: boolean, hands: FormHands): HTMLElement[] {
  const wrong = h("p", { class: "tk-warn", role: "alert" });
  const main = (label: string, run: () => Promise<string | null>) => {
    const b = h("button", { class: "btn btn-primary", type: "button" }, label);
    b.addEventListener("click", () => void run().then((why) => void (wrong.textContent = why ?? "")));
    return b;
  };
  // In sight however long the form is: a no is as near as a yes, and so is what is still missing.
  const foot = (...all: (HTMLElement | HTMLElement[])[]) => h("div", { class: "tk-form-foot" }, wrong, h("div", { class: "tk-acts" }, all));
  const says = h("p", { class: "tk-ask tk-form-says" }, visible(form.message));
  if (form.url !== null) {
    const url = addressOf(form, far);
    if (url === null) return [says, h("code", { class: "tk-form-url" }, visible(form.url)), h("p", null, "This address cannot be opened from here."), foot(hands.others, hands.terminal)];
    const go = main("Open this address", async () => {
      try {
        await hands.open(url);
      } catch (e) {
        return "The browser could not be opened: " + String(e);
      }
      return hands.accept({});
    });
    return [says, h("code", { class: "tk-form-url" }, url), h("p", null, `It opens in the browser of this computer, and ${visible(form.server)} hears that you said yes.`), foot(go, hands.others, hands.terminal)];
  }
  const send = async () => {
    const got = contentOf(form, values);
    return "wrong" in got ? got.wrong : hands.accept(got.content);
  };
  const go = main("Send", send);
  return [says, h("div", { class: "tk-form" }, form.fields.map((f) => row(f, values, () => go.click()))), foot(go, hands.others, hands.terminal)];
}
