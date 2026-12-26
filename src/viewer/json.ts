import { h, clear } from "../dom";
import { icon } from "../ui/icons";
import type { Viewer, ViewerHost } from "./types";
import { createDual } from "./dual";
import { readAtOnce, wholeText } from "./disk";
import { fmtSize, message } from "./ui";
import { extOf } from "./pure";
import { Exact, countOf, entries, isBranch, parseTree, summary } from "./tree";

const MAX_BYTES = 16 * 1024 * 1024;
/** Entries made at a time, so that a list of a million is as quick as one of ten. */
const PAGE = 100;
const LONG_TEXT = 500;

const kindClass = (v: unknown): string =>
  isBranch(v) ? "ed-json-faint" : typeof v === "string" ? "ed-json-string" : typeof v === "number" || v instanceof Exact ? "ed-json-number" : "ed-json-other";

/** One entry. What is below it is made when it is opened for the first time. */
function row(key: string | null, inList: boolean, v: unknown, depth: number, open = false): Node {
  const label = key === null ? null : h("span", { class: inList ? "ed-json-faint" : "ed-json-key" }, key, ": ");
  const text = summary(v);
  const value = h("span", { class: kindClass(v) }, text.length > LONG_TEXT ? text.slice(0, LONG_TEXT) + "…" : text);
  const style = (el: HTMLElement): HTMLElement => {
    el.style.setProperty("--depth", String(depth));
    return el;
  };
  if (!isBranch(v)) {
    const line = style(h("div", { class: "ed-json-row" }, label, value));
    if (text.length > LONG_TEXT) {
      const all = h("a", { class: "ed-json-more", href: "#", title: text.length.toLocaleString("en") + " characters" }, " Show all");
      all.addEventListener("click", (ev) => {
        ev.preventDefault();
        value.textContent = text;
        all.remove();
      });
      line.append(all);
    }
    return line;
  }
  const head = style(h("button", { class: "ed-json-row", type: "button" }, label, value)) as HTMLButtonElement;
  if (!countOf(v)) {
    head.disabled = true;
    return head;
  }
  head.prepend(icon("closed"));
  const below = h("div");
  const toggle = (on: boolean): void => {
    head.setAttribute("aria-expanded", String(on));
    below.style.display = on ? "" : "none";
    if (on && !below.firstChild) more(below, v, 0, depth + 1);
  };
  head.addEventListener("click", () => toggle(head.getAttribute("aria-expanded") !== "true"));
  toggle(open);
  return h("div", null, head, below);
}

function more(into: HTMLElement, v: object, from: number, depth: number): void {
  const all = countOf(v);
  const part = entries(v, from, PAGE);
  into.append(...part.map(([k, x]) => row(k, Array.isArray(v), x, depth)));
  const next = from + part.length;
  if (next >= all) return;
  const label = "Show " + Math.min(PAGE, all - next) + " more of " + (all - next).toLocaleString("en");
  const btn = h("button", { class: "ed-json-row ed-json-more", type: "button" }, label);
  btn.style.setProperty("--depth", String(depth));
  btn.addEventListener("click", () => {
    btn.remove();
    more(into, v, next, depth);
  });
  into.append(btn);
}

/** JSON opens as text, as it always has; Preview is the tree. */
export function createJsonViewer(host: ViewerHost): Viewer {
  const ext = extOf(host.name);
  const lines = ext === "jsonl" || ext === "ndjson";
  let turn = 0;
  const dual = createDual({
    host,
    previewClass: "ed-json",
    first: "Source",
    // Of a file with one entry per line a part is as good as the whole.
    maxBytes: lines ? undefined : readAtOnce(host, MAX_BYTES),
    async render(text, el) {
      const mine = ++turn;
      const info = dual.pane.info();
      clear(el);
      if (info?.truncated && !lines) {
        if (host.machine === "local" || info.size > MAX_BYTES) {
          el.append(message("No tree for this file", "This file is " + fmtSize(info.size) + " and only its beginning was read, so there is no tree."));
          return;
        }
        el.append(h("div", { class: "ed-loading" }, "Fetching " + fmtSize(info.size) + "…"));
        text = await wholeText(host, MAX_BYTES);
        if (mine !== turn) return;
        clear(el);
      }
      if (!text.trim()) {
        el.append(h("div", { class: "ed-loading" }, "Empty file"));
        return;
      }
      const got = parseTree(text, ext, lines && !!info?.truncated);
      if ("error" in got) {
        el.append(message("This is not plain JSON", got.error + ". Source shows the file."));
        return;
      }
      el.append(row(null, false, got.value, 0, true));
      if (info?.truncated && lines) {
        el.append(h("div", { class: "ed-csv-foot" }, "The file is " + fmtSize(info.size) + " and only its beginning was read."));
      }
    },
  });
  return dual;
}
