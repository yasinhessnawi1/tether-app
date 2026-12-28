// The window as text, and things in it by number or name.
import { ownQuestion } from "../waits/index";
import { byName, CARDS_TEXT, listed, onShow, tierOf, waitText, type Thing, type Tier } from "./pure";

const PRESS = 'button, a[href], input, select, textarea, summary, [role="tab"], [role="menuitem"], .ses-row, .ses-head, .prs-row, .ft-row, .ed-tab, .ses-foot';
/** Between the person and Tether alone. No session reads it, presses in it or has a picture of it. */
const PRIVATE = "[data-private]";
/** What all sessions ask the person. One is told only how many there are, and what it asks itself. */
const QUEUE = ".wts";
/** The same with all they say, in the tab Questions. What a session asked itself it reads with shelf_read. */
const CARDS = ".shf-list";
/** Terminals, files and web pages: what stands in them is not the window's. The line for messages is told as a note, below. */
const CLOSED = PRIVATE + ", " + QUEUE + ", " + CARDS + ", .msg, .term-body, .ed-content, iframe, webview, script, style, svg";
const MOST = 30_000;
const LONGEST = 160;

const numbers = new WeakMap<Element, number>();
const byNumber = new Map<number, WeakRef<HTMLElement>>();
let last = 0;

function numberOf(el: HTMLElement): number {
  let n = numbers.get(el);
  if (n === undefined) {
    n = ++last;
    numbers.set(el, n);
    byNumber.set(n, new WeakRef(el));
    if (byNumber.size > 20_000) for (const [k, r] of byNumber) if (!r.deref()?.isConnected) byNumber.delete(k);
  }
  return n;
}

export const seen = (el: Element): boolean => el.getClientRects().length > 0 && getComputedStyle(el).visibility !== "hidden";

/** Whether a picture would show something private. A tab's own button does not count: only its name is on it. */
export const privateOnShow = (): boolean =>
  onShow([...document.querySelectorAll<HTMLElement>(PRIVATE + ':not([role="tab"])')].map((el) => {
    const { width, height } = el.getBoundingClientRect();
    return { shown: seen(el), width, height };
  }));

export function tier(el: Element): Tier {
  if (el.closest(CLOSED) || (el instanceof HTMLInputElement && (el.type === "password" || el.type === "file"))) return "never";
  return tierOf(el.closest<HTMLElement>("[data-agent]")?.dataset.agent);
}

const tidy = (s: string): string => s.replace(/\s+/g, " ").trim();

function words(el: Element): string {
  const parts: string[] = [];
  for (const c of el.childNodes) {
    if (c.nodeType === Node.TEXT_NODE) parts.push(tidy(c.textContent ?? ""));
    else if (c instanceof HTMLElement && !c.matches("button, select, textarea, input") && seen(c)) parts.push(words(c));
  }
  return parts.filter(Boolean).join(" · ");
}

/** The label that stands in the same row, for a field that is not joined to it. */
function beside(el: HTMLElement): Element | null {
  for (let p = el.parentElement, i = 0; p && i < 3; p = p.parentElement, i++) {
    if (p.querySelectorAll("input, select, textarea").length > 1) return null;
    const l = [...p.children].find((c) => c.matches("label, .ses-label") && !c.contains(el));
    if (l) return l;
  }
  return null;
}

function name(el: HTMLElement): string {
  const own = el.getAttribute("aria-label") ?? "";
  if (el instanceof HTMLInputElement || el instanceof HTMLSelectElement || el instanceof HTMLTextAreaElement) {
    const label = el.closest("label") ?? (el.id ? document.querySelector(`label[for="${CSS.escape(el.id)}"]`) : null) ?? beside(el);
    return tidy(own || (label ? words(label) : "") || el.title || el.getAttribute("placeholder") || "").slice(0, LONGEST);
  }
  const text = words(el);
  // a sign such as × or + says less than its title
  return tidy((/[\p{L}\p{N}]{2}/u.test(text) ? text : "") || own || el.title || text).slice(0, LONGEST);
}

