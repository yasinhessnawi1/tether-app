// An answer in the page: safe HTML from `text.ts`, put into what stands there already.
import "../talk/talk.css";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api } from "../api";
import { h } from "../dom";
import { goes, seen, type Goes } from "../talk/text";
import { highlightCode, sanitized } from "../viewer/markdown";
import { answers, held, spoken, type Look } from "./text";

export { whereOf, type Look } from "./text";

const text = answers(highlightCode);
/** Code gets its colours when it is whole. */
const bare = answers();
const NOTHING: Look = { at: 0, since: 0, known: {}, where: {} };

function made(html: string): DocumentFragment {
  const all = sanitized(html);
  for (const s of all.querySelectorAll<HTMLElement>("span[data-ref]:not(.is-gone)")) s.replaceWith(h("button", { class: s.className, type: "button", "data-ref": s.dataset.ref, title: s.title, "aria-label": `${s.textContent}. ${s.title}` }, h("span", null, s.textContent)));
  // This one does nothing, and is reached by keyboard only to be read.
  for (const s of all.querySelectorAll<HTMLElement>("span[data-ref].is-gone")) {
    for (const [k, v] of [["role", "note"], ["tabindex", "0"], ["aria-label", `${s.textContent}. ${s.title}`]]) s.setAttribute(k, v);
    s.replaceChildren(h("span", null, s.textContent));
  }
  for (const head of all.querySelectorAll(".tk-code-head")) head.append(h("button", { class: "tk-quiet", type: "button", title: "Copy this code", "data-copy": "" }, "Copy"));
  return all;
}

const same = (a: Node, b: Node): boolean => a.nodeName === b.nodeName && (!(a instanceof HTMLElement && b instanceof HTMLElement) || a.dataset.ref === b.dataset.ref);

/** Makes `old` look like `now`. What is there already stays, so a button does not change under the pointer, and what somebody has marked stays marked. */
export function grow(old: Node, now: Node): void {
  const all = [...now.childNodes];
  all.forEach((n, i) => {
    const o = old.childNodes[i];
    if (!o) return void old.appendChild(n);
    if (!same(o, n)) return void old.replaceChild(n, o);
    if (o instanceof Text && n instanceof Text) {
      if (o.data === n.data) return;
      if (n.data.startsWith(o.data)) o.appendData(n.data.slice(o.data.length));
      else o.data = n.data;
    } else if (o instanceof Element && n instanceof Element && !o.isEqualNode(n)) {
      for (const a of [...o.attributes]) if (!n.hasAttribute(a.name)) o.removeAttribute(a.name);
      for (const a of n.attributes) if (o.getAttribute(a.name) !== a.value) o.setAttribute(a.name, a.value);
      grow(o, n);
    }
  });
  while (old.childNodes.length > all.length) old.lastChild!.remove();
}

/** `live`: it is still being written. */
export const fill = (el: Element, words: string, look: Look, live: boolean): void => grow(el, made(live ? bare.html(held(words), look) : text.html(words, look)));

/** Words of a file. `cut`: they end somewhere. */
export const noted = (words: string, cut: boolean): DocumentFragment => made(text.html(cut ? held(words) : words, NOTHING));

export const aloud = (words: string, look: Look): string => seen(spoken(bare.html(words, look)));

/**
 * What can be pressed in the words inside `host`. Where a link leads, and all of a reference, stands in the line that is
 * returned; it is a part of the page, for no word of a talk goes into a dialog.
 */
export function presses(host: HTMLElement, acts: { open(ref: string): void; failed(e: unknown): void }): HTMLElement {
  const line = h("div", { class: "psn-tells", role: "group", "aria-label": "The address of a link", hidden: true });
  let from: HTMLElement | null = null;
  const close = () => {
    const had = line.contains(document.activeElement);
    line.hidden = true;
    if (had) from?.focus();
  };
  const quiet = (label: string, run: () => void) => h("button", { class: "tk-quiet", type: "button", onClick: run }, label);
  const copy = (t: string) => void api.clipboardWrite(t).catch(acts.failed);
  const web = (url: string) => void openUrl(url).catch(acts.failed);
  const address = (to: Goes, a: HTMLElement) => {
    from = a;
    const says = to.to === "web" ? to.url : to.path;
    const why = to.to === "file" ? "It does not say on which computer this file is." : to.ask ? "This address carries a lot with it." : "";
    const does = quiet("Copy address", () => (copy(says), close()));
    line.setAttribute("role", "group");
    line.replaceChildren(h("div", null, why && h("div", null, why), h("code", null, seen(says))), to.to === "web" && to.ask ? quiet("Open it", () => (web(to.url), close())) : "", does, quiet("Close", close));
    line.hidden = false;
    does.focus();
  };
  const link = (e: Event) => {
    const a = (e.target as Element | null)?.closest<HTMLElement>("a[data-to]") ?? null;
    const to = a && host.contains(a) ? goes(a.dataset.to ?? "") : null;
    return a && to ? { a, to } : null;
  };
  const press = (e: Event) => {
    const it = link(e);
    if (!it) return;
    e.preventDefault();
    if (it.to.to === "web" && !it.to.ask) web(it.to.url);
    else address(it.to, it.a);
  };
  host.addEventListener("click", (e) => {
    const on = e.target as Element;
    const ref = on.closest<HTMLElement>("button[data-ref]");
    if (ref) return acts.open(ref.dataset.ref!);
    const code = on.closest("[data-copy]");
    if (code) return copy(code.closest(".tk-code")?.querySelector("pre")?.textContent ?? "");
    press(e);
  });
  host.addEventListener("contextmenu", (e) => {
    const it = link(e);
    if (it) (e.preventDefault(), address(it.to, it.a));
  });
  host.addEventListener("keydown", (e) => {
    if (e.key === "Enter") press(e);
    else if (e.key === "Escape" && !line.hidden) (e.stopPropagation(), close());
  });
  /** An address stays until it is closed. */
  const tell = () => {
    if (line.getAttribute("role") === "presentation") line.hidden = true;
  };
  // A pointer gets this from the title. A voice has it as the name of the button.
  host.addEventListener("focusin", (e) => {
    const on = e.target as HTMLElement;
    if (line.contains(on)) return;
    if (!on.matches("[data-ref]") || !on.matches(":focus-visible")) return tell();
    line.hidden = false;
    line.setAttribute("role", "presentation");
    line.replaceChildren(h("div", { "aria-hidden": "true" }, on.title));
  });
  host.addEventListener("focusout", () => tell());
  return line;
}
