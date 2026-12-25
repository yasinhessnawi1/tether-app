import type { PersonaChanged } from "../api";
import { h } from "../dom";
import { calmButton } from "./button";

const WHAT: Record<string, string> = { "bounds.json": "Its settings and the projects it may see", "varde.json": "Its character" };

/**
 * Files that somebody changed. Every session can write into them, so what the person agreed to stays in
 * force until they have seen both texts and clicked.
 */
export function acceptView(all: PersonaChanged[], act: (c: PersonaChanged, take: boolean) => void): HTMLElement | null {
  if (!all.length) return null;
  const text = (title: string, t: string | null, none: string) => h("div", { class: "psn-text" }, h("h5", null, title), t === null ? h("p", { class: "psn-dim" }, none) : h("pre", { tabIndex: 0, "aria-label": title }, t));
  return h(
    "div",
    { class: "psn-page" },
    all.map((c) =>
      h(
        "section",
        { class: "psn-changed", "aria-label": c.file },
        h("h3", null, `${c.file} was changed outside of this tab`),
        h("p", { class: "psn-dim" }, `${WHAT[c.file] ?? "A file of it"}. What you agreed to last stays in force until you decide.`),
        h("div", { class: "psn-texts" }, text("What counts now", c.was, "Nothing yet."), text("What stands in the file", c.is, "It is gone, or it cannot be shown here.")),
        h("div", { class: "psn-foot" }, calmButton(c.was === null ? "Take the file away" : "Put back what counts", () => act(c, false)), c.is !== null && calmButton("Use the changed text", () => act(c, true))),
      ),
    ),
  );
}
