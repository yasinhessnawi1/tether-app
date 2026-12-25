import { h } from "../dom";
import { calm } from "./pure";

/** A button that does not take the click that was meant for what stood there a moment ago. */
export function calmButton(label: string, run: () => void, key?: string): HTMLButtonElement {
  const since = performance.now();
  return h("button", { class: "ses-btn ses-small", type: "button", "data-key": key, onClick: () => calm(since, performance.now()) && run() }, label);
}
