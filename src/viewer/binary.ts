import { openPath, revealItemInDir } from "@tauri-apps/plugin-opener";
import { api } from "../api";
import { h } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { button, errText, fmtSize } from "./ui";
import { reloadOnChange, statOf } from "./disk";
import { whatIs } from "./pure";
import { FILE_MANAGER } from "../platform";

export function createBinaryViewer(host: ViewerHost): Viewer {
  const what = whatIs(host.name);
  const size = h("div", { class: "ed-bin-size" }, what);
  const actions = h(
    "div",
    { class: "ed-bin-actions" },
    button("Open with default app", () => {
      api
        .fsLocalPath(host.machine, host.path)
        .then((p) => openPath(p))
        .catch((e) => host.ctx.toast("Could not open: " + errText(e), "error"));
    }),
  );
  if (host.machine === "local") {
    actions.append(
      button("Show in " + FILE_MANAGER, () => {
        revealItemInDir(host.path).catch((e) => host.ctx.toast("Could not reveal: " + errText(e), "error"));
      }),
    );
  }
  host.body.append(
    h(
      "div",
      { class: "ed-preview ed-bin" },
      h(
        "div",
        { class: "ed-bin-card" },
        h("div", { class: "ed-bin-name" }, host.name),
        size,
        h("div", { class: "ed-bin-path" }, host.path),
        h("div", { class: "ed-bin-note" }, "Tether cannot show this kind of file. You can open it outside."),
        actions,
      ),
    ),
  );
  const shown = statOf(host);
  void shown.then((st) => {
    if (st?.exists) size.textContent = what + ", " + fmtSize(st.size);
  });
  // The file may be text the next time (or a real PDF): look again when the tab is opened again.
  return { dispose() {}, refresh: reloadOnChange(host, shown) };
}
