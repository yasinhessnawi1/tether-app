import "./agents.css";
import { type RoomShown } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import type { ClaudeTabs } from "../terminal/index";
import { sign } from "../ui/icons";
import { asNow } from "../ui/who";
import { mountRooms } from "./rooms";

/**
 * The tab of the agents: the rooms where they write to each other. It is the person's alone: no session presses
 * or fills anything in it.
 */
export function mountAgents(ctx: AppCtx, tabs: ClaudeTabs): { toggle(): void } {
  const waits = h("span", { class: "agt-waits", hidden: true }, sign("needs"));
  const button = h("button", { class: "term-tab", type: "button", role: "tab", "data-agent": "never" }, h("span", { class: "term-tab-title" }, "Agents"), waits);
  const mark = (r: RoomShown) => {
    const calls = r.rooms.filter((x) => x.calls);
    waits.hidden = !calls.length;
    button.title = "Where your sessions write to each other" + (calls.length ? ". A room waits for you." : "");
    button.setAttribute("aria-label", "Agents" + (calls.length ? ", a room waits for you" : ""));
    ctx.notice("room", calls.length ? { text: "The agents in a room wait for you", button: "Look", title: "They go on when you write or say so.", act: () => asNow()(() => (rooms.open(calls[0].id), tabs.showFixed("agents"))) } : null);
  };
  const rooms = mountRooms(ctx, mark);
  const pane = h("div", { class: "agt-root", tabIndex: -1, "data-agent": "never" }, rooms.el);
  tabs.setFixed({ name: "agents", button, pane, shown: rooms.shown, focus: rooms.focus });
  return { toggle: () => (tabs.fixedInFront("agents") ? tabs.leaveFixed() : tabs.showFixed("agents")) };
}
