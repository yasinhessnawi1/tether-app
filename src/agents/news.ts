import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api } from "../api";
import type { AppCtx } from "../ctx";
import { h, relTime, slashes } from "../dom";
import { machineName } from "../names";
import { visible } from "../notch/pure";
import { IS_MAC } from "../platform";
import { errText } from "../sessions/modal";
import { inTurn } from "../shelf/pure";
import { sign } from "../ui/icons";
import { onlyStill } from "../ui/still";
import { asNow } from "../ui/who";
import { isWeb, KINDS, keyOf, piles, projectOf, projects, waiting, type By, type Item } from "./cards";
import type { Part } from "./rooms";

const LS_BY = "tether.news.by";
const TICK_MS = 5000;
const LOOK_MS = 20_000;
/** For a machine that did not answer, or whose Tether has no news yet. */
const LATER_MS = 120_000;
/** So long a card is on the screen until it counts as seen. */
const SEEN_MS = 1000;
const EARLIER = 50;

interface Place { all: Item[]; rev: string | null; problem: string | null; next: number; look: () => Promise<void> }

/** What sessions tell by themselves, here and on paired machines. Their words are only ever put in as plain text. */
export function mountNews(ctx: AppCtx, changed: (unread: number) => void): Part {
  let on = false;
  const places = new Map<string, Place>();
  /** New when the person came to this page: they stay marked until they leave it. */
  const fresh = new Set<string>();
  const drafts = new Map<string, string>();
  const replying = new Set<string>();
  const sent = new Set<string>();
  const drawn = new Map<string, { as: string; el: HTMLElement }>();
  let earlierOpen = false;
  let earlierMost = EARLIER;

  const by = h("select", { class: "ses-select" }, h("option", { value: "" }, "Newest first"), h("option", { value: "session" }, "By session"), h("option", { value: "project" }, "By project"));
  by.setAttribute("aria-label", "Order");
  by.value = localStorage.getItem(LS_BY) ?? "";
  if (by.selectedIndex < 0) by.value = "";
  const only = h("select", { class: "ses-select" });
  only.setAttribute("aria-label", "Project");
  const wrong = h("div", { class: "agt-wrong", role: "alert" });
  const list = h("div", { class: "agt-news-list", tabindex: "0", "aria-label": "News" });
  const el = h("div", { class: "agt-news" }, h("div", { class: "agt-line agt-news-top" }, by, only), wrong, list);
  const still = onlyStill(list, "button");

  const all = (): Item[] => [...places.values()].flatMap((p) => p.all);

  // ---------------------------------------------------------------- what the person does

  const session = async (c: Item) => {
    const rows = await api.listSessions(c.machine);
    return rows.find((r) => c.by.session !== null && r.sessionId === c.by.session) ?? rows.find((r) => c.tab !== null && r.live?.pid === c.by.pid) ?? null;
  };
  const say = (e: unknown) => ctx.toast(errText(e), "error");
  const GONE = "This session is not in the list any more.";

  const open = async (c: Item) => {
    const go = asNow();
    const s = await session(c);
    if (s) go(() => ctx.openSession(s));
    else ctx.toast(GONE, "hint");
  };

  const follow = (c: Item) => {
    if (isWeb(c.link!)) return openUrl(c.link!);
    ctx.openFile(c.machine, slashes(c.link!));
    return Promise.resolve();
  };

  const put = async (c: Item, done: boolean) => {
    await api.newsDone(c.machine, [{ uid: c.uid, at: c.at }], done);
    await look(c.machine);
  };

  /** To its session alone: through the rooms, which wake it, or typed at its prompt where it is in none. */
  const reply = async (c: Item, text: string) => {
    const go = asNow();
    const told = IS_MAC && c.tab !== null && (await api.roomReply(c.machine, c.tab, c.title, text).then(() => true, () => false));
    if (!told) {
      const s = await session(c);
      if (!s) throw new Error(GONE);
      if (!(await go(() => ctx.handTask(s, `About "${c.title}": ${text}`)))) return;
    }
    drafts.delete(keyOf(c));
    replying.delete(keyOf(c));
    if (told) sent.add(keyOf(c));
    draw();
  };

  // ---------------------------------------------------------------- the cards

  const press = (label: string, run: () => Promise<unknown> | void, main = false) => {
    const b = h("button", { class: "ses-btn ses-small" + (main ? " ses-primary" : ""), type: "button" }, label);
    b.addEventListener("click", () => {
      if (b.disabled) return;
      b.disabled = true;
      void Promise.resolve(run()).catch(say).finally(() => void (b.disabled = false));
    });
    return b;
  };

  const answer = (c: Item) => {
    const key = keyOf(c);
    const field = h("textarea", { class: "ses-input", rows: 2, placeholder: "To this session alone" });
    field.setAttribute("aria-label", "Reply to " + visible(c.by.title));
    field.value = drafts.get(key) ?? "";
    field.addEventListener("input", () => drafts.set(key, field.value));
    const send = press("Send", () => (field.value.trim() ? reply(all().find((x) => keyOf(x) === key) ?? c, field.value.trim()) : undefined), true);
    field.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" || e.shiftKey || e.isComposing) return;
      e.preventDefault();
      send.click();
    });
    const away = press("Cancel", () => (replying.delete(key), draw()));
    return h("div", { class: "agt-reply" }, field, h("div", { class: "agt-line agt-end" }, away, send));
  };

  const card = (c: Item) => {
    const key = keyOf(c);
    const [drawing, word] = KINDS[c.kind] ?? KINDS.result;
    const link = c.link !== null && h("button", { class: "agt-link", type: "button", title: isWeb(c.link) ? "Opens in the browser" : "Opens the file" }, visible(c.link));
    if (link) link.addEventListener("click", () => void follow(c).catch(say));
    const latest = () => all().find((x) => keyOf(x) === key) ?? c;
    const where = [visible(c.by.title), visible(projectOf(c)), c.machine !== "local" && machineName(c.machine)].filter(Boolean).join(" · ");
    const out = h(
      "article",
      { class: "agt-card is-" + c.kind + (c.done ? " is-done" : "") },
      h("div", { class: "agt-line agt-card-top" }, sign(drawing), h("span", { class: "agt-kind" }, word), fresh.has(key) && h("span", { class: "agt-new" }, "new"), h("time", { class: "agt-dim", title: new Date(c.at).toLocaleString() }, relTime(c.at))),
      h("h3", null, visible(c.title)),
      h("p", null, visible(c.text)),
      link,
      h(
        "div",
        { class: "agt-line agt-card-foot" },
        h("span", { class: "agt-dim agt-where", title: visible(c.project) }, where),
        sent.has(key) && h("span", { class: "agt-dim" }, "Reply sent"),
        press("Open", () => open(latest())),
        !replying.has(key) && press("Reply", () => {
          replying.add(key);
          draw();
          drawn.get(key)?.el.querySelector("textarea")?.focus();
        }),
        c.done ? press("Bring back", () => put(c, false)) : press("Done", () => put(c, true)),
      ),
      replying.has(key) && answer(c),
    );
    out.dataset.key = key;
    return out;
  };

  /** The same element as long as it says the same: what is typed there stays, and a button is not taken from under a click. */
  const kept = (c: Item) => {
    const key = keyOf(c);
    // Neither of these two shows, and what is pressed looks for the card as it is then.
    const as = JSON.stringify([{ ...c, seen: 0, tab: 0 }, fresh.has(key), replying.has(key), sent.has(key)]);
    const had = drawn.get(key);
    if (had?.as === as) {
      const t = had.el.querySelector("time");
      if (t) t.textContent = relTime(c.at);
      return had.el;
    }
    const made = card(c);
    drawn.set(key, { as, el: made });
    if (had) sight.unobserve(had.el);
    sight.observe(made);
    return made;
  };

  /** Only where something is another one: moving an element takes the keyboard from it. */
  const fill = (into: HTMLElement, out: HTMLElement[]) => {
    const live = new Set<Element>(out);
    for (const c of [...into.children]) if (!live.has(c)) c.remove();
    out.forEach((c, i) => {
      if (into.children[i] !== c) into.insertBefore(c, into.children[i] ?? null);
    });
  };
  const pastName = h("summary");
  const pastMore = press("More", () => ((earlierMost += EARLIER), draw()));
  const past = h("details", { class: "agt-closed" }, pastName);
  past.addEventListener("toggle", () => {
    if (past.open === earlierOpen) return;
    earlierOpen = past.open;
    draw();
  });

  const draw = () => {
    const cards = all();
    changed(waiting(cards));
    if (!on) return;
    const names = projects(cards);
    const chosen = names.includes(only.value) ? only.value : "";
    if (names.join("\n") !== [...only.options].slice(1).map((o) => o.value).join("\n") || !only.options.length) only.replaceChildren(h("option", { value: "" }, "All projects"), ...names.map((n) => h("option", { value: n }, visible(n))));
    only.value = chosen;
    const { now, earlier } = piles(cards, by.value as By, chosen);
    const out: HTMLElement[] = [];
    for (const p of now) {
      if (p.title) out.push(h("h2", null, visible(p.title)));
      out.push(...p.cards.map(kept));
    }
    if (!now.length) out.push(h("div", { class: "agt-none" }, h("p", null, "No news."), h("p", { class: "agt-dim" }, "Your sessions tell you here what they have finished or found out, and what went wrong.")));
    if (earlier.length) {
      const some = earlierOpen ? earlier.slice(0, earlierMost).map(kept) : [];
      pastName.textContent = `Earlier (${earlier.length})`;
      fill(past, [pastName, ...some, ...(earlierOpen && earlier.length > earlierMost ? [pastMore] : [])]);
      out.push(past);
    }
    const problems = [...places].filter(([, p]) => p.problem).map(([id, p]) => (id === "local" ? p.problem! : machineName(id) + ": " + p.problem));
    if (wrong.textContent !== problems.join(" ")) wrong.textContent = problems.join(" ");
    fill(list, out);
    for (const [k, d] of drawn) {
      if (d.el.isConnected || !el.isConnected) continue;
      sight.unobserve(d.el);
      drawn.delete(k);
    }
    still();
  };

  // ---------------------------------------------------------------- what was seen

  const inSight = new Map<string, number>();
  const sight = new IntersectionObserver(
    (all) => {
      for (const e of all) {
        const key = (e.target as HTMLElement).dataset.key!;
        // Of one that is higher than the page, as much as fits.
        const much = e.isIntersecting && (e.intersectionRatio >= 0.6 || e.intersectionRect.height >= (e.rootBounds?.height ?? Infinity) * 0.6);
        if (!much) inSight.delete(key);
        else if (!inSight.has(key)) inSight.set(key, Date.now());
      }
    },
    { root: list, threshold: [0, 0.2, 0.4, 0.6] },
  );
  const saw = () => {
    if (!on || document.hidden || !document.hasFocus()) {
      for (const k of inSight.keys()) inSight.set(k, Date.now());
      return;
    }
    const now = Date.now();
    for (const [machine, p] of places) {
      const seen = p.all.filter((c) => !c.seen && now - (inSight.get(keyOf(c)) ?? now) >= SEEN_MS);
      if (!seen.length) continue;
      for (const c of seen) {
        fresh.add(keyOf(c));
        c.seen = true;
      }
      api.newsSeen(machine, seen.map(({ uid, at }) => ({ uid, at }))).catch((e: unknown) => void api.log("error", "news: " + errText(e)));
      changed(waiting(all()));
    }
  };

  // ---------------------------------------------------------------- where it comes from

  const lookNow = async (machine: string, p: Place): Promise<void> => {
    p.next = Date.now() + LOOK_MS;
    try {
      const got = await api.newsShow(machine, p.rev);
      p.rev = got.rev;
      p.problem = got.problem;
      if (got.all) p.all = got.all.map((c) => ({ ...c, machine }));
    } catch (e) {
      // One that is away keeps what it last said. An older one has no news to tell, which is no trouble.
      if (machine === "local") p.problem = errText(e);
      else p.next = Date.now() + LATER_MS;
    }
    for (const c of p.all) if (!c.seen) fresh.add(keyOf(c));
    draw();
  };
  const look = (machine: string): Promise<void> => {
    const p: Place = places.get(machine) ?? { all: [], rev: null, problem: null, next: 0, look: inTurn(() => lookNow(machine, p)) };
    places.set(machine, p);
    return p.look();
  };
  const round = async () => {
    if (document.hidden) return;
    const machines = (await api.listMachines()).filter((m) => m.kind !== "ssh").map((m) => m.id);
    for (const id of places.keys()) if (!machines.includes(id)) places.delete(id);
    for (const id of machines) if (Date.now() >= (places.get(id)?.next ?? 0)) void look(id);
  };
  const quiet = () => void round().catch((e: unknown) => void api.log("error", "news: " + errText(e)));

  by.addEventListener("change", () => {
    localStorage.setItem(LS_BY, by.value);
    draw();
  });
  only.addEventListener("change", draw);
  void listen("tether://news", () => void look("local")).catch((e: unknown) => void api.log("error", "listen news: " + errText(e)));
  window.setInterval(quiet, TICK_MS);
  let ticks = 0;
  quiet();
  return {
    el,
    shown(is) {
      on = is;
      window.clearInterval(ticks);
      if (is) {
        ticks = window.setInterval(saw, 500);
        draw();
        void look("local");
      } else {
        const open = all().filter((c) => !c.seen);
        fresh.clear();
        for (const c of open) fresh.add(keyOf(c));
      }
    },
    focus: () => list.focus({ preventScroll: true }),
  };
}
