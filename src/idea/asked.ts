import { listen } from "@tauri-apps/api/event";
import { api, type RoomIdea, type RoomShown } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { errText } from "../sessions/modal";
import { ideaLine, late, type IdeaStep } from "./pure";

const LABEL: Record<IdeaStep, string> = { stop: "Stop asking", show: "Show", no: "No", ok: "OK", place: "Find its place", forget: "Forget it", wake: "Its prompt is empty, read now" };
const AGAIN_MS = 3000;

/** The ideas that are with the room: who is asked, who has it, and the person's no. */
export function askedStrip(ctx: AppCtx, does: { place(i: RoomIdea): void; forget(i: RoomIdea): void }): HTMLElement {
  // the person's alone: no session may say yes or no to another one here
  const el = h("div", { class: "idea-asked", role: "status", "data-agent": "never" });
  let stages: Map<number, RoomIdea["stage"]> | null = null;
  let drawn = "[]";
  /** Those the person has stopped: they need not be told that nobody took it. */
  const stopped = new Set<number>();

  const act = (step: IdeaStep, i: RoomIdea): void => {
    if (step === "place") return does.place(i);
    if (step === "ok" || step === "forget") return does.forget(i);
    if (step === "show") {
      const tab = i.asked[i.turn]?.tab;
      if (!tab || !ctx.showTab(tab)) ctx.toast("Its tab is not open here any more.", "hint");
      return;
    }
    if (step === "wake") {
      const tab = i.asked[i.turn]?.tab;
      if (tab) api.roomWake(tab).then(quiet, (e: unknown) => ctx.toast(errText(e), "error"));
      return;
    }
    if (step === "stop") stopped.add(i.id);
    api.roomIdeaNo(i.id).catch((e: unknown) => {
      stopped.delete(i.id);
      ctx.toast(errText(e), "error");
    });
  };

  const draw = (room: RoomShown): void => {
    const rows = room.ideas.map((i) => ({ i, ...ideaLine(i, late(i, room)) }));
    // drawn again under a click, that click would be lost
    const now = JSON.stringify(rows);
    if (now === drawn) return;
    drawn = now;
    el.replaceChildren(
      ...rows.map(({ i, text, does: steps }) =>
        h(
          "div",
          { class: "idea-row" },
          h("div", null, text),
          h(
            "div",
            { class: "idea-does" },
            ...steps.map((step) => {
              const b = h("button", { class: "ses-btn ses-small", type: "button" }, LABEL[step]);
              if (step === "wake") b.title = "Only when nothing is typed at its prompt: it would be sent along";
              b.addEventListener("click", () => act(step, i));
              return b;
            }),
          ),
        ),
      ),
    );
  };

  let turn = 0;
  let again = 0;
  const look = async (): Promise<void> => {
    const mine = ++turn;
    const room = await api.roomShow();
    if (mine !== turn) return;
    for (const i of stages ? room.ideas : []) {
      const was = stages?.get(i.id);
      if (was === i.stage) continue;
      if (i.stage === "taken") ctx.toast(`${i.asked[i.turn]?.name ?? "A session"} takes your idea.`);
      if (i.stage === "nobody" && !stopped.delete(i.id)) ctx.toast('None of your sessions took your idea. It waits under "New idea or task".');
    }
    stages = new Map(room.ideas.map((i) => [i.id, i.stage]));
    draw(room);
    // what a session does, and what the person types there, shows only by looking
    window.clearTimeout(again);
    if (room.unheard.length) again = window.setTimeout(quiet, AGAIN_MS);
  };
  const quiet = () => void look().catch((e: unknown) => void api.log("error", "ideas in the room: " + errText(e)));
  void listen("tether://room", quiet);
  quiet();
  return el;
}
