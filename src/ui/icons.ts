// The drawings of the interface: icons on a grid of 16 with a round line of 1.5, signs on one of 12.
// They take the colour of the text.
import "./icons.css";

const ICONS = {
  side: '<rect x="1.8" y="2.8" width="12.4" height="10.4" rx="2"/><path d="M6.2 2.8v10.4"/>',
  panel: '<rect x="1.8" y="2.8" width="12.4" height="10.4" rx="2"/><path d="M1.8 9.4h12.4"/>',
  settings: '<path d="M2 4.5h7M12.5 4.5H14M2 11.5h1.5M7 11.5h7"/><circle cx="10.7" cy="4.5" r="1.7"/><circle cx="5.2" cy="11.5" r="1.7"/>',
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
  find: '<circle cx="7" cy="7" r="4"/><path d="m10 10 3.5 3.5"/>',
  more: '<path d="M3.5 8h.01M8 8h.01M12.5 8h.01" stroke-width="2.4"/>',
  link: '<path d="M6.8 9.2a2.6 2.6 0 0 0 3.7 0l2-2a2.6 2.6 0 0 0-3.7-3.7l-.9.9M9.2 6.8a2.6 2.6 0 0 0-3.7 0l-2 2a2.6 2.6 0 0 0 3.7 3.7l.9-.9"/>',
  file: '<path d="M4 2h5l3 3v9H4ZM9 2v3h3"/>',
  folder: '<path d="M2 12.5v-9h4.2l1.5 1.8H14v7.2Z"/>',
  people: '<circle cx="6" cy="5.5" r="2.3"/><path d="M1.8 13c.3-2.4 2-3.8 4.2-3.8s3.9 1.4 4.2 3.8M10.6 3.4a2.2 2.2 0 0 1 0 4.2M12.2 9.6c1.2.5 1.9 1.7 2.1 3.4"/>',
};
const SIGNS = {
  needs: '<path d="M6 .9 11.1 6 6 11.1 .9 6Z" fill="currentColor" stroke-width="1.1" stroke-linejoin="round" style="stroke:var(--signal-line)"/>',
  /** it asks, and the person has put it aside */
  later: '<path d="M6 1.2 10.8 6 6 10.8 1.2 6Z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/>',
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
const made = new Map<string, SVGSVGElement>();
/** Read once and copied from then on: a list has hundreds. A shared <symbol> with <use> costs WebKit far more. */
function drawing(lines: string, size: number): SVGSVGElement {
  let el = made.get(lines);
  if (!el) {
    el = document.createElementNS(NS, "svg");
    el.setAttribute("viewBox", `0 0 ${size} ${size}`);
    el.setAttribute("aria-hidden", "true");
    el.innerHTML = lines;
    made.set(lines, el);
  }
  return el.cloneNode(true) as SVGSVGElement;
}

export function icon(name: Icon): SVGSVGElement {
  const el = drawing(ICONS[name], 16);
  el.setAttribute("class", "icon");
  return el;
}

/** As text, for the hundreds of buttons in a list: an element that never was in a script's hand weighs less. */
export const iconText = (name: Icon): string => `<svg class="icon" viewBox="0 0 16 16" aria-hidden="true">${ICONS[name]}</svg>`;

/** The sign of a state. What it means stands beside it in words, or in the title of what it is in. */
export function sign(name: Sign): HTMLElement {
  const el = document.createElement("span");
  put(el, name);
  return el;
}
/** Most sessions of the list are closed: those have only the room for a sign. */
function put(el: HTMLElement, name: Sign): void {
  el.dataset.sign = name;
  el.className = "sign sign-" + name;
  el.replaceChildren(...(SIGNS[name] ? [drawing(SIGNS[name], 12)] : []));
}

const DROP_MS = 260;
/** Another state. `fresh`: it began now and is not only read now, so one that starts to need the person drops into place. */
export function setSign(el: HTMLElement, name: Sign, fresh = false): void {
  if (el.dataset.sign === name) return;
  put(el, name);
  if (fresh && name === "needs") drop(el);
}
export function drop(el: HTMLElement): void {
  el.classList.add("is-new");
  // Not left there: moved to another place in the list, it would drop again.
  window.setTimeout(() => el.classList.remove("is-new"), DROP_MS + 100);
}
