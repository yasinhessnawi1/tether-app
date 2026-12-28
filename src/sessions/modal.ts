import "./sessions.css";
import { h } from "../dom";
import { icon } from "../ui/icons";
import { refocus } from "../ui/refocus";
import { madeNow } from "../ui/who";

export interface Modal {
  root: HTMLElement;
  body: HTMLElement;
  footer: HTMLElement;
  close(): void;
  isOpen(): boolean;
}

export interface ModalOpts {
  /** Says the act: "Close tab", not "Are you sure?". */
  title: string;
  /** A question, a form, a list to choose from, something with parts; the map alone is wider. */
  width?: 440 | 560 | 640 | 760 | 1040;
  /** What a session may do in it, see drive/pure. Without this the person is asked each time. */
  agent?: "ask" | "never";
  onClose?: () => void;
}

/** The dialogs that are up, the one on top last. Only that one has the keyboard. */
const up: HTMLElement[] = [];

/** The web view of a tab lies over the page: it steps aside while a dialog is up, or a menu that it would cover. */
export function pageMoved(): void {
  document.dispatchEvent(new Event("tether:modal"));
}

/** True while a dialog is up: global shortcuts and a second dialog wait for it. */
export function isModalOpen(): boolean {
  return up.length > 0;
}

const FOCUSABLE = 'button, input, select, textarea, a[href], [tabindex]:not([tabindex="-1"])';

/** So long a hint stays in a dialog when nobody tries again. */
const SAID_MS = 6000;
const said = new WeakMap<HTMLElement, (text: string, error: boolean) => void>();
/** In the dialog on top, above its buttons, until the next try. Not in one that only asks yes or no: there it could be taken for a part of the question. */
export function sayInDialog(text: string, error: boolean): void {
  const top = up[up.length - 1];
  if (top) said.get(top)?.(text, error);
}

/** Something with words in it, so not a tick or a slider. */
const isText = (t: EventTarget | null): boolean => t instanceof HTMLTextAreaElement || (t instanceof HTMLInputElement && !["checkbox", "radio", "range", "button", "submit"].includes(t.type));

/** A dialog. Escape closes it, and a click beside it as long as nothing was typed. It takes the keyboard while it is open. */
export function openModal(opts: ModalOpts): Modal {
  let open = true;
  const body = h("div", { class: "ses-modal-body" });
  const footer = h("div", { class: "ses-modal-footer" });
  const closeBtn = h("button", { class: "ses-icon-btn", type: "button", title: "Close", "aria-label": "Close" }, icon("x"));
  const box = h(
    "div",
    { class: "ses-modal", role: "dialog" },
    h("div", { class: "ses-modal-head" }, h("span", { class: "ses-modal-title" }, opts.title), closeBtn),
    body,
    footer,
  );
  box.setAttribute("aria-modal", "true");
  box.setAttribute("aria-label", opts.title);
  if (opts.agent) box.dataset.agent = opts.agent;
  madeNow(box);
  box.tabIndex = -1;
  box.style.width = (opts.width ?? 560) / 10 + "rem";
  const root = h("div", { class: "ses-modal-backdrop" }, box);
  const before = document.activeElement instanceof HTMLElement ? document.activeElement : null;

  const onKey = (e: KeyboardEvent) => {
    if (up[up.length - 1] !== root) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
      return;
    }
    if (e.key !== "Tab") return;
    // keep Tab inside the dialog, so it cannot reach the terminal behind the backdrop
    const items = Array.from(box.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
      (el) => !(el as HTMLButtonElement).disabled && el.getClientRects().length > 0,
    );
    const cur = document.activeElement;
    const inside = cur instanceof Node && box.contains(cur);
    const first = items[0];
    const last = items[items.length - 1];
    if (!items.length) {
      e.preventDefault();
      box.focus();
    } else if (e.shiftKey && (!inside || cur === first || cur === box)) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && (!inside || cur === last)) {
      e.preventDefault();
      first.focus();
    }
  };
  // focus that lands behind the backdrop (a terminal that focuses itself) comes back;
  // a menu or another overlay opened on top keeps it
  const onFocusIn = (e: FocusEvent) => {
    const t = e.target;
    if (up[up.length - 1] !== root || !(t instanceof Element) || root.contains(t)) return;
    if (t.closest('.ses-menu, [role="dialog"], [aria-modal="true"]')) return;
    box.focus();
  };
  function close(): void {
    if (!open) return;
    open = false;
    up.splice(up.indexOf(root), 1);
    pageMoved();
    document.removeEventListener("keydown", onKey, true);
    document.removeEventListener("focusin", onFocusIn, true);
    const cur = document.activeElement;
    const hadFocus = !cur || cur === document.body || root.contains(cur);
    root.remove();
    // give the keyboard back, unless something else (a new terminal tab) already took it
    if (hadFocus) refocus(before);
    try {
      opts.onClose?.();
    } catch {
      /* ignore */
    }
  }
  closeBtn.addEventListener("click", close);
  let typed = false;
  box.addEventListener("input", (e) => (typed ||= isText(e.target)));
  root.addEventListener("mousedown", (e) => {
    if (e.target !== root) return;
    if (typed) e.preventDefault(); // the field keeps the keyboard
    else close();
  });
  if (opts.agent !== "never") {
    const line = h("div", { class: "ses-modal-said" });
    let gone = 0;
    const away = () => (clearTimeout(gone), line.remove());
    // Before the click does its work, which may say the next thing.
    box.addEventListener("click", (e) => (e.target as Element).closest("button") && away(), true);
    box.addEventListener("input", away);
    said.set(root, (text, error) => {
      away();
      line.textContent = text;
      line.classList.toggle("is-error", error);
      footer.before(line);
      if (!error) gone = window.setTimeout(away, SAID_MS);
    });
  }
  document.addEventListener("keydown", onKey, true);
  document.addEventListener("focusin", onFocusIn, true);
  up.push(root);
  document.body.appendChild(root);
  pageMoved();
  box.focus();
  return { root, body, footer, close, isOpen: () => open };
}

export function errText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e && typeof e === "object" && "message" in e) return String((e as { message: unknown }).message);
  try {
    return JSON.stringify(e);
  } catch {
    return String(e);
  }
}
