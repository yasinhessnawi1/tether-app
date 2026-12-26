import "./apps.css";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { AppCtx } from "../ctx";
import { openForm } from "../docs/form";
import { h } from "../dom";
import { errText } from "../sessions/modal";
import { icon } from "../ui/icons";
import { openMenu } from "../ui/menu";
import { APPS, APP_IDS, entryName, entrySite, parseApps, sameEntry, type AppEntry } from "./pure";

export const LS_APPS = "tether.apps";

/** The row of apps at the foot of the sidebar: real pages in tabs, or in the browser. */
export function mountApps(ctx: AppCtx): HTMLElement {
  const el = h("div", { class: "apps-row" });
  const list = () => parseApps(localStorage.getItem(LS_APPS));
  const save = (next: AppEntry[]) => {
    localStorage.setItem(LS_APPS, JSON.stringify(next));
    draw();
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

  const draw = () => {
    const now = list();
    const add = h("button", { class: "ses-btn ses-small", type: "button", title: "Add an app", "aria-label": "Add an app" }, icon("plus"));
    add.addEventListener("click", () => {
      const r = add.getBoundingClientRect();
      const left = APP_IDS.map((app) => ({ app, account: "" })).filter((e) => !now.some((x) => sameEntry(x, e)));
      openMenu(r.left, r.top - 8, left.map((e) => ({ label: entryName(e), action: () => save([...list(), e]) })));
    });
    el.replaceChildren(
      ...now.map((e) => {
        const tab = entrySite(e) !== null;
        const b = h("button", { class: "ses-btn ses-small", type: "button", title: entryName(e) + (tab ? "" : " (opens in your browser)") }, entryName(e), !tab && icon("out"));
        b.addEventListener("click", () => open(e));
        b.addEventListener("contextmenu", (ev) => {
          ev.preventDefault();
          openMenu(ev.clientX, ev.clientY, [
            ...(tab
              ? [
                  { label: "Open in browser", action: () => browser(APPS[e.app].url) },
                  { label: "Add another account...", action: () => another(e) },
                ]
              : []),
            { label: "Remove button", action: () => save(list().filter((x) => !sameEntry(x, e))) },
          ]);
        });
        return b;
      }),
      ...(APP_IDS.some((app) => !now.some((x) => x.app === app && !x.account)) ? [add] : []),
    );
  };
  draw();
  return el;
}
