import type { PersonaChanged } from "../api";
import { h } from "../dom";
import { calmButton } from "./button";
import { changedWords, FORGOTTEN } from "./pure";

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
    all.map((c) => {
      const words = changedWords(c);
      if (c.file === FORGOTTEN)
        return h("section", { class: "psn-changed", "aria-label": c.file }, h("h3", null, "What you had forgotten"), h("p", null, words.what), h("div", { class: "psn-foot" }, calmButton("Go on without the list", () => act(c, true))));
      return h(
        "section",
        { class: "psn-changed", "aria-label": c.file },
        h("h3", null, `${c.file} was changed outside of this tab`),
        h("p", { class: "psn-dim" }, words.what),
        h("div", { class: "psn-texts" }, text("What counts now", c.was, words.none), text(words.is, c.is, "It is gone, or it cannot be shown here.")),
        h("div", { class: "psn-foot" }, calmButton(words.back, () => act(c, false)), c.is !== null && calmButton("Use the changed text", () => act(c, true))),
      );
    }),
  );
}
