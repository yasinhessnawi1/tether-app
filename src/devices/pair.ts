import "./devices.css";
import { api, type Machine } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { errText, openModal } from "../sessions/modal";
import { openAccountsDialog } from "./accounts";
import { openCheckDialog } from "./check";
import { agree, codeReady } from "./pure";
import { Here, HERE } from "../platform";

/** Pair with another machine: type the code it shows, or show one here. */
export function openPairDialog(ctx: AppCtx, done: (machines: Machine[] | null) => void): void {
  let found = false;
  let showing = 0;
  const modal = openModal({
    agent: "never",
    title: "Add a machine",
    width: 440,
    onClose: () => {
      if (found) void api.peerAnswer(false, false).catch(() => {});
      void api.peerWithdraw().catch(() => {});
    },
  });
  const status = h("div", { class: "ses-hint", role: "status" });
  /** The error names the step that failed. The check looks at everything around it. */
  const fail = (e: unknown) => {
    const check = h("button", { class: "dev-link", type: "button" }, "Check the connections");
    check.addEventListener("click", () => {
      modal.close();
      openCheckDialog(ctx);
    });
    status.replaceChildren(h("div", { class: "dev-error" }, errText(e)), check);
  };

  function start(): void {
    const code = h("input", { class: "ses-input ses-mono", type: "text", placeholder: "XXXX-XXXX-XXXX" });
    for (const a of ["autocomplete", "autocorrect", "autocapitalize"]) code.setAttribute(a, "off");
    code.spellcheck = false;
    code.setAttribute("aria-label", "Code from the other machine");
    const next = h("button", { class: "ses-btn ses-primary", type: "submit" }, "Connect");
    const form = h("form", { class: "ses-inline" }, code, next);
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!codeReady(code.value)) {
        status.textContent = "The code has 12 letters and digits.";
        return code.focus();
      }
      next.disabled = true;
      status.textContent = "Looking for the machine…";
      try {
        const m = await api.peerFind(code.value);
        if (!modal.isOpen()) return void api.peerAnswer(false, false).catch(() => {});
        found = true;
        confirm(m.name, m.server, m.known);
      } catch (err) {
        fail(err);
        next.disabled = false;
      }
    });
    const show = h("button", { class: "ses-btn", type: "button" }, "Show a code here instead");
    show.addEventListener("click", () => void showCode());
    status.textContent = "";
    modal.body.replaceChildren(
      h("p", null, "On the other machine open Tether and choose Devices, Add a machine, Show a code. Without a window, run ", h("code", null, "tether pair"), " there. Then type its code here."),
      form,
      status,
    );
    modal.footer.replaceChildren(show);
    code.focus();
  }

  /** `known`: paired already, and whether it controls this machine. */
  function confirm(name: string, server: boolean, known: boolean | null): void {
    const both = h("input", { type: "checkbox" });
    both.checked = known ?? !server;
    const yes = h("button", { class: "ses-btn ses-primary", type: "button" }, "Add " + name);
    const no = h("button", { class: "ses-btn", type: "button" }, "Cancel");
    no.addEventListener("click", () => modal.close());
    yes.addEventListener("click", async () => {
      yes.disabled = true;
      found = false;
      try {
        const got = await agree(name, known !== null, { list: api.listMachines, answer: () => api.peerAnswer(true, both.checked), remove: api.peerRemove, open: () => modal.isOpen() });
        if ("takenBack" in got) {
          done(null);
          if (got.takenBack) ctx.toast(name + " is not added.");
          else ctx.toast([`${name} is paired: Cancel came too late.`, got.why, "Remove it under Devices if you do not want that."].filter(Boolean).join(" "), "error");
          return;
        }
        modal.close();
        ctx.toast(name + " is added.");
        done(got.all);
        if (got.added) openAccountsDialog(ctx, got.added);
      } catch (e) {
        if (!modal.isOpen()) return;
        start();
        fail(e);
      }
    });
    status.textContent = [
      known !== null ? `${name} is paired already. This replaces what was agreed before.` : "",
      server ? "Leave this off for a server, above all one that others can use." : "",
    ].join(" ").trim();
    modal.body.replaceChildren(
      h("p", null, `Found ${name}. ${Here} will be able to open terminals, read and change files and run Claude there.`),
      h("label", { class: "ses-inline" }, both, h("span", null, `Let ${name} do the same on ${HERE}`)),
      status,
    );
    modal.footer.replaceChildren(no, yes);
    yes.focus();
  }

  async function showCode(): Promise<void> {
    const back = h("button", { class: "ses-btn", type: "button" }, "Back");
    back.addEventListener("click", () => {
      showing++;
      void api.peerWithdraw().catch(() => {});
      start();
    });
    const mine = ++showing;
    const current = () => modal.isOpen() && mine === showing;
    modal.footer.replaceChildren(back);
    modal.body.replaceChildren(status);
    status.textContent = "Getting a code…";
    try {
      const code = await api.peerNewCode();
      // Closed meanwhile: nobody sees this code, so it must not work.
      if (!current()) return modal.isOpen() ? undefined : void api.peerWithdraw().catch(() => {});
      status.textContent = "Waiting for the other machine. The code works once, for 10 minutes, and only while it is shown.";
      modal.body.replaceChildren(
        h("p", null, "Type this code in Tether on the other machine. Whoever types it gets full control of " + HERE + ": terminals, files and Claude."),
        h("div", { class: "dev-code", "data-private": "" }, code),
        status,
      );
      const name = await api.peerWait();
      ctx.toast(name + " is paired with " + HERE + ".");
      done(null);
      if (modal.isOpen()) modal.close();
    } catch (e) {
      if (!current()) return;
      // A code that no longer works is not left on screen.
      const next = h("button", { class: "ses-btn ses-primary", type: "button" }, "Show a new code");
      next.addEventListener("click", () => void showCode());
      modal.body.replaceChildren(status);
      modal.footer.replaceChildren(back, next);
      fail(e);
    }
  }

  start();
}
