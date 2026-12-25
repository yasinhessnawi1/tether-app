import "./devices.css";
import { api, type CheckLine } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { errText, openModal } from "../sessions/modal";
import { checkSum, checkText } from "./pure";

/** What works between this machine and the others, and what does not: `tether check` in the window. */
export function openCheckDialog(ctx: AppCtx): void {
  const modal = openModal({ title: "Check the connections", width: 560 });
  const status = h("div", { class: "ses-hint", role: "status" });
  const list = h("div", { class: "dev-check" });
  const button = (text: string, on: () => void, cls = "") => {
    const b = h("button", { class: "ses-btn" + cls, type: "button" }, text);
    b.addEventListener("click", on);
    return b;
  };
  let lines: CheckLine[] = [];
  const copy = button("Copy", () => void api.clipboardWrite(checkText(lines)).then(
    () => (status.textContent = "Copied. There are no keys, codes or addresses in it, but the names of your machines are."),
    (e: unknown) => ctx.toast("Could not copy: " + errText(e), "error"),
  ));
  const again = button("Check again", () => void run());
  const close = button("Close", () => modal.close(), " ses-primary");

  const row = (l: CheckLine): HTMLElement =>
    h(
      "div",
      { class: "dev-step" },
      h("span", { class: "dev-mark" + (l.ok === false ? " dev-error" : "") }, l.ok === null ? "–" : l.ok ? "OK" : "No"),
      h("div", null, h("div", null, l.text), l.help ? h("div", { class: "ses-hint" }, l.help) : null),
    );

  async function run(): Promise<void> {
    copy.disabled = again.disabled = true;
    list.replaceChildren();
    status.textContent = "Checking. This can take a minute.";
    try {
      lines = await api.peerCheck();
      list.replaceChildren(...lines.map(row));
      status.textContent = checkSum(lines);
      copy.disabled = false;
    } catch (e) {
      status.textContent = errText(e);
    }
    again.disabled = false;
  }

  modal.body.replaceChildren(list, status);
  modal.footer.replaceChildren(copy, again, close);
  close.focus();
  void run();
}