function kind(el: HTMLElement): string {
  if (el instanceof HTMLSelectElement) return "choice";
  if (el instanceof HTMLTextAreaElement) return "field";
  if (el instanceof HTMLInputElement) return el.type === "checkbox" || el.type === "radio" ? el.type : "field";
  if (el.matches('[role="tab"], .ed-tab')) return "tab";
  if (el.matches(".ses-menu-item")) return "entry";
  if (el.matches(".ses-row")) return "session";
  if (el.matches(".prs-row")) return "pull request";
  if (el.matches(".ft-row")) return "file";
  if (el.matches(".ses-head, .ses-foot, summary")) return "heading";
  return el.matches("a[href]") ? "link" : "button";
}

function state(el: HTMLElement): string {
  const out: string[] = [];
  if (el instanceof HTMLSelectElement) out.push(`= "${tidy(el.selectedOptions[0]?.text ?? "")}" of ${[...el.options].map((o) => `"${tidy(o.text)}"`).join(", ").slice(0, 400)}`);
  else if (el instanceof HTMLInputElement && (el.type === "checkbox" || el.type === "radio")) out.push(el.checked ? "on" : "off");
  else if ((el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) && el.value) out.push(`= "${el.value.slice(0, 300)}"`);
  else if (el.matches('.is-on, .on, .ses-on, .ses-active, .active, .term-tab-active, [aria-selected="true"]')) out.push("in front");
  if ((el as HTMLButtonElement).disabled) out.push("cannot be used now");
  return out.length ? " (" + out.join("; ") + ")" : "";
}

/** The parts of the window; what lies over it comes last. */
function places(part: string | null): [string, HTMLElement][] {
  const all = [...document.querySelectorAll<HTMLElement>("[data-part]")].filter(seen).map((el): [string, HTMLElement] => [el.dataset.part!, el]);
  for (const el of document.querySelectorAll<HTMLElement>(".ses-modal, .ses-menu")) all.push(["dialog", el]);
  for (const el of document.querySelectorAll<HTMLElement>(".toast")) all.push(["note", el]);
  return part ? all.filter(([n]) => n === part) : all;
}

/** `mine`: this dialog was opened by the session that looks. In any other one stands what is the person's. `tab`: its terminal here. */
export function look(part: string | null, mine: (dialog: Element) => boolean, tab: string | null = null): string {
  const some = places(part).filter(([, el]) => !el.closest(PRIVATE));
  if (!some.length) return part === "dialog" ? "No dialog or menu is open." : part ? `There is no part "${part}" on screen.` : "Nothing is on screen.";
  const out: string[] = [];
  let size = 0;
  const put = (t: string, deep: number) => {
    if (size > MOST) return;
    size += t.length;
    out.push(size > MOST ? "… and more. Look at one part." : "  ".repeat(Math.min(deep, 6)) + t);
  };
  const walk = (el: HTMLElement, deep: number) => {
    if (el.matches(QUEUE) && seen(el)) return put(waitText(Number(el.dataset.count ?? 0), tab === null ? null : ownQuestion(tab)), deep);
    if (el.matches(CARDS) && seen(el)) return put(CARDS_TEXT, deep);
    if (el.matches(CLOSED) || !seen(el)) return;
    if (el.matches(PRESS)) {
      const theirs = tier(el) === "never";
      const secret = (theirs && isField(el)) || (el instanceof HTMLInputElement && el.type === "password");
      put((theirs ? "" : `[${numberOf(el)}] `) + `${kind(el)} "${name(el)}"` + (secret ? "" : state(el)) + (theirs ? " (the person's alone)" : ""), deep);
      for (const b of el.querySelectorAll<HTMLElement>("button")) walk(b, deep + 1);
      return;
    }
    const text = tidy([...el.childNodes].filter((c) => c.nodeType === Node.TEXT_NODE).map((c) => c.textContent ?? "").join(" "));
    if (text) put(text.slice(0, 1000), deep);
    for (const c of el.children) if (c instanceof HTMLElement) walk(c, deep + (text ? 1 : 0));
  };
  for (const [n, el] of some) {
    put(`# ${n}` + (n === "dialog" && el.getAttribute("aria-label") ? `: ${el.getAttribute("aria-label")}` : ""), 0);
    if (n === "dialog" && !mine(el)) put("It was not opened by you, so what stands in it is not shown.", 1);
    else if (el.matches(PRESS)) walk(el, 1);
    else {
      if (n === "note") put(tidy(el.textContent ?? ""), 1);
      else for (const c of el.children) if (c instanceof HTMLElement) walk(c, 1);
    }
  }
  return out.join("\n");
}

