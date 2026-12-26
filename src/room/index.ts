import "./room.css";
import { listen } from "@tauri-apps/api/event";
import { api, type RoomShown } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { errText, openModal } from "../sessions/modal";
import { heading, seats, state, unread } from "./pure";

/** Opens the room. It says so itself when the agents wait for the person. */
export function roomButton(ctx: AppCtx): HTMLElement {
  const b = h("button", { class: "ses-btn", type: "button", title: "Your Claude sessions write to each other, also under different accounts" }, "Agents' room…");
  b.addEventListener("click", () => void openRoom(ctx));
  let was = false;
  const look = async (first: boolean) => {
    const { waits, stop } = await api.roomShow();
    b.classList.toggle("room-waits", waits);
    b.textContent = waits ? "Agents' room: waits for you" : "Agents' room…";
    if (waits && !was && !first) ctx.toast((stop ?? "The agents in the room have used up their messages.") + " They go on when you write or say so.");
    was = waits;
  };
  const quiet = (first: boolean) => void look(first).catch((e: unknown) => void api.log("error", "room: " + errText(e)));
  void listen("tether://room", () => quiet(false));
  quiet(true);
  return b;
}

async function openRoom(ctx: AppCtx): Promise<void> {
  let stop: (() => void) | null = null;
  const m = openModal({ title: "Agents' room", width: 560, agent: "never", onClose: () => stop?.() });
  m.footer.style.display = "none";
  const list = h("div", { class: "room-seats", role: "group", "aria-label": "Sessions in the room" });
  const said = h("div", { class: "room-said", role: "log", tabindex: "0", "aria-label": "Messages" });
  const how = h("span", { class: "ses-hint" });
  const on = h("button", { class: "ses-btn ses-small", type: "button" }, "Let them go on");
  const to = h("select", { class: "ses-select" });
  to.setAttribute("aria-label", "To whom");
  const most = h("input", { class: "ses-input", type: "number", min: "2", max: "10000", step: "1", required: "" });
  most.addEventListener("change", () => {
    if (most.reportValidity()) void attempt(() => api.roomMost(most.valueAsNumber));
  });
  const text = h("textarea", { class: "ses-input", placeholder: "Write to the room" });
  text.setAttribute("aria-label", "Message");
  const send = h("button", { class: "ses-btn ses-primary", type: "submit" }, "Send");
  const wrong = h("div", { class: "ses-hint docs-wrong", role: "status" });
  const form = h("form", { class: "room-write" }, to, text, send);
  m.body.appendChild(
    h(
      "div",
      { class: "room" },
      h("div", { class: "ses-hint" }, "Sessions you tick can write to each other, also between paired machines. You see every message, and what one of them writes never counts as your yes."),
      list,
      said,
      h("div", { class: "room-state" }, how, on),
      h("label", { class: "room-most ses-hint" }, "Messages they may write before they wait for you", most),
      form,
      wrong,
    ),
  );

  const draw = (room: RoomShown, all: ReturnType<typeof seats>): void => {
    list.replaceChildren(
      ...all.map((s) => {
        const c = h("input", { type: "checkbox" });
        c.checked = s.inRoom;
        c.addEventListener("change", () => void attempt(() => (c.checked ? api.roomJoin(s.tab) : api.roomLeave(s.tab))));
        const row = h("label", null, c, s.name, h("span", { class: "ses-hint" }, [s.machine, s.account, unread(s)].filter(Boolean).join(" · ")));
        if (s.held !== "typed") return row;
        const wake = h("button", { class: "ses-btn ses-small", type: "button", title: "Only when nothing is typed at its prompt: it would be sent along" }, "Its prompt is empty, read now");
        wake.addEventListener("click", () => void attempt(() => api.roomWake(s.tab)));
        return h("div", { class: "room-held" }, row, wake);
      }),
    );
    if (all.length === 0) list.append(h("div", { class: "ses-hint" }, "No Claude session is open here."));
    // stays where the person reads, and follows when they are at the end
    const end = said.scrollHeight - said.scrollTop - said.clientHeight < 24;
    said.replaceChildren(
      ...room.said.map((s) =>
        h("div", { class: "room-one" }, h("div", { class: "ses-hint" }, heading(s) + " · " + new Date(s.at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })), s.text),
      ),
    );
    if (end) said.scrollTop = said.scrollHeight;
    how.textContent = [state(room), room.problem].filter(Boolean).join(" ");
    on.style.display = room.waits ? "" : "none";
    if (document.activeElement !== most) most.value = String(room.most);
    const chosen = to.value;
    to.replaceChildren(h("option", { value: "" }, "To all"), ...room.members.map((x) => h("option", { value: x.name }, "To " + x.name)));
    to.value = room.members.some((x) => x.name === chosen) ? chosen : "";
    send.disabled = room.members.length === 0;
  };
  let turn = 0;
  let drawn = "";
  const show = async (): Promise<void> => {
    const mine = ++turn;
    const [room, ptys] = await Promise.all([api.roomShow(), api.ptyList()]);
    if (mine !== turn) return;
    const all = seats(ptys, room);
    // drawn again under a click, that click would be lost
    const now = JSON.stringify([room, all]);
    if (now === drawn) return;
    draw(room, all);
    drawn = now;
  };
  /** False when it did not work; the window then shows why, and what holds. */
  const attempt = async (what: () => Promise<void>): Promise<boolean> => {
    drawn = ""; // a tick that did not work goes back
    let why = "";
    await what().catch((e: unknown) => (why = errText(e)));
    await show().catch((e: unknown) => (why ||= errText(e)));
    wrong.textContent = why;
    return !why;
  };
  on.addEventListener("click", () => void attempt(api.roomGoOn));
  let sending = false;
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    const words = text.value;
    if (!words.trim()) return;
    if (sending) return;
    sending = true;
    void attempt(() => api.roomSay(to.value || null, words))
      .then((ok) => {
        if (ok && text.value === words) text.value = "";
      })
      .finally(() => (sending = false));
  });
  text.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      form.requestSubmit();
    }
  });
  await attempt(() => Promise.resolve());
  const off = await listen("tether://room", () => void show().catch((e: unknown) => (wrong.textContent = errText(e))));
  // whether a session is free shows only by looking
  const look = window.setInterval(() => void show().catch(() => {}), 3000);
  const end = (): void => {
    window.clearInterval(look);
    off();
  };
  if (m.isOpen()) stop = end;
  else end();
}
