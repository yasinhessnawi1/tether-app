import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, type PhoneAbout } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { errText, openModal } from "../sessions/modal";

const WHAT: [boolean, string, string][] = [
  [true, "What Claude asks, with buttons to answer", "Commands, questions and answers that end with one then pass through Telegram, which can read what bots send."],
  [false, "Only that Claude waits", "Nothing about your work leaves this computer. You answer at the computer."],
];

/** Claude's questions on the person's phone, through a Telegram bot of their own. */
export async function openPhoneDialog(ctx: AppCtx): Promise<void> {
  let about: PhoneAbout;
  try {
    about = await api.telegramAbout();
  } catch (e) {
    return ctx.toast(errText(e), "error");
  }
  let stop: (() => void) | null = null;
  const m = openModal({ title: "Claude on your phone", width: 560, agent: "never", onClose: () => stop?.() });
  m.footer.style.display = "none";
  const wrong = h("div", { class: "ses-hint docs-wrong" });

  const attempt = async (what: () => Promise<PhoneAbout>): Promise<void> => {
    wrong.textContent = "";
    try {
      about = await what();
      draw();
    } catch (e) {
      // back to what holds: a choice that was not saved must not look chosen
      if (about.bot) draw();
      wrong.textContent = errText(e);
    }
  };

  /** Neither is chosen beforehand: it decides what leaves the computer. */
  const choice = (now: boolean | null, on: (whole: boolean) => void): HTMLElement =>
    h("div", { class: "phone-what", role: "radiogroup", "aria-label": "What a message says" }, WHAT.map(([whole, title, hint]) => {
      const r = h("input", { type: "radio", name: "phone-what" });
      r.checked = now === whole;
      r.addEventListener("change", () => on(whole));
      return h("label", null, r, h("span", null, title, h("span", { class: "ses-hint" }, hint)));
    }));

  function setUp(): HTMLElement {
    let whole: boolean | null = null;
    const token = h("input", { class: "ses-input ses-mono", type: "password", placeholder: "123456789:AAE…", autocomplete: "off" });
    token.setAttribute("aria-label", "Token of your bot");
    const go = h("button", { class: "ses-btn ses-primary", type: "submit" }, "Connect");
    const father = h("button", { class: "dev-link", type: "button" }, "BotFather");
    father.addEventListener("click", () => void openUrl("https://t.me/BotFather").catch((e: unknown) => (wrong.textContent = errText(e))));
    const form = h(
      "form",
      { class: "idea-form" },
      h("div", null, "When a session on this computer asks something and you are not at it, you get a message in Telegram at once. While you use the computer, it waits 20 seconds first, and two minutes for what can wait."),
      h("div", null, "1. In Telegram, write /newbot to ", father, ". It asks for a name and gives you a token. Use a new bot, only for this."),
      h("label", null, "2. Paste the token here", token),
      h("div", null, "3. Choose what a message says"),
      choice(null, (w) => (whole = w)),
      wrong,
      h("div", { class: "docs-form-end" }, go),
    );
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      if (!token.value.trim()) return void (wrong.textContent = "Paste the token first.");
      if (whole === null) return void (wrong.textContent = "Choose what a message says.");
      const w = whole;
      go.disabled = true;
      void attempt(() => api.telegramSetUp(token.value, w)).finally(() => (go.disabled = false));
    });
    return form;
  }

  function connected(): HTMLElement {
    const off = h("button", { class: "ses-btn ses-danger", type: "button" }, "Disconnect");
    off.addEventListener("click", () => void attempt(api.telegramForget));
    const parts: (HTMLElement | null)[] = [];
    if (about.link) {
      const link = about.link;
      const open = h("button", { class: "ses-btn ses-primary", type: "button" }, "Open Telegram");
      open.addEventListener("click", () => void openUrl(link).catch((e: unknown) => (wrong.textContent = errText(e))));
      parts.push(
        h("div", null, "Now tell your bot who you are. Open it here and press Start, or send it this from your phone:"),
        h("div", { class: "phone-code ses-mono", "data-private": "" }, "/start " + link.split("start=")[1]),
        h("div", { class: "ses-hint" }, "The first account that sends it is the only one Tether listens to. Bot: @" + about.bot),
        h("div", { class: "docs-form-end" }, off, open),
      );
    } else {
      parts.push(
        h("div", null, `Connected to ${about.person} through @${about.bot}. No other account can answer.`),
        choice(about.whole, (w) => void attempt(() => api.telegramShowWhole(w))),
        h("div", { class: "docs-form-end" }, off),
      );
    }
    return h("div", { class: "idea-form" }, about.problem ? h("div", { class: "dev-error" }, about.problem) : null, ...parts, wrong);
  }

  function draw(): void {
    m.body.replaceChildren(about.bot ? connected() : setUp());
  }

  draw();
  const off = await listen("tether://telegram", () => void (about.bot && attempt(api.telegramAbout)));
  if (m.isOpen()) stop = off;
  else off();
}
