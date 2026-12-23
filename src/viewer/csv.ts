import { h, clear } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { createDual } from "./dual";
import { fmtSize } from "./ui";
import { detectDelimiter, extOf, parseDelimited } from "./pure";

const MAX_ROWS = 2000;

export function createCsvViewer(host: ViewerHost): Viewer {
  const ext = extOf(host.name);
  const dual = createDual({
    host,
    previewClass: "ed-csv",
    render(text, el) {
      const delim = detectDelimiter(text, ext);
      const { rows, more } = parseDelimited(text, delim, MAX_ROWS + 1);
      clear(el);
      if (!rows.length) {
        el.append(h("div", { class: "ed-loading" }, "Empty file"));
        return;
      }
      const header = rows[0];
      const data = rows.slice(1, MAX_ROWS + 1);
      const cols = rows.reduce((m, r) => Math.max(m, r.length), 0);
      const thead = h("thead", null, h("tr", null, h("th", { class: "ed-csv-n" }, "#")));
      for (let c = 0; c < cols; c++) thead.firstElementChild!.append(h("th", null, header[c] ?? ""));
      const tbody = h("tbody");
      const frag = document.createDocumentFragment();
      data.forEach((r, idx) => {
        const tr = h("tr", null, h("td", { class: "ed-csv-n" }, String(idx + 1)));
        for (let c = 0; c < cols; c++) tr.append(h("td", null, r[c] ?? ""));
        frag.append(tr);
      });
      tbody.append(frag);
      el.append(h("table", { class: "ed-csv-table" }, thead, tbody));
      const cut = more || rows.length > MAX_ROWS + 1 || rows.length - 1 > data.length;
      const info = dual.pane.info();
      let foot = data.length + " rows, " + cols + " columns";
      if (info?.truncated) {
        // Source holds the same part of the file, so it is not the way to see the rest.
        foot =
          (cut ? "Showing the first " + MAX_ROWS + " rows" : "Showing " + data.length + " rows") +
          " of the part that is loaded. The file is " + fmtSize(info.size) +
          " and only its beginning was read; the last row may be incomplete.";
      } else if (cut) foot = "Showing the first " + MAX_ROWS + " rows. Switch to Source for the whole file.";
      el.append(h("div", { class: "ed-csv-foot" }, foot));
    },
  });
  return dual;
}
