import "./apps.css";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { AppCtx } from "../ctx";
import { openForm } from "../docs/form";
import { h } from "../dom";
import { errText } from "../sessions/modal";
import { icon } from "../ui/icons";
import type { MenuLine } from "../ui/menu";
import { lineOf, type Entry } from "../ui/fit";
import { APPS, APP_IDS, entryName, entrySite, parseApps, sameEntry, type AppEntry } from "./pure";

export const LS_APPS = "tether.apps";

/** The person's apps, the same at every project: real pages in tabs, or in the browser. The links of the project in front stand in the line above, see docs/bar.ts. */
export function mountApps(ctx: AppCtx): { el: HTMLElement; all(): Entry[]; more(): MenuLine[] } {
  const list = () => parseApps(localStorage.getItem(LS_APPS));
  const save = (next: AppEntry[]) => {
    localStorage.setItem(LS_APPS, JSON.stringify(next));
    draw();
    ctx.emit("choices-moved", undefined);
  };
  const browser = (url: string) => void openUrl(url).catch((e) => ctx.toast("Could not open the browser: " + errText(e), "error"));

  const open = (e: AppEntry) => {
    const site = entrySite(e);
    const { url } = APPS[e.app];
    if (site) ctx.emit("page-open", { configDir: "", name: entryName(e), url, site });
    else browser(url);
  };

  const another = (e: AppEntry) =>
    openForm({
      title: "Another " + APPS[e.app].name + " account",
      fields: [{ label: "Name", value: "", placeholder: "School", max: 30 }],
      hint: "It gets a button and a sign-in of its own. Outlook and Teams with the same name share it.",
      ok: "Add",
      submit: ([account]) => {
        const one = { app: e.app, account };
        if (!account) return "Give the account a name.";
        if (list().some((x) => sameEntry(x, one))) return "That name is there already.";
        save([...list(), one]);
        return null;
      },
    });

  const more = (): MenuLine[] =>
    APP_IDS.map((app) => ({ app, account: "" }))
      .filter((e) => !list().some((x) => sameEntry(x, e)))
      .map((e) => ({ label: "Add " + entryName(e), action: () => save([...list(), e]) }));
  const line = lineOf("apps-row", "More apps", more);
  const entry = (e: AppEntry): Entry => {
    const tab = entrySite(e) !== null;
    return {
      el: h("button", { class: "ses-btn ses-small", type: "button", title: entryName(e) + (tab ? "" : " (opens in your browser)") }, entryName(e), !tab && icon("out")),
      label: entryName(e) + (tab ? "" : " (in your browser)"),
      open: () => open(e),
      menu: () => [
        ...(tab
          ? [
              { label: "Open in browser", action: () => browser(APPS[e.app].url) },
              { label: "Add another account...", action: () => another(e) },
            ]
          : []),
        { label: "Remove button", action: () => save(list().filter((x) => !sameEntry(x, e))) },
      ],
    };
  };
  const draw = () => line.set(null, list().map(entry));
  draw();
  return { el: line.el, all: () => list().map(entry), more };
}
