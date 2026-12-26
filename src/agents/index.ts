import "./agents.css";
import type { RoomShown } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { IS_MAC } from "../platform";
import type { ClaudeTabs } from "../terminal/index";
import { sign } from "../ui/icons";
import { asNow } from "../ui/who";
import { mountNews } from "./news";
import { mountRooms, type Part } from "./rooms";

const LS_PART = "tether.agents.part";

/**
 * The tab of the agents: what they have to tell, and on a Mac the rooms where they write to each other. It is the
 * person's alone: no session presses or fills anything in it.
 */
export function mountAgents(ctx: AppCtx, tabs: ClaudeTabs): { toggle(): void } {
  const count = h("span", { class: "agt-number", hidden: true });
  const waits = h("span", { class: "agt-waits", hidden: true }, sign("needs"));
  const button = h("button", { class: "term-tab", type: "button", role: "tab", "data-agent": "never" }, h("span", { class: "term-tab-title" }, "Agents"), count, waits);
  let unread = 0;
  let calls = false;
  const mark = () => {
    count.hidden = !unread;
    count.textContent = String(unread);
    waits.hidden = !calls;
    const what = [unread ? unread + " new" : "", calls ? "a room waits for you" : ""].filter(Boolean).join(", ");
    button.title = "What your sessions tell you, and each other" + (what ? ": " + what : "");
    button.setAttribute("aria-label", "Agents" + (what ? ", " + what : ""));
  };

  const parts: { id: string; label: string; part: Part }[] = [{ id: "news", label: "News", part: mountNews(ctx, (n) => ((unread = n), mark())) }];
  // Only a Mac keeps rooms.
  if (IS_MAC) {
    const rooms = mountRooms(ctx, (r: RoomShown) => {
      const first = r.rooms.find((x) => x.calls);
      calls = !!first;
      mark();
      const look = (id: number) => asNow()(() => (show("rooms"), rooms.open(id), tabs.showFixed("agents")));
      ctx.notice("room", first ? { text: "The agents in a room wait for you", button: "Look", title: "They go on when you write or say so.", act: () => look(first.id) } : null);
    });
    parts.push({ id: "rooms", label: "Rooms", part: rooms });
  }

  let on = false;
  let now = parts.find((p) => p.id === localStorage.getItem(LS_PART)) ?? parts[0];
  const chips = parts.map((p) => {
    p.part.el.id = "agt-" + p.id;
    p.part.el.setAttribute("role", "tabpanel");
    p.part.el.setAttribute("aria-label", p.label);
    const b = h("button", { class: "agt-part", type: "button", role: "tab", "aria-controls": p.part.el.id, onClick: () => (show(p.id), now.part.focus()) }, p.label);
    return b;
  });
  const bar = h("div", { class: "agt-parts", role: "tablist", "aria-label": "Agents", hidden: parts.length < 2 }, chips);
  bar.addEventListener("keydown", (e) => {
    const by = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (!by) return;
    e.preventDefault();
    const to = (parts.indexOf(now) + by + parts.length) % parts.length;
    show(parts[to].id);
    chips[to].focus();
  });
  const draw = () =>
    parts.forEach((p, i) => {
      const is = p === now;
      chips[i].setAttribute("aria-selected", String(is));
      chips[i].tabIndex = is ? 0 : -1;
      p.part.el.hidden = !is;
    });
  const show = (id: string) => {
    const to = parts.find((p) => p.id === id)!;
    if (to === now) return;
    if (on) now.part.shown(false);
    now = to;
    localStorage.setItem(LS_PART, id);
    draw();
    if (on) now.part.shown(true);
  };
  draw();
  mark();
  const pane = h("div", { class: "agt-root", tabIndex: -1, "data-agent": "never" }, bar, parts.map((p) => p.part.el));
  tabs.setFixed({ name: "agents", button, pane, shown: (is) => ((on = is), now.part.shown(is)), focus: () => now.part.focus() });
  return { toggle: () => (tabs.fixedInFront("agents") ? tabs.leaveFixed() : tabs.showFixed("agents")) };
}
