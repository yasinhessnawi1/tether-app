import { h, clear } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { createDual } from "./dual";
import { fmtSize } from "./ui";
import { detectDelimiter, extOf, parseDelimited, tableShape } from "./pure";

/** No table shows more rows than this, whatever its width. */
const MAX_ROWS = tableShape(1).rows;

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
      const allCols = rows.reduce((m, r) => Math.max(m, r.length), 0);
      const { cols, rows: maxRows } = tableShape(allCols);
      const data = rows.slice(1, maxRows + 1);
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
      const cut = more || rows.length - 1 > data.length;
      const info = dual.pane.info();
      const wide = allCols > cols ? " Only " + cols + " of " + allCols + " columns are shown." : "";
      let foot = data.length + " rows, " + allCols + " columns" + (wide ? "." : "");
      if (info?.truncated) {
        // Source holds the same part of the file, so it is not the way to see the rest.
        foot =
          (cut ? "Showing the first " + data.length + " rows" : "Showing " + data.length + " rows") +
          " of the part that is loaded. The file is " + fmtSize(info.size) +
          " and only its beginning was read; the last row may be incomplete.";
      } else if (cut) foot = "Showing the first " + data.length + " rows. Switch to Source for the whole file.";
      el.append(h("div", { class: "ed-csv-foot" }, foot + wide));
    },
  });
  return dual;
}
