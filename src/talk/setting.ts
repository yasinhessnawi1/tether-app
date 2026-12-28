// The switch for sessions as pages, and the ways to it: in the menu of a tab and of a row, over the terminal,
// and in the menu of the look. Off: nothing of `index.ts` is loaded, and nothing asks for it.
import "./setting.css";
import { listen } from "@tauri-apps/api/event";
import { api, type PtySpec } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { IS_MAC } from "../platform";
import { openModal } from "../sessions/modal";
import type { MenuItem } from "../ui/menu";
import type { Talk, TalkTabs } from "./index";
import { pageNot } from "./pure";

export interface TalkSwitch {
  readonly on: boolean;
  now(): Talk | null;
  /** The dialog that says what it does. */
  ask(): void;
  /** True once pages are on: at once, or after the person has switched them on in that dialog. */
  sure(): Promise<boolean>;
  /** The session in front as a page, after the same question where they are off. */
  show(): Promise<void>;
  /** The entry in the menu of a tab. */
  entry(key: string, spec: Pick<PtySpec, "machine" | "args"> | undefined, toFront: () => void): MenuItem[];
}

const KEY = IS_MAC ? "Cmd+J" : "Ctrl+Shift+J";
export const SAYS = [
  "A session is shown as a page, in place of its terminal: what you and Claude wrote, the work between it folded to one line, Claude's questions as cards, and a box to write in.",
  `This holds at once for every session in Tether: one that runs already, one that you open again, and a new one. Nothing has to be started anew. The terminal runs on behind the page, unchanged. ${KEY} shows one or the other, and the terminal comes up by itself where the page cannot answer.`,
  "Only one thing depends on when a session began. So that Claude's words appear while they are written, Tether loads a small mod into the Claude Code of each session that starts while this is on. It shows up there in /plugin as tether-view, and passes the conversation to Tether on that computer and nowhere else. In a session from before, each text comes once it is finished; its page offers to start the same session again with the mod.",
  "Sessions on your paired computers have pages too, once the Tether there is as new as this one. The computer that runs a session reads it, and sends it only here. Over plain ssh a session stays in its terminal.",
  "Tether also reads the conversations that Claude Code keeps here. What you send there it types into the terminal for you. It changes nothing in those files, sends nothing anywhere else, and counts here how often the terminal had to come up, without a word of what was said.",
];

const errText = (e: unknown): string => (e instanceof Error ? e.message : String(e));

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
  /** Switched as it was asked for, or as before with the reason. */
  const turn = async (to: boolean): Promise<void> => {
    await api.talkSwitch(to);
    on = to;
    try {
      await follow();
    } catch (e) {
      on = !to;
      await api.talkSwitch(!to).catch(() => {});
      throw new Error("The page could not be loaded: " + errText(e));
    } finally {
      offerIt();
    }
  };

  // Over the terminal in front, where the button to its page is while they are on.
  const offer = h("button", { class: "btn tk-offer", type: "button", title: "This session as a page" }, "Page");
  offer.addEventListener("click", () => void it.show());
  const offerIt = () => {
    const tab = on ? null : tabs.frontTab();
    if (tab && !pageNot(tab.spec)) tab.pane.append(offer);
    else offer.remove();
  };
  ctx.on("tab-front", offerIt);

  const ready = api.talkOn().then((is) => ((on = is), follow())).catch((e) => {
    void api.log("error", "talk: " + errText(e));
    ctx.toast("The pages of sessions could not be loaded: " + errText(e), "error");
  }).then(offerIt);

  // Switched in a terminal, or from another computer.
  void listen("tether://own", async () => {
    await ready;
    const is = await api.talkOn();
    if (is === on) return;
    on = is;
    await follow();
    offerIt();
  }).catch((e: unknown) => void api.log("error", "listen talk: " + errText(e)));

  /** Resolves with whether they are on in the end. */
  const dialog = () => new Promise<boolean>((done) => {
    const modal = openModal({ title: "Sessions as pages", width: 440, agent: "never", onClose: () => done(on) });
    const wrong = h("p", { class: "ses-choose-text tk-wrong", role: "alert" });
    modal.body.append(...SAYS.map((t) => h("p", { class: "ses-choose-text" }, t)), wrong);
    const go = h("button", { class: "ses-btn ses-primary", type: "button" }, on ? "Switch off" : "Switch on");
    go.addEventListener("click", () => {
      const to = !on;
      go.disabled = true;
      wrong.textContent = "";
      turn(to).then(() => modal.close(), (e: unknown) => {
        go.disabled = false;
        const says = `Pages could not be switched ${to ? "on" : "off"}. ${errText(e)}`;
        if (modal.isOpen()) wrong.textContent = says;
        else ctx.toast(says, "error");
      });
    });
    const leave = h("button", { class: "ses-btn", type: "button" }, "Leave it");
    leave.addEventListener("click", () => modal.close());
    modal.footer.append(leave, go);
    go.focus();
  });

  const it: TalkSwitch = {
    get on() {
      return on;
    },
    now: () => talk,
    ask: () => void dialog(),
    async sure() {
      await ready;
      return on || dialog();
    },
    async show() {
      const key = tabs.frontTab()?.key;
      if (!(await it.sure()) || !talk || tabs.frontTab()?.key !== key) return;
      talk.show();
    },
    entry(key, spec, toFront) {
      const not = pageNot(spec);
      if (not === "") return [];
      const shown = !!talk?.shows(key);
      return [{ label: "Show as page" + (not ? ` (${not})` : ""), disabled: !!not, on: shown, action: () => (toFront(), shown ? void talk?.toggle() : void it.show()) }];
    },
  };
  return it;
}
