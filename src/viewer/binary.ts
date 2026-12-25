import { openPath, revealItemInDir } from "@tauri-apps/plugin-opener";
import { api } from "../api";
import { h } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { button, errText, fmtSize } from "./ui";
import { reloadOnChange, statOf } from "./disk";
import { opensElsewhere, whatIs } from "./pure";
import { FILE_MANAGER } from "../platform";

export function createBinaryViewer(host: ViewerHost): Viewer {
  const what = whatIs(host.name);
  const size = h("div", { class: "ed-bin-size" }, what);
  const opens = opensElsewhere(host.name);
  const actions = h("div", { class: "ed-bin-actions" });
  // From another machine it is a copy that lies here.
  const file = () => api.fsLocalPath(host.machine, host.path);
  if (opens) {
    actions.append(
      button("Open with default app", () => {
        file()
          .then((p) => openPath(p))
          .catch((e) => host.ctx.toast("Could not open: " + errText(e), "error"));
      }),
    );
  }
  if (host.machine === "local" || !opens) {
    actions.append(
      button("Show in " + FILE_MANAGER, () => {
        file()
          .then((p) => revealItemInDir(p))
          .catch((e) => host.ctx.toast("Could not reveal: " + errText(e), "error"));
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
        h("div", { class: "ed-bin-note" }, opens ? "Tether cannot show this kind of file. You can open it outside." : "Tether cannot show this kind of file, and does not open it: it could be a program."),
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
