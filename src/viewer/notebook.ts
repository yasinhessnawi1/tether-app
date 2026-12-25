import { h, clear } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { createDual } from "./dual";
import { readAtOnce, wholeText } from "./disk";
import { fmtSize, message } from "./ui";
import { cutWeb, highlightCode, installLinks, renderMarkdownInto, sanitized, type LocalImage, type RenderOpts } from "./markdown";
import { cutMarkup, parseNotebook, type Cell, type Output } from "./cells";

const MAX_BYTES = 16 * 1024 * 1024;
/** Cells drawn before the window gets a turn. */
const PAGE = 20;
const HIGHLIGHT_MAX = 50_000;
const TEXT_MAX = 20_000;
/** Elements that the HTML of all results together may make. */
const TAGS_MAX = 60_000;

function code(text: string, lang: string): HTMLElement {
  const marked = text.length <= HIGHLIGHT_MAX ? highlightCode(text, lang) : "";
  const c = h("code", { class: "hljs" }, marked ? null : text);
  if (marked) c.innerHTML = marked;
  return h("article", { class: "ed-md" }, h("pre", null, c));
}

function plain(text: string, error = false): HTMLElement {
  const rest = text.length - TEXT_MAX;
  const pre = h("pre", { class: error ? "is-error" : "" }, rest > 0 ? text.slice(0, TEXT_MAX) : text);
  return h(
    "article",
    { class: "ed-md" },
    pre,
    rest > 0 ? h("div", { class: "ed-nb-note" }, "… " + rest.toLocaleString("en") + " more characters. The file has all of them.") : null,
  );
}

/** HTML of a result: tables and text of it, never what it wants to run. `room` counts down what is drawn. */
function markup(o: Output, room: { tags: number }): HTMLElement {
  const part = cutMarkup(o.text, room.tags);
  room.tags -= part.tags;
  const note = part.cut ? h("div", { class: "ed-nb-note" }, "This output is too large to be drawn whole. The file has all of it.") : null;
  const frag = sanitized(part.html);
  cutWeb(frag);
  // Nothing here belongs to a file, so there is nothing a relative source could mean.
  frag.querySelectorAll("img").forEach((i) => {
    if (!/^\s*data:image\//i.test(i.getAttribute("src") || "")) i.remove();
  });
  frag.querySelectorAll("input").forEach((i) => i.remove());
  if ((frag.textContent || "").trim() || frag.querySelector("img,svg")) {
    return h("article", { class: "ed-md" }, h("div", { class: "ed-table-wrap" }, frag), note);
  }
  return o.plain ? plain(o.plain) : (note ?? h("div", { class: "ed-nb-note" }, "An interactive output. It is not run here."));
}

export function createNotebookViewer(host: ViewerHost): Viewer {
  const images = new Map<string, Promise<LocalImage>>();
  let turn = 0;
  const dual = createDual({
    host,
    previewClass: "ed-nb",
    maxBytes: readAtOnce(host, MAX_BYTES),
    rerenderOnTheme: true,
    onChanged: () => images.clear(),
    async render(text, el) {
      const mine = ++turn;
      const info = dual.pane.info();
      const say = (what: string): void => {
        clear(el);
        el.append(message("Could not show " + host.name, what));
      };
      if (info?.truncated && host.machine !== "local" && info.size <= MAX_BYTES) {
        clear(el);
        el.append(h("div", { class: "ed-loading" }, "Fetching " + fmtSize(info.size) + "…"));
        text = await wholeText(host, MAX_BYTES);
        if (mine !== turn) return;
      } else if (info?.truncated) {
        say("This notebook is " + fmtSize(info.size) + ". Up to " + MAX_BYTES / 1024 / 1024 + " MB is shown here; open it outside.");
        return;
      }
      const nb = parseNotebook(text);
      if ("error" in nb) {
        say(nb.error);
        return;
      }
      const room = { tags: TAGS_MAX };
      const o: RenderOpts = { machine: host.machine, path: host.path, theme: host.ctx.theme(), images };
      const markdown = (source: string): HTMLElement => {
        const box = h("div");
        renderMarkdownInto(box, source, o).catch((e) => {
          console.warn("cell", e);
          clear(box);
          box.append(plain(source));
        });
        return box;
      };
      const draw = (x: Output): HTMLElement =>
        x.kind === "image"
          ? h("img", { src: x.text, alt: x.plain || "Picture" })
          : x.kind === "html"
            ? markup(x, room)
            : x.kind === "markdown"
              ? markdown(x.text)
              : plain(x.text, x.kind === "error");
      const cell = (c: Cell): HTMLElement =>
        h(
          "div",
          { class: "ed-nb-cell" },
          h("div", { class: "ed-nb-count" }, c.kind !== "code" ? "" : c.count === null ? "[ ]" : "[" + c.count + "]"),
          h(
            "div",
            { class: "ed-nb-main" },
            c.kind === "markdown" ? markdown(c.source) : c.kind === "code" ? code(c.source, nb.lang) : plain(c.source),
            c.outputs.map((x) => h("div", { class: "ed-nb-out" }, draw(x))),
          ),
        );
      const scroll = el.scrollTop;
      clear(el);
      if (!nb.cells.length) el.append(h("div", { class: "ed-loading" }, "Empty notebook"));
      for (let i = 0; i < nb.cells.length; i += PAGE) {
        if (i) await new Promise((r) => setTimeout(r));
        if (mine !== turn) return;
        el.append(...nb.cells.slice(i, i + PAGE).map(cell));
      }
      el.scrollTop = scroll;
    },
  });
  installLinks(dual.previewEl, host);
  return dual;
}
