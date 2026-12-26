import "./sessions.css";
import { h } from "../dom";
import { stepTo } from "./pure";

export interface Modal {
  root: HTMLElement;
  body: HTMLElement;
  footer: HTMLElement;
  close(): void;
  isOpen(): boolean;
}

export interface ModalOpts {
  title: string;
  width?: number;
  /** What a session may do in it, see drive/pure. Without this the person is asked each time. */
  agent?: "ask" | "never";
  onClose?: () => void;
}

/** The dialogs that are up, the one on top last. Only that one has the keyboard. */
const up: HTMLElement[] = [];

/** Where the menu lies that is open. */
let menuAt: DOMRect | null = null;

/** The web view of a tab lies over the page: it steps aside while a dialog is up, or a menu that it would cover. */
function announce(): void {
  document.dispatchEvent(new Event("tether:modal"));
}

/** True while a dialog is up: global shortcuts and a second dialog wait for it. */
export function isModalOpen(): boolean {
  return up.length > 0;
}

/** Something of the page has to be seen here, where a web view would lie over it. */
export function coveredByPage(at: { x: number; y: number; width: number; height: number }): boolean {
  const m = menuAt;
  return isModalOpen() || (m !== null && m.left < at.x + at.width && m.right > at.x && m.top < at.y + at.height && m.bottom > at.y);
}

const FOCUSABLE = 'button, input, select, textarea, a[href], [tabindex]:not([tabindex="-1"])';

/** A small modal: backdrop click and Escape close it. It takes the keyboard while it is open. */
export function openModal(opts: ModalOpts): Modal {
  let open = true;
  const body = h("div", { class: "ses-modal-body" });
  const footer = h("div", { class: "ses-modal-footer" });
  const closeBtn = h("button", { class: "ses-icon-btn", type: "button", title: "Close" }, "×");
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
  box.tabIndex = -1;
  if (opts.width) box.style.width = opts.width + "px";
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
    announce();
    document.removeEventListener("keydown", onKey, true);
    document.removeEventListener("focusin", onFocusIn, true);
    const cur = document.activeElement;
    const hadFocus = !cur || cur === document.body || root.contains(cur);
    root.remove();
    // give the keyboard back, unless something else (a new terminal tab) already took it
    if (hadFocus && before && before.isConnected) before.focus();
    try {
      opts.onClose?.();
    } catch {
      /* ignore */
    }
  }
  closeBtn.addEventListener("click", close);
  root.addEventListener("mousedown", (e) => {
    if (e.target === root) close();
  });
  document.addEventListener("keydown", onKey, true);
  document.addEventListener("focusin", onFocusIn, true);
  up.push(root);
  document.body.appendChild(root);
  announce();
  box.focus();
  return { root, body, footer, close, isOpen: () => open };
}

export interface MenuItem {
  label: string;
  action: () => void;
  disabled?: boolean;
  separatorBefore?: boolean;
  /** A choice, and whether it holds: it gets a tick. */
  on?: boolean;
  /** A session needs a yes each time for this entry, whatever holds for the menu. */
  agent?: "each";
}

/** A context menu at a screen position; closes on outside click, Escape, blur or scroll. The arrow keys go through it. */
export function openMenu(x: number, y: number, items: MenuItem[], agent: "ask" | "each" = "each"): () => void {
  const menu = h("div", { class: "ses-menu", role: "menu", "data-agent": agent });
  let open = true;
  const before = document.activeElement;
  const close = () => {
    if (!open) return;
    open = false;
    const had = menu.contains(document.activeElement);
    menu.remove();
    menuAt = null;
    announce();
    if (had && before instanceof HTMLElement && before.isConnected) before.focus();
    document.removeEventListener("mousedown", onDown, true);
    document.removeEventListener("keydown", onKey, true);
    window.removeEventListener("blur", close);
    window.removeEventListener("resize", close);
  };
  const onDown = (e: MouseEvent) => {
    if (!menu.contains(e.target as Node)) close();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      e.stopPropagation();
      const rows = Array.from(menu.querySelectorAll<HTMLElement>("button:not(:disabled)"));
      rows[stepTo(rows.length, rows.indexOf(document.activeElement as HTMLElement), e.key) ?? 0]?.focus();
    }
  };
  for (const it of items) {
    if (it.separatorBefore) menu.appendChild(h("div", { class: "ses-menu-sep" }));
    const row = h("button", { class: "ses-menu-item", type: "button" }, it.label);
    if (it.disabled) row.disabled = true;
    if (it.on !== undefined) {
      row.setAttribute("role", "menuitemcheckbox");
      row.setAttribute("aria-checked", String(it.on));
    }
    if (it.agent) row.dataset.agent = it.agent;
    row.addEventListener("click", () => {
      close();
      try {
        it.action();
      } catch (err) {
        console.error(err);
      }
    });
    menu.appendChild(row);
  }
  document.body.appendChild(menu);
  const r = menu.getBoundingClientRect();
  const left = Math.max(4, Math.min(x, window.innerWidth - r.width - 4));
  const top = Math.max(4, Math.min(y, window.innerHeight - r.height - 4));
  menu.style.left = left + "px";
  menu.style.top = top + "px";
  menuAt = new DOMRect(left, top, r.width, r.height);
  announce();
  document.addEventListener("mousedown", onDown, true);
  document.addEventListener("keydown", onKey, true);
  window.addEventListener("blur", close);
  window.addEventListener("resize", close);
  return close;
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