/** Everything that can be used now. While a dialog or menu is open, only what is in it. */
function things(): (Thing & { el: HTMLElement })[] {
  const over = places("dialog").map(([, el]) => el);
  const roots = over.length ? [over[over.length - 1]] : places(null).map(([, el]) => el);
  return roots.flatMap((r) => [...r.querySelectorAll<HTMLElement>(PRESS)]).filter((el) => seen(el) && !el.closest(CLOSED)).map((el) => ({ el, at: numberOf(el), kind: kind(el), name: name(el) }));
}

export function find(step: Record<string, unknown>, mine: (dialog: Element) => boolean, only?: (el: HTMLElement) => boolean): HTMLElement {
  if (step.at !== undefined) {
    const el = byNumber.get(Number(step.at))?.deref();
    if (!el?.isConnected || !seen(el)) throw new Error(`[${String(step.at)}] is not on screen any more. Look again.`);
    const over = places("dialog").map(([, d]) => d).pop();
    if (over && !over.contains(el)) throw new Error("A dialog or menu lies over it. Close that first.");
    return el;
  }
  if (typeof step.name !== "string" || !step.name.trim()) throw new Error('Say which one: "name", or "at" with its number.');
  const all = things().filter((t) => !only || only(t.el));
  const over = places("dialog").map(([, d]) => d).pop();
  const told = !over || mine(over);
  // What is the person's alone comes second: a session means what it can use.
  const usable = byName(all.filter((t) => tier(t.el) !== "never"), step.name);
  const some = usable.length ? usable : byName(all, step.name);
  if (some.length === 1) return some[0].el;
  if (!some.length) throw new Error(`Nothing on screen is called "${step.name}".` + (all.length && told ? ` There is: ${listed(all)}` : ""));
  throw new Error(`Several are called "${step.name}"` + (told ? `: ${listed(some)}. Use "at".` : "."));
}

export const isField = (el: HTMLElement): boolean => el instanceof HTMLSelectElement || el instanceof HTMLTextAreaElement || (el instanceof HTMLInputElement && !["checkbox", "radio", "button", "submit"].includes(el.type));

const value = (f: HTMLElement): string =>
  f instanceof HTMLSelectElement ? tidy(f.selectedOptions[0]?.text ?? "") : f instanceof HTMLInputElement && (f.type === "checkbox" || f.type === "radio") ? (f.checked ? "yes" : "no") : (f as HTMLInputElement).value;

/** Where it is and what stands around it, for the person who is asked. */
export function about(el: HTMLElement): { what: string; more: string } {
  const box = el.closest<HTMLElement>(".ses-modal");
  const row = el.parentElement?.closest<HTMLElement>(".prs-row, .ses-row, .term-tab, .ed-tab, .dev-row");
  const place = box?.getAttribute("aria-label") ?? (row ? name(row) : "");
  const fields = box ? [...box.querySelectorAll<HTMLElement>("input, select, textarea")].filter((f) => seen(f) && (f as HTMLInputElement).type !== "password") : [];
  return {
    what: `press "${name(el)}"` + (place ? ` in "${place}"` : ""),
    more: fields.map((f) => [name(f), value(f)]).filter(([, v]) => v).map(([n, v]) => n + ": " + v).join("\n"),
  };
}

export { name as nameOf };
