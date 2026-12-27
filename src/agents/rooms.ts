import { listen } from "@tauri-apps/api/event";
import { api, type Room, type RoomManner, type RoomPart, type RoomSaid, type RoomShown } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { visible } from "../notch/pure";
import { errText, openModal } from "../sessions/modal";
import { icon, sign } from "../ui/icons";
import { onlyStill } from "../ui/still";
import { dayName, EVERYONE, goesOn, groups, isNew, joined, mannerLine, order, seats, unread, type Seat } from "./pure";

const LS_SEEN = "tether.rooms.seen";
const LS_ROOM = "tether.rooms.open";
/** Whether a session is free shows only by looking. */
const LOOK_MS = 3000;
const FIND_MS = 300;

/** One page of the Agents tab. */
export interface Part {
  el: HTMLElement;
  /** It came to the front, or left it. */
  shown(on: boolean): void;
  focus(): void;
}

const button = (label: string, run: () => void, more = ""): HTMLButtonElement => h("button", { class: ("ses-btn ses-small " + more).trim(), type: "button", onClick: run }, label);

/** The number of the last message that the person had in sight, by room. */
function kept(): Record<string, number> {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(LS_SEEN) ?? "{}");
    return v && typeof v === "object" ? (v as Record<string, number>) : {};
  } catch {
    return {};
  }
}

