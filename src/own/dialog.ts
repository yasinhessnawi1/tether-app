import "./own.css";
import { api } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { HERE } from "../platform";
import { errText, openModal } from "../sessions/modal";
import { mine } from ".";
import { goingButtons, stateText, type OwnAbout } from "./pure";

const POLL_MS = 4000;

/** What the person's computers can have in common, and the yes or no to it on this one. */
export function openOwnDialog(ctx: AppCtx): void {
  let timer = 0;
  let about: OwnAbout | null = null;
  let drawn = "";
  // a session must not say yes to this
  const m = openModal({ title: "Same settings on my machines", width: 560, agent: "never", onClose: () => window.clearInterval(timer) });
  const wrong = h("div", { class: "ses-hint docs-wrong" });
  const where = h("ul", null);

  const look = async (): Promise<void> => {
    try {
      about = await api.ownAbout();
      wrong.textContent = "";
    } catch (e) {
      wrong.textContent = errText(e);
    }
    if (m.isOpen()) draw();
  };

  const share = async (on: boolean, button: HTMLButtonElement): Promise<void> => {
    const first = !about?.asking.length;
    button.disabled = true;
    try {
      await api.ownShare(on);
      if (on && first) ctx.toast("Say yes on your other computers too: Same Settings… in the menu Devices.");
    } catch (e) {
      ctx.toast("This could not be saved: " + errText(e), "error");
      button.disabled = false;
    }
    await look();
  };

  /** A line of what is shared, which opens to the things themselves. */
  const some = (label: string, n: number, all: string[]): HTMLElement =>
    n && all.length
      ? h("li", null, h("details", null, h("summary", null, `${label} (${n})`), h("div", { class: "own-all" }, all.map((x) => h("div", null, x)))))
      : h("li", null, `${label} (${n})`);

  function draw(): void {
    if (!about) return void m.body.replaceChildren(wrong);
    const { on, machines, counts, held } = about;
    const { names, buttons } = mine();
    const can = machines.some((x) => x.state !== "server" && x.state !== "oneWay");
    where.replaceChildren(...machines.map((x) => h("li", null, h("b", null, x.name), ": " + stateText(x, on, Date.now()))));
    const now = JSON.stringify([on, can, counts, held, buttons, [...names.values()]]);
    if (now === drawn) return; // what is opened to read stays open
    drawn = now;
    const go = h("button", { class: "ses-btn" + (on ? "" : " ses-primary"), type: "button" }, on ? "Stop sharing" : "Share these settings");
    go.disabled = !on && !can;
    go.addEventListener("click", () => void share(!on, go));
    m.body.replaceChildren(
      h(
        "div",
        { class: "own" },
        h("div", null, "What you change in Tether on one of your computers is then the same on the others. For each single thing the newest change counts."),
        h("h4", null, on ? "Shared" : "Would be shared"),
        h(
          "ul",
          null,
          some("Names you gave to sessions", counts.name, [...names.values()].sort((a, b) => a.localeCompare(b))),
          h("li", null, `What you archived or kept, with the session's account folder (${counts.mark}), and when inactive sessions are archived`),
          some("Project buttons: name, address, and the project's folder and GitHub page", counts.button, goingButtons(buttons, held).map((b) => b.name + "  " + b.url)),
          h("li", null, "Light or dark"),
        ),
        h("h4", null, "Stays on each computer"),
        h("div", { class: "ses-hint" }, "Sign-ins, accounts and how they are put together, Telegram, dev server commands, the rooms and news of the agents, the persona, the app buttons, the layout of the window, and the archive and buttons of ssh machines. A button whose address seems to hold a key stays too; if it was shared before, it goes away on the others."),
        held.length ? h("div", { class: "ses-hint" }, "Stays for that reason: " + buttons.filter((b) => held.includes(b.id)).map((b) => b.name).join(", ")) : null,
        h("h4", null, "Your machines"),
        where,
        h("div", { class: "ses-hint" }, "What is shared goes on from one computer to the next: also to one that is paired only with another of yours, once you say yes there."),
        can ? null : h("div", null, "None of your computers can take part yet. Pair one under Devices, and let each control the other."),
        h(
          "div",
          { class: "ses-hint" },
          on
            ? "If you stop, every computer keeps what it has."
            : "Nothing is shared until you say yes here. Say yes once on each computer; one that you pair later joins in the same way. What was set before Tether had this has no time of its own: where two computers differ in that, also in light or dark and in the archive, the one counts on which you say yes first.",
        ),
        wrong,
        h("div", { class: "docs-form-end" }, on ? h("span", { class: "own-on" }, "Shared on " + HERE) : null, go),
      ),
    );
  }

  m.footer.style.display = "none";
  m.body.replaceChildren(h("div", { class: "ses-hint" }, "Looking…"));
  void look();
  timer = window.setInterval(() => void look(), POLL_MS);
}
