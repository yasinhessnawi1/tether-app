import { afterAll, beforeEach, expect, it, vi } from "vitest";

// Just enough of a page for two dialogs, one on top of the other.
class El extends EventTarget {
  children: El[] = [];
  parent: El | null = null;
  dataset = {};
  style = {};
  tabIndex = 0;
  className = "";
  role = "";
  innerHTML = "";
  setAttribute() {}
  cloneNode() {
    return new El();
  }
  appendChild(c: El) {
    c.parent = this;
    this.children.push(c);
    return c;
  }
  remove() {
    this.parent?.children.splice(this.parent.children.indexOf(this), 1);
    this.parent = null;
  }
  contains(el: El | null): boolean {
    return !!el && (el === this || this.contains(el.parent));
  }
  get isConnected() {
    return page.body.contains(this);
  }
  focus() {
    page.activeElement = this;
  }
  getClientRects() {
    return [1];
  }
  querySelectorAll(): El[] {
    return this.children.flatMap((c) => [...(c instanceof Button ? [c] : []), ...c.querySelectorAll()]);
  }
}
class Button extends El {}
class Field extends El {
  type = "text";
}
class Area extends El {}
const page = Object.assign(new EventTarget(), {
  body: new El(),
  activeElement: null as El | null,
  createElement: (tag: string) => (tag === "button" ? new Button() : new El()),
  createElementNS: () => new El(),
  createTextNode: () => new El(),
});
for (const [k, v] of Object.entries({ document: page, Node: El, Element: El, HTMLElement: El, HTMLInputElement: Field, HTMLTextAreaElement: Area })) vi.stubGlobal(k, v);
afterAll(() => vi.unstubAllGlobals());
beforeEach(() => (page.activeElement = page.body));

const key = (k: string, more = {}) => page.dispatchEvent(Object.assign(new Event("keydown", { cancelable: true }), { key: k, ...more }));

it("only the dialog on top has the keyboard", async () => {
  const { openModal, isModalOpen } = await import("./modal");
  const lower = openModal({ title: "New session" });
  const upper = openModal({ title: "Quit?" });
  const [x, cancel, stop] = [upper.root.querySelectorAll<HTMLElement>("button")[0], document.createElement("button"), document.createElement("button")];
  upper.footer.appendChild(cancel);
  upper.footer.appendChild(stop);

  cancel.focus();
  key("Tab");
  expect(document.activeElement, "the browser goes on to the next one").toBe(cancel);
  stop.focus();
  key("Tab");
  expect(document.activeElement).toBe(x);

  key("Escape");
  expect([upper.isOpen(), lower.isOpen(), isModalOpen()]).toEqual([false, true, true]);
  key("Escape");
  expect([lower.isOpen(), isModalOpen()]).toEqual([false, false]);
});

it("a dialog knows whose it is", async () => {
  const { openModal } = await import("./modal");
  const { as, byMenu, madeBy } = await import("../ui/who");
  const mine = (m: { root: HTMLElement }) => madeBy((m.root as unknown as El).children[0], "a");
  const session = as({ person: false, name: "Tests", key: "a" }, () => openModal({ title: "New idea" }));
  const person = byMenu(() => openModal({ title: "New idea" }));
  expect([mine(session), mine(person)]).toEqual([true, false]);
  person.close();
  session.close();
});

it("a click beside a dialog closes it, but not what was typed", async () => {
  const { openModal } = await import("./modal");
  const beside = (m: { root: HTMLElement }) => m.root.dispatchEvent(new Event("mousedown", { cancelable: true }));
  // This page has no bubbling, so the dialog hears of a field through an event that says it came from there.
  const typedIn = (m: { root: HTMLElement }, field: El) => {
    const e = new Event("input");
    Object.defineProperty(e, "target", { value: field });
    (m.root as unknown as El).children[0].dispatchEvent(e);
  };
  const empty = openModal({ title: "Rename" });
  beside(empty);
  expect(empty.isOpen()).toBe(false);

  const ticked = openModal({ title: "Settings" });
  typedIn(ticked, Object.assign(new Field(), { type: "checkbox" }));
  beside(ticked);
  expect(ticked.isOpen()).toBe(false);

  const typed = openModal({ title: "New idea" });
  typedIn(typed, new Area());
  beside(typed);
  expect(typed.isOpen()).toBe(true);
  key("Escape");
  expect(typed.isOpen()).toBe(false);
});