/** The rooms where sessions write to each other. What they write is only ever put in as plain text. */
export function mountRooms(ctx: AppCtx, changed: (shown: RoomShown) => void): Part & { open(id: number): void } {
  let on = false;
  let shown: RoomShown | null = null;
  let id = Number(localStorage.getItem(LS_ROOM)) || EVERYONE;
  let all: { inside: Seat[]; others: Seat[] } = { inside: [], others: [] };
  let said: RoomSaid[] = [];
  /** There are older ones. */
  let more = false;
  let broken = 0;
  /** Of which room and search `said` is. */
  let saidOf = "";
  let find = "";
  let members = false;
  const seen = kept();
  const drafts = new Map<number, string>();

  const list = h("nav", { class: "agt-list", "aria-label": "Rooms" });
  const name = h("h2", { class: "agt-name" });
  const about = h("div", { class: "agt-about" });
  const who = button("", () => showMembers(!members));
  const goOn = button("Let them go on", () => void attempt(() => api.roomGoOn(id)));
  const change = button("Change…", () => roomForm(room() ?? null));
  const shut = button("Close room", () => void attempt(() => api.roomClose(id, !room()?.closed)));
  const drop = button("Delete…", () => void remove(), "ses-danger");
  const search = h("input", { class: "ses-input agt-find", type: "search", placeholder: "Search this room", spellcheck: false });
  search.setAttribute("aria-label", "Search this room");
  const toList = button("Rooms", () => el.classList.toggle("agt-choosing"), "agt-to-list");
  const state = h("span", { class: "agt-state", role: "status" });
  const top = h("header", { class: "agt-top" }, h("div", { class: "agt-line" }, toList, name, search), about, h("div", { class: "agt-line" }, who, change, shut, drop, state, goOn));
  const people = h("div", { class: "agt-people", hidden: true });
  const older = button("Earlier messages", () => void attempt(() => read({ before: said[0]?.n })));
  const talk = h("div", { class: "agt-talk", role: "log", tabindex: "0", "aria-label": "Messages" });
  const to = h("select", { class: "ses-select" });
  to.setAttribute("aria-label", "To whom");
  const wake = h("input", { type: "checkbox" });
  const wakes = h("label", { class: "agt-wake", title: "Else those who rest hear it when they work next" }, wake, "Wake everyone");
  const text = h("textarea", { class: "ses-input", rows: 2, placeholder: "Write to the room" });
  text.setAttribute("aria-label", "Message");
  const send = h("button", { class: "ses-btn ses-primary", type: "submit" }, "Send");
  const form = h("form", { class: "agt-write" }, text, h("div", { class: "agt-line" }, to, wakes, send));
  const wrong = h("div", { class: "agt-wrong", role: "alert" });
  const el = h("div", { class: "agt-rooms" }, list, h("section", { class: "agt-room" }, top, people, talk, wrong, form));
  const stands = [onlyStill(people, "button"), onlyStill(top, "button.ses-danger")];
  new ResizeObserver(() => el.clientWidth && el.classList.toggle("agt-narrow", el.clientWidth < 720)).observe(el);

  const room = (): Room | undefined => shown?.rooms.find((r) => r.id === id);
  const inSight = () => on && !document.hidden && document.hasFocus();

  // ---------------------------------------------------------------- the list

  const row = (r: Room) => {
    const b = h("button", { class: "agt-row", type: "button", title: r.purpose ? visible(r.purpose) : "" });
    b.setAttribute("aria-current", String(r.id === id));
    const n = isNew(r, seen);
    b.classList.toggle("is-new", n);
    b.append(h("span", { class: "agt-row-name" }, visible(r.name)));
    if (r.calls) b.append(h("span", { class: "agt-calls" }, sign("needs"), "waits for you"));
    else if (n && r.id !== id) b.append(h("span", { class: "agt-new" }, "new"));
    b.append(h("span", { class: "agt-count", title: r.members.length + " in it" }, String(r.members.length)));
    b.addEventListener("click", () => go(r.id));
    return b;
  };
  let closedOpen = false;
  const drawList = () => {
    if (!shown) return;
    const { open, closed } = order(shown.rooms, seen);
    const past = h("details", { class: "agt-closed" }, h("summary", null, `Closed (${closed.length})`), closed.map(row));
    past.open = closedOpen || closed.some((r) => r.id === id);
    past.addEventListener("toggle", () => void (closedOpen = past.open));
    list.replaceChildren(...open.map(row), ...(closed.length ? [past] : []), h("div", { class: "agt-line" }, button("New room…", () => roomForm(null))));
  };

  // ---------------------------------------------------------------- one room

  const drawTop = (r: Room) => {
    if (!shown) return;
    name.textContent = visible(r.name);
    const by = r.id === EVERYONE ? "All your sessions" : r.by === null ? "Made by you" : "Made by " + visible(r.by);
    about.textContent = [visible(r.purpose), mannerLine(r), by].filter(Boolean).join(" · ");
    who.textContent = r.members.length + " in it";
    who.setAttribute("aria-expanded", String(members));
    change.hidden = shut.hidden = r.id === EVERYONE;
    shut.textContent = r.closed ? "Open again" : "Close room";
    drop.hidden = !r.closed;
    state.textContent = [goesOn(r, shown.stop), shown.problem].filter(Boolean).join(" ");
    state.classList.toggle("is-calling", r.calls);
    goOn.hidden = !r.waits;
    form.hidden = r.closed;
    const chosen = to.value;
    to.replaceChildren(h("option", { value: "" }, "To all in it"), ...all.inside.map((s) => h("option", { value: s.name }, "To " + visible(s.name))));
    to.value = all.inside.some((s) => s.name === chosen) ? chosen : "";
    wakes.hidden = r.manner === "now" || to.value !== "";
    send.disabled = r.members.length === 0;
  };

  const drawMembers = (r: Room) => {
    people.hidden = !members;
    if (!members || !shown) return;
    const one = (s: Seat) =>
      h(
        "li",
        null,
        h("span", { class: "agt-who" }, visible(s.name)),
        h("span", { class: "agt-dim" }, [s.machine, s.account, unread(s)].filter(Boolean).join(" · ")),
        !s.quiet && s.held === "typed" && button("Its prompt is empty, read now", () => void attempt(() => api.roomWake(s.tab))),
        !r.closed && Object.assign(button(r.id === EVERYONE ? "Keep out" : "Take out", () => void attempt(() => api.roomLeave(r.id, s.tab))), { title: r.id === EVERYONE ? "Out of all rooms. Only you can let it in again." : "Only you can put it in again." }),
      );
    const rows: HTMLElement[] = [h("ul", null, all.inside.map(one))];
    const add = h("select", { class: "ses-select" }, h("option", { value: "" }, "Add a session…"), ...all.others.map((s) => h("option", { value: s.tab }, visible([s.name, s.machine, s.account].filter(Boolean).join(" · ")))));
    add.setAttribute("aria-label", "Add a session");
    add.addEventListener("change", () => add.value && void attempt(() => api.roomJoin(r.id, add.value)));
    if (all.others.length && !r.closed) rows.push(h("div", { class: "agt-line" }, add));
    if (r.id === EVERYONE) {
      if (shown.out.length)
        rows.push(
          h("h3", null, "You keep these out"),
          h("ul", null, shown.out.map((o) => h("li", null, h("span", { class: "agt-who" }, visible(o.name)), h("span", { class: "agt-dim" }, o.open ? "" : "not open now"), button("Let it in", () => void attempt(() => api.roomLetIn(o.tab, o.name)))))),
        );
      const most = h("input", { class: "ses-input", type: "number", min: "2", max: "10000", step: "1", required: true });
      most.value = String(shown.most);
      most.addEventListener("change", () => most.reportValidity() && void attempt(() => api.roomMost(most.valueAsNumber)));
      rows.push(h("label", { class: "agt-line agt-dim" }, "Messages they may write in a room before they wait for you", most));
    }
    people.replaceChildren(...rows);
    stands[0]();
  };

  const showMembers = (is: boolean) => {
    members = is;
    drawn = "";
    draw();
  };

  const time = (at: number) => new Date(at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  const drawTalk = () => {
    // It stays where the person reads, and follows when they are at the end.
    const end = talk.scrollHeight - talk.scrollTop - talk.clientHeight < 24;
    const from = talk.scrollHeight - talk.scrollTop;
    const first = said[0]?.n;
    const grew = drawnFirst !== undefined && first !== undefined && first < drawnFirst;
    drawnFirst = first;
    talk.replaceChildren(
      ...(more ? [h("div", { class: "agt-older" }, older)] : []),
      ...groups(said).flatMap((g) => [
        ...(g.day === null ? [] : [h("h3", { class: "agt-day" }, dayName(g.day))]),
        h(
          "div",
          { class: "agt-said" + (g.from === null ? " is-mine" : "") },
          h("div", { class: "agt-from" }, h("b", null, g.from === null ? "You" : visible(g.from)), g.said[0].to && " to " + visible(g.said[0].to), h("time", null, time(g.said[0].at))),
          g.said[0].card && h("div", { class: "agt-dim" }, "About: " + visible(g.said[0].card)),
          g.said.map((s) => h("p", null, visible(s.text))),
        ),
      ]),
      ...(said.length ? [] : [h("p", { class: "agt-dim agt-none" }, find ? "Nothing here has these words." : "Nothing was said here yet.")]),
      ...(broken ? [h("p", { class: "agt-dim" }, `${broken} line${broken === 1 ? "" : "s"} of its file cannot be read.`)] : []),
    );
    if (grew) talk.scrollTop = talk.scrollHeight - from;
    else if (end) talk.scrollTop = talk.scrollHeight;
  };
  let drawnFirst: number | undefined;

  const saw = () => {
    const r = room();
    if (!r || find || !inSight() || !isNew(r, seen) || (said[said.length - 1]?.n ?? 0) < r.last) return;
    if (talk.scrollHeight - talk.scrollTop - talk.clientHeight > 24) return;
    seen[r.id] = r.last;
    for (const k of Object.keys(seen)) if (!shown?.rooms.some((x) => String(x.id) === k)) delete seen[k];
    localStorage.setItem(LS_SEEN, JSON.stringify(seen));
    drawList();
  };
  talk.addEventListener("scroll", saw, { passive: true });

  let drawn = "";
  const draw = () => {
    if (!shown) return;
    if (!room()) id = EVERYONE;
    const r = room();
    if (!r) return;
    // Drawn again under a click, that click would be lost.
    const as = JSON.stringify([id, shown, all, members]);
    if (as === drawn) return;
    drawn = as;
    drawList();
    drawTop(r);
    // Not away from under what the person writes there.
    if (!people.contains(document.activeElement) || !(document.activeElement instanceof HTMLInputElement)) drawMembers(r);
  };

  // ---------------------------------------------------------------- what is there

  let reading = 0;
  const read = async (part: RoomPart) => {
    const mine = ++reading;
    const [of, what] = [id + " " + find, id];
    const page = await api.roomPage(what, { ...part, ...(find ? { find } : {}) });
    if (mine !== reading || of !== id + " " + find) return;
    const goes = saidOf === of && (part.before !== undefined || part.after !== undefined);
    // So many are new that some between are missing: begin at the end again.
    if (goes && part.after !== undefined && page.more) return read({});
    const had = said.length;
    said = goes ? joined(said, page.said) : page.said;
    if (part.after === undefined) more = page.more;
    broken = page.broken;
    saidOf = of;
    if (goes && said.length === had) return;
    if (!goes) drawnFirst = undefined;
    drawTalk();
    if (!goes) talk.scrollTop = talk.scrollHeight;
    saw();
  };

  let turn = 0;
  const look = async (): Promise<void> => {
    const mine = ++turn;
    const [now, ptys] = await Promise.all([api.roomShow(), on ? api.ptyList() : Promise.resolve([])]);
    if (mine !== turn) return;
    shown = now;
    changed(now);
    if (!on) return;
    const r = room() ?? now.rooms[0];
    if (r.id !== id) id = r.id;
    all = seats(ptys, now, r);
    draw();
    if (saidOf !== id + " " + find) await read({});
    else if (r.last > (said[said.length - 1]?.n ?? 0) && !find) await read(said.length ? { after: said[said.length - 1].n } : {});
    saw();
  };
  /** What went wrong while nobody had pressed anything: it goes when it works again. */
  let fault = "";
  let wait = LOOK_MS;
  const quiet = () =>
    void look().then(() => {
      if (fault && wrong.textContent === fault) say("");
      fault = "";
    }, (e: unknown) => {
      const why = errText(e);
      if (on) say(why);
      else if (why !== fault) void api.log("error", "rooms: " + why);
      fault = why;
      // The page may be there before Tether has read the rooms.
      if (!shown) window.setTimeout(quiet, wait);
      wait = Math.min(wait * 2, 60_000);
    });

  const say = (what: string) => {
    // It is read aloud each time it is set.
    if (wrong.textContent !== what) wrong.textContent = what;
  };
  /** False when it did not work; the page then says why. */
  const attempt = async (what: () => Promise<unknown>): Promise<boolean> => {
    let why = "";
    await what().catch((e: unknown) => (why = errText(e)));
    await look().catch((e: unknown) => (why ||= errText(e)));
    say(why);
    return !why;
  };

  const go = (to: number) => {
    if (id !== to) {
      drafts.set(id, text.value);
      text.value = drafts.get(to) ?? "";
      search.value = find = "";
      members = false;
      wake.checked = false;
    }
    id = to;
    localStorage.setItem(LS_ROOM, String(to));
    el.classList.remove("agt-choosing");
    say("");
    quiet();
  };

  // ---------------------------------------------------------------- what the person does

  const remove = async () => {
    const r = room();
    if (r && (await ctx.confirm(`Delete "${visible(r.name)}" and all that was said in it?`, { title: "Delete room", okLabel: "Delete", kind: "warning" }))) await attempt(() => api.roomDelete(r.id));
  };

  /** Makes a room, or changes what one is for. */
  const roomForm = (r: Room | null) => {
    const m = openModal({ title: r ? "Change room" : "New room", width: 440, agent: "never" });
    m.footer.style.display = "none";
    const title = h("input", { class: "ses-input", type: "text", maxLength: 60, required: true, value: r?.name ?? "", disabled: !!r });
    const purpose = h("input", { class: "ses-input", type: "text", maxLength: 200, value: r?.purpose ?? "", placeholder: "In one line" });
    const way = (value: RoomManner, label: string, what: string) => {
      const c = h("input", { type: "radio", name: "agt-manner", value, checked: (r?.manner ?? "suits") === value });
      return h("label", { class: "agt-way" }, c, h("span", null, h("b", null, label), h("span", { class: "agt-dim" }, what)));
    };
    const why = h("div", { class: "agt-wrong", role: "alert" });
    const f = h(
      "form",
      { class: "agt-form" },
      h("label", null, "Name", title),
      h("label", null, "What it is for", purpose),
      h("fieldset", null, h("legend", null, "When a message comes"), way("suits", "When it suits", "Nobody is woken. They hear it while they work, or when you write to them."), way("now", "At once", "It wakes the sessions that rest. For work that cannot wait.")),
      why,
      h("div", { class: "agt-line agt-end" }, h("button", { class: "ses-btn", type: "button", onClick: () => m.close() }, "Cancel"), h("button", { class: "ses-btn ses-primary", type: "submit" }, r ? "Change" : "Make room")),
    );
    f.addEventListener("submit", (e) => {
      e.preventDefault();
      const manner = f.querySelector<HTMLInputElement>("input[type=radio]:checked")!.value as RoomManner;
      const done = r ? api.roomChange(r.id, purpose.value, manner).then(() => r.id) : api.roomMake(title.value, purpose.value, manner);
      done.then(
        (made) => {
          m.close();
          go(made);
        },
        (e: unknown) => void (why.textContent = errText(e)),
      );
    });
    m.body.appendChild(f);
    (r ? purpose : title).focus();
  };

  to.addEventListener("change", () => void (wakes.hidden = room()?.manner === "now" || to.value !== ""));
  let sending = false;
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    const words = text.value;
    const where = id;
    if (!words.trim() || sending) return;
    sending = true;
    void attempt(() => api.roomSay(where, to.value || null, words, !wakes.hidden && wake.checked))
      .then((ok) => {
        if (!ok) return;
        // What was typed meanwhile stays, and so does what stands in another room by now.
        if (where !== id) drafts.delete(where);
        else if (text.value === words) text.value = "";
        wake.checked = false;
        talk.scrollTop = talk.scrollHeight;
      })
      .finally(() => (sending = false));
  });
  text.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      form.requestSubmit();
    }
  });
  let typing = 0;
  search.addEventListener("input", () => {
    window.clearTimeout(typing);
    typing = window.setTimeout(() => {
      find = search.value.trim();
      quiet();
    }, FIND_MS);
  });

  void listen("tether://room", quiet).catch((e: unknown) => void api.log("error", "listen room: " + errText(e)));
  window.addEventListener("focus", () => on && saw());
  let ticks = 0;
  quiet();
  return {
    el,
    shown(is) {
      on = is;
      window.clearInterval(ticks);
      if (is) ticks = window.setInterval(() => !document.hidden && quiet(), LOOK_MS);
      drawn = "";
      if (is) quiet();
    },
    focus: () => (form.hidden ? talk : text).focus({ preventScroll: true }),
    open: go,
  };
}
