// The drawings of the interface: icons on a grid of 16 with a round line of 1.5, signs on one of 12. They stand
// once on the page, and each use points there: a list can have hundreds. They take the colour of the text.
import "./icons.css";

const ICONS = {
  side: '<rect x="1.8" y="2.8" width="12.4" height="10.4" rx="2"/><path d="M6.2 2.8v10.4"/>',
  panel: '<rect x="1.8" y="2.8" width="12.4" height="10.4" rx="2"/><path d="M1.8 9.4h12.4"/>',
  theme: '<circle cx="8" cy="8" r="5.6"/><path d="M8 2.4a5.6 5.6 0 0 1 0 11.2z" fill="currentColor" stroke="none"/>',
  plus: '<path d="M8 3v10M3 8h10"/>',
  x: '<path d="m4.5 4.5 7 7M11.5 4.5l-7 7"/>',
  up: '<path d="M8 13V3M4 7l4-4 4 4"/>',
  down: '<path d="M8 3v10M4 9l4 4 4-4"/>',
  back: '<path d="M13 8H3.5M7 4.5 3.5 8 7 11.5"/>',
  open: '<path d="m4.5 6.5 3.5 3.5 3.5-3.5"/>',
  closed: '<path d="m6.5 4.5 3.5 3.5-3.5 3.5"/>',
  turn: '<path d="M13 8a5 5 0 1 1-1.5-3.5L13 6M13 2.8V6H9.8"/>',
  term: '<path d="m3 4.5 3.5 3.5L3 11.5M8.5 12H13"/>',
  out: '<path d="M5.5 4H12v6.5M12 4l-8 8"/>',
  tick: '<path d="m3.5 8.5 3 3 6-7"/>',
  sound: '<path d="M2.5 6.2h2.3L8 3.5v9L4.8 9.8H2.5ZM10.5 6a3 3 0 0 1 0 4M12.3 4.2a5.5 5.5 0 0 1 0 7.6"/>',
  archive: '<rect x="2" y="3" width="12" height="3" rx=".6"/><path d="M3 6v7h10V6M6.5 8.7h3"/>',
  unarchive: '<path d="M3 9v4h10V9M8 10V3M5.3 5.5 8 2.8l2.7 2.7"/>',
  people: '<circle cx="6" cy="5.5" r="2.3"/><path d="M1.8 13c.3-2.4 2-3.8 4.2-3.8s3.9 1.4 4.2 3.8M10.6 3.4a2.2 2.2 0 0 1 0 4.2M12.2 9.6c1.2.5 1.9 1.7 2.1 3.4"/>',
};
const SIGNS = {
  needs: '<path d="M6 .9 11.1 6 6 11.1 .9 6Z" fill="currentColor" stroke-width="1.1" stroke-linejoin="round" style="stroke:var(--signal-line)"/>',
  error: '<path d="M6 1.2 11.3 10.6H.7Z" fill="currentColor"/>',
  done: '<circle cx="6" cy="6" r="4.6" fill="currentColor"/>',
  work: '<circle cx="6" cy="6" r="4.4" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M1.6 6A4.4 4.4 0 0 0 10.4 6Z" fill="currentColor"/>',
  ready: '<circle cx="6" cy="6" r="4.4" fill="none" stroke="currentColor" stroke-width="1.4"/>',
  limit: '<path d="M4 2v8M8 2v8" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"/>',
  ended: '<path d="M2.5 6h7" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/>',
  closed: "",
  page: '<rect x="1.8" y="1.8" width="8.4" height="8.4" rx="1.6" fill="none" stroke="currentColor" stroke-width="1.4"/>',
};
export type Icon = keyof typeof ICONS;
export type Sign = keyof typeof SIGNS;

const NS = "http://www.w3.org/2000/svg";
let there = false;
function sheet(): void {
  if (there) return;
  there = true;
  const all = document.createElementNS(NS, "svg");
  all.setAttribute("class", "ui-sheet");
  all.setAttribute("aria-hidden", "true");
  const symbols = (some: Record<string, string>, before: string, box: string) =>
    Object.entries(some).map(([name, lines]) => `<symbol id="${before}${name}" ${box}>${lines}</symbol>`).join("");
  all.innerHTML =
    symbols(ICONS, "i-", 'viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"') + symbols(SIGNS, "s-", 'viewBox="0 0 12 12"');
  document.body.prepend(all);
}

function drawing(cls: string, of: string): SVGSVGElement {
  sheet();
  const el = document.createElementNS(NS, "svg");
  el.setAttribute("class", cls);
  el.setAttribute("aria-hidden", "true");
  const use = document.createElementNS(NS, "use");
  use.setAttribute("href", of);
  el.appendChild(use);
  return el;
}

export const icon = (name: Icon): SVGSVGElement => drawing("icon", "#i-" + name);

/** The sign of a state. What it means stands beside it in words, or in the title of what it is in. */
export function sign(name: Sign): SVGSVGElement {
  const el = drawing("sign sign-" + name, "#s-" + name);
  el.dataset.sign = name;
  return el;
}

const DROP_MS = 260;
/** Another state. `fresh`: it began now and is not only read now, so one that starts to need the person drops into place. */
export function setSign(el: SVGSVGElement, name: Sign, fresh = false): void {
  if (el.dataset.sign === name) return;
  el.dataset.sign = name;
  el.setAttribute("class", "sign sign-" + name);
  el.firstElementChild?.setAttribute("href", "#s-" + name);
  if (fresh && name === "needs") drop(el);
}
export function drop(el: SVGSVGElement): void {
  el.classList.add("is-new");
  // Not left there: moved to another place in the list, it would drop again.
  window.setTimeout(() => el.classList.remove("is-new"), DROP_MS + 100);
}
