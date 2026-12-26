// The switch for sessions as pages. Off: nothing of `index.ts` is loaded, and nothing asks for it.
import { api } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { IS_MAC } from "../platform";
import { openModal } from "../sessions/modal";
import type { Talk, TalkTabs } from "./index";

export interface TalkSwitch {
  readonly on: boolean;
  now(): Talk | null;
  /** The dialog that says what it does. */
  ask(): void;
}

const KEY = IS_MAC ? "Cmd+J" : "Ctrl+Shift+J";
const SAYS = [
  "A session on this computer is shown as a page, in place of its terminal: what you and Claude wrote, the work between it folded to one line, Claude's questions as cards, and a box to write in.",
  `The terminal runs on behind it, unchanged. ${KEY} shows one or the other, and the terminal comes up by itself where the page cannot answer.`,
  "So that Claude's words appear while they are written, Tether loads a small mod into the Claude Code of each session that starts while this is on. It shows up there in /plugin as tether-view, and passes the conversation to Tether on this computer and nowhere else. Sessions that run already are shown without it, each text once it is finished.",
  "Tether also reads the conversations that Claude Code keeps here. What you send there it types into the terminal for you. It changes nothing in those files, sends nothing anywhere else, and counts here how often the terminal had to come up, without a word of what was said.",
  "Sessions on other computers stay in their terminal.",
];

export function mountSwitch(ctx: AppCtx, tabs: TalkTabs): TalkSwitch {
  let on = false;
  let talk: Talk | null = null;
  const follow = async () => {
    ctx.emit("menu-moved", undefined);
    if (on === !!talk) return;
    if (!on) {
      talk?.end();
      talk = null;
      return;
    }
    const { mountTalk } = await import("./index");
    if (on && !talk) talk = mountTalk(ctx, tabs);
  };
  const wrong = (e: unknown) => ctx.toast("The pages of sessions could not be switched: " + String(e), "error");
  void api.talkOn().then((is) => ((on = is), follow())).catch((e) => void api.log("error", "talk: " + String(e)));

  return {
    get on() {
      return on;
    },
    now: () => talk,
    ask() {
      const modal = openModal({ title: "Sessions as pages", width: 440, agent: "never" });
      modal.body.append(...SAYS.map((t) => h("p", { class: "ses-choose-text" }, t)));
      const go = h("button", { class: "ses-btn ses-primary", type: "button" }, on ? "Switch off" : "Switch on");
      go.addEventListener("click", () => {
        const to = !on;
        modal.close();
        void api.talkSwitch(to).then(() => ((on = to), follow())).catch(wrong);
      });
      const leave = h("button", { class: "ses-btn", type: "button" }, "Leave it");
      leave.addEventListener("click", () => modal.close());
      modal.footer.append(leave, go);
      go.focus();
    },
  };
}
