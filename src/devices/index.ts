import "./devices.css";
import { api, type About, type Machine, type SessionInfo } from "../api";
import type { AppCtx } from "../ctx";
import { h, shortPath } from "../dom";
import { errText } from "../sessions/modal";
import { setSign, sign } from "../ui/icons";
import { openAccountsDialog } from "./accounts";
import { openCheckDialog } from "./check";
import { mindButton } from "../mind";
import { roomButton } from "../room";
import { openOwnDialog } from "../own/dialog";
import { askingText } from "../own/pure";
import { openPhoneDialog } from "./phone";
import { IS_MAC } from "../platform";
import { describe, osName, recentFolders, type Running } from "./pure";

export interface DevicesData {
  machines(): Machine[];
  sessions(machine: string): SessionInfo[];
  newSession(machine: string, folder: string | undefined): void;
  addMachine(): void;
}

export interface DevicesPane {
  el: HTMLElement;
  enter(): void;
  leave(): void;
  /** The list of machines may have changed. */
  update(): void;
}

interface Card {
  machine: Machine;
  el: HTMLElement;
  mark: SVGSVGElement;
  info: HTMLElement;
  folder: HTMLSelectElement;
  list: HTMLElement;
  about: About | null;
  busy: boolean;
  sig: string;
}

const POLL_MS = 4000;

