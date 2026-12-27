// The menu above the box while the person writes "/" or "@". The keyboard stays in the box.
import { h } from "../dom";

export interface Line {
  label: string;
  about?: string;
  /** a word at its end, like "in the terminal" */
  tag?: string;
  /** `send`: with Enter or a click, and not only taken into the box */
  run(send: boolean): void;
}

let ids = 0;

export class Menu {
  readonly el = h("div", { class: "tk-menu", role: "listbox", id: "tk-menu-" + ++ids, "data-agent": "never", hidden: true });
  private lines: Line[] = [];
  private at = 0;

  constructor(private readonly field: HTMLElement) {
    field.setAttribute("aria-controls", this.el.id);
    field.setAttribute("aria-autocomplete", "list");
    // A press in it must not take the keyboard out of the box.
    this.el.addEventListener("mousedown", (e) => e.preventDefault());
  }

  get isOpen(): boolean {
    return !this.el.hidden;
  }

  show(name: string, lines: Line[]): void {
    if (!lines.length) return this.shut();
    // The same line stays marked while the list grows shorter.
    const was = this.lines[this.at]?.label;
    this.lines = lines;
    this.at = this.isOpen ? Math.max(0, lines.findIndex((l) => l.label === was)) : 0;
    this.el.setAttribute("aria-label", name);
    this.el.hidden = false;
    this.el.replaceChildren(
      ...lines.map((l, i) => {
        const el = h("div", { class: "tk-menu-line", role: "option", id: `${this.el.id}-${i}` }, h("b", null, l.label), h("span", null, l.about ?? ""), l.tag && h("em", null, l.tag));
        el.addEventListener("click", (e) => e.isTrusted && this.take(i, true));
        return el;
      }),
    );
    this.mark();
  }

  shut(): void {
    this.el.hidden = true;
    this.lines = [];
    this.at = 0;
    this.el.replaceChildren();
    this.field.removeAttribute("aria-activedescendant");
  }

  private take(i: number, send: boolean): void {
    const l = this.lines[i];
    this.shut();
    l?.run(send);
  }

  private mark(): void {
    [...this.el.children].forEach((el, i) => {
      el.setAttribute("aria-selected", String(i === this.at));
      if (i === this.at) el.scrollIntoView({ block: "nearest" });
    });
    this.field.setAttribute("aria-activedescendant", `${this.el.id}-${this.at}`);
  }

  /** True when the key was for the menu. */
  key(e: KeyboardEvent): boolean {
    if (!this.isOpen || e.isComposing || e.metaKey || e.altKey) return false;
    const n = this.lines.length;
    const down = e.key === "ArrowDown" || (e.ctrlKey && e.key === "n");
    const up = e.key === "ArrowUp" || (e.ctrlKey && e.key === "p");
    if (down || up) {
      this.at = (this.at + (down ? 1 : n - 1)) % n;
      this.mark();
    } else if (e.shiftKey || e.ctrlKey) return false;
    else if (e.key === "Tab" || e.key === "Enter") {
      if (!e.repeat) this.take(this.at, e.key === "Enter");
    } else if (e.key === "Escape") this.shut();
    else return false;
    e.preventDefault();
    e.stopPropagation();
    return true;
  }
}