/** Every machine with what runs on it under Tether, and the ways to start something there. */
export function mountDevicesPane(ctx: AppCtx, data: DevicesData): DevicesPane {
  const cards = new Map<string, Card>();
  const holder = h("div", null);
  const add = h("button", { class: "ses-btn", type: "button" }, "Add a machine…");
  add.addEventListener("click", () => data.addMachine());
  const check = h("button", { class: "ses-btn", type: "button", title: "What works between this computer and the others, and what does not" }, "Check the connections…");
  check.addEventListener("click", () => openCheckDialog(ctx));
  const phone = h("button", { class: "ses-btn", type: "button", title: "Claude's questions in Telegram, when you are away" }, "Your phone…");
  phone.addEventListener("click", () => void openPhoneDialog(ctx));
  const same = h("button", { class: "ses-btn", type: "button", title: "Names, archive, project buttons and theme, the same on your computers" }, "Same settings…");
  same.addEventListener("click", () => openOwnDialog(ctx));
  const join = h("button", { class: "ses-btn ses-small", type: "button" }, "Join…");
  join.addEventListener("click", () => openOwnDialog(ctx));
  const not = h("button", { class: "ses-btn ses-small", type: "button", title: "It is not offered again. Same settings… below stays." }, "Not here");
  not.addEventListener("click", () => void api.ownShare(false).then(lookForOffer, (e: unknown) => ctx.toast("This could not be saved: " + errText(e), "error")));
  const who = h("span", null);
  const offer = h("div", { class: "own-offer" }, who, join, not);
  offer.style.display = "none";
  const el = h("div", { class: "dev-root" }, holder, offer, h("div", { class: "dev-add" }, add, check, same, IS_MAC ? phone : null, IS_MAC ? roomButton(ctx) : null, mindButton(ctx)));
  let timer: number | null = null;

  function build(m: Machine): Card {
    const mark = sign("closed");
    const info = h("span", { class: "dev-info" });
    const folder = h("select", { class: "ses-select", title: "Where a new terminal or command starts" });
    folder.setAttribute("aria-label", "Folder on " + m.label);
    const term = h("button", { class: "ses-btn ses-small", type: "button", title: "New terminal in this folder" }, "+ Terminal");
    term.addEventListener("click", () => ctx.openShell(m.id, folder.value || "~"));
    const claude = h("button", { class: "ses-btn ses-small", type: "button", title: "New Claude session on this machine" }, "+ Claude");
    claude.addEventListener("click", () => data.newSession(m.id, folder.value && folder.value !== "~" ? folder.value : undefined));
    const cmd = h("input", { class: "ses-input ses-mono", type: "text", placeholder: "Run a command" });
    for (const a of ["autocomplete", "autocorrect", "autocapitalize"]) cmd.setAttribute(a, "off");
    cmd.spellcheck = false;
    cmd.setAttribute("aria-label", "Command to run on " + m.label);
    const runBtn = h("button", { class: "ses-btn ses-small", type: "submit" }, "Run");
    const form = h("form", { class: "dev-row" }, cmd, runBtn);
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      const text = cmd.value.trim();
      if (!text) return cmd.focus();
      cmd.value = "";
      ctx.openShell(m.id, folder.value || "~", text);
    });
    const list = h("div", { class: "dev-list" });
    const accounts = h("button", { class: "dev-link", type: "button", title: "Sign in your Claude accounts on this machine" }, "Accounts");
    accounts.addEventListener("click", () => openAccountsDialog(ctx, m));
    const box = h(
      "section",
      { class: "dev-card" },
      h("div", { class: "dev-head" }, mark, h("span", { class: "dev-name" }, m.label || m.id), m.kind === "peer" ? accounts : null, info),
      h("div", { class: "dev-row" }, folder, term, claude),
      form,
      list,
    );
    box.setAttribute("data-machine", m.id);
    return { machine: m, el: box, mark, info, folder, list, about: null, busy: false, sig: "" };
  }

  function fillFolders(c: Card): void {
    const dirs = recentFolders(data.sessions(c.machine.id));
    const sig = dirs.join("\n");
    if (c.folder.dataset.sig === sig || document.activeElement === c.folder) return;
    const had = c.folder.value;
    c.folder.dataset.sig = sig;
    c.folder.replaceChildren(
      ...["~", ...dirs].map((d) => {
        const o = h("option", null, d === "~" ? "Home folder" : shortPath(d, null));
        o.value = d;
        return o;
      }),
    );
    if (dirs.includes(had)) c.folder.value = had;
  }

  function row(c: Card, r: Running): HTMLElement {
    const open = h(
      "button",
      { class: "dev-open", type: "button", title: r.note ? "Show it here" : "This Tether cannot show it" },
      h("span", { class: "dev-title" }, r.title),
      h("span", { class: "dev-sub" }, r.sub),
    );
    open.disabled = !r.note;
    open.addEventListener("click", () => void ctx.showTerminal(c.machine.id, r.info));
    const kill = h("button", { class: "ses-btn ses-small ses-danger", type: "button" }, "End");
    kill.setAttribute("aria-label", "End " + r.title);
    kill.addEventListener("click", () => void end(c, r));
    return h("div", { class: "dev-item" }, open, kill);
  }

  async function end(c: Card, r: Running): Promise<void> {
    const name = c.machine.label || c.machine.id;
    const claude = r.note?.pane === "claude" ? "\n\nThe Claude session can be resumed later." : "";
    const ok = await ctx.confirm(`End "${r.title}" on ${name}? Everything running in it stops.${claude}`, {
      title: "End terminal", okLabel: "End", cancelLabel: "Cancel", kind: "warning",
    });
    if (!ok) return;
    try {
      await api.ptyKillOn(c.machine.id, r.info.id);
    } catch (e) {
      ctx.toast("Could not end it: " + errText(e), "error");
    }
    void load(c);
  }

  async function load(c: Card): Promise<void> {
    if (c.busy) return;
    c.busy = true;
    let error = "";
    let running: Running[] = [];
    try {
      const [all, about] = await Promise.all([api.ptyRunning(c.machine.id), api.machineAbout(c.machine.id)]);
      running = describe(all);
      c.about = about;
    } catch (e) {
      error = errText(e);
    }
    c.busy = false;
    const a = c.about;
    setSign(c.mark, error ? "closed" : "ready");
    c.info.textContent = error
      ? "not reachable"
      : [a ? osName(a.os) : "", a ? "Tether " + a.version : "", a?.direct === true ? "direct" : a?.direct === false ? "through a relay" : ""].filter(Boolean).join(" · ");
    c.info.title = a?.direct === false ? "Encrypted end to end, but slower than a direct connection" : "";
    const windows = a?.os === "windows";
    const sig = error || JSON.stringify([windows, running.map((r) => [r.info.id, r.title, r.sub])]);
    if (sig === c.sig) return; // a row is not replaced under the pointer
    c.sig = sig;
    c.list.replaceChildren(
      ...(error
        ? [h("div", { class: "dev-note dev-error" }, error)]
        : running.length
          ? running.map((r) => row(c, r))
          : [h("div", { class: "dev-note" }, "No terminals running.")]),
      ...(windows && !error ? [h("div", { class: "dev-note" }, "What stops a session there is asked only in its own tab, not among your questions here.")] : []),
    );
  }

  function update(): void {
    // Over ssh nothing of Tether runs there, so there is nothing to list or end.
    const ms = data.machines().filter((m) => m.kind !== "ssh");
    for (const [id, c] of cards) {
      const m = ms.find((x) => x.id === id);
      if (m && m.label === c.machine.label) continue;
      c.el.remove();
      cards.delete(id);
    }
    for (const m of ms) {
      let c = cards.get(m.id);
      if (!c) {
        cards.set(m.id, (c = build(m)));
        holder.appendChild(c.el);
        if (timer !== null) void load(c);
      }
      fillFolders(c);
    }
  }

  /** Another computer shares its settings: said here until the person says no, never done here by itself. */
  async function lookForOffer(): Promise<void> {
    const asking = await api.ownAbout().then((a) => (a.declined ? [] : a.asking), () => []);
    offer.style.display = asking.length ? "" : "none";
    if (asking.length) who.textContent = askingText(asking);
  }

  const poll = () => {
    if (document.visibilityState !== "visible" || !document.hasFocus()) return;
    void lookForOffer();
    for (const c of cards.values()) void load(c);
  };

  return {
    el,
    enter() {
      update();
      void lookForOffer();
      for (const c of cards.values()) void load(c);
      if (timer === null) timer = window.setInterval(poll, POLL_MS);
    },
    leave() {
      if (timer !== null) window.clearInterval(timer);
      timer = null;
    },
    update,
  };
}
