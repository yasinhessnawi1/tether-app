// The top bar says whom the person talks to, before they type: the session in front, or the host of the web page.
// Only what changed is written, for ten sessions that work say something all the time.
import type { SessionInfo } from "../api";
import { keyText } from "../commands";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { IS_MAC } from "../platform";
import { claudeCodeUrl } from "../remote/pure";
import type { Front } from "../terminal/tabs";
import { icon, setSign, sign } from "../ui/icons";
import { openMenu } from "../ui/menu";
import { LEVELS, PLACES, byAge, isHere, needText, newsText, nextNeed, nextOf, pageSays, stateWord, type Control, type Here } from "./bar";

export interface About {
  account: string;
  machine: string;
  /** The folder, whole and as it is written for the person. */
  path: string;
  shown: string;
  /** Remote Control of it is on. */
  remote: { session: SessionInfo; bridge: string } | null;
}

export interface TopHost {
  /** What is in front among the tabs. */
  front(): Front | null;
  /** What is known of the session in this tab. */
  about(key: string): About | null;
  /** What was in front before, by its name; null when there is nothing. */
  back(): string | null;
  goBack(): void;
  /** How "Needs you" may know what is in front. */
  here(): Here;
  /** Who needs the person, the most urgent first, and the terminal of each here. */
  waiting(): { key: string; tab: string | null; at: number; kind: string; open(): void }[];
  /** Tabs that stopped, rang or have news, and were not looked at since. */
  news(): { key: string; title: string; finished: boolean }[];
  goTo(key: string): void;
  /** The person sees the tab in front now. */
  seen(): boolean;
}

/** The time in words goes on. */
const TICK_MS = 15_000;

const put = (el: Element, text: string) => {
  if (el.textContent !== text) el.textContent = text;
};
const say = (el: HTMLElement, title: string, name: string) => {
  if (el.title !== title) el.title = title;
  if (el.getAttribute("aria-label") !== name) el.setAttribute("aria-label", name);
};
export const level = (el: HTMLElement, what: Control) => void (el.dataset.agent = LEVELS[what]);

export function mountTop(here: HTMLElement, counts: HTMLElement, ctx: AppCtx, host: TopHost): { look(): void; /** To the one that has waited longest, and with the next press to the one after it. */ nextNeed(): void } {
  const back = h("button", { class: "icon-btn top-back", type: "button" }, icon("back"));
  level(back, "back");
  // Not disabled: a button that has the keyboard would lose it.
  back.addEventListener("click", () => back.getAttribute("aria-disabled") !== "true" && host.goBack());

  const mark = sign("closed");
  const title = h("span", { class: "top-title" });
  const state = h("span", { class: "top-state" });
  const link = h("button", { class: "icon-btn top-remote", type: "button", title: "Remote Control is on: its page on claude.ai", "aria-label": "Remote Control", "aria-haspopup": "menu" }, icon("link"));
  level(link, "remote");
  const account = h("span");
  const machine = h("span");
  const folder = h("button", { class: "top-folder", type: "button" });
  level(folder, "folder");
  // What does not fit goes to a line that is cut off: the folder first, then the machine, then the account.
  const about = h("div", { class: "top-about" }, account, machine, folder);
  // The keyboard brings the folder into sight. It goes back when that leaves.
  about.addEventListener("focusout", () => (about.scrollTop = 0));
  const hostname = h("bdi", { dir: "ltr" });
  const where = h("span", { class: "top-host" }, hostname);
  const moved = h("span", { class: "top-moved" });
  here.append(back, mark, title, state, link, about, where, moved);

  const count = (what: Control, of: "done" | "needs") => {
    const n = h("span", { class: "top-n" });
    const word = h("span", { class: "top-word" });
    const el = h("button", { class: "top-count top-" + what, type: "button", hidden: true }, sign(of), h("span", null, n, word));
    level(el, what);
    counts.append(el);
    return (many: number, text: string, hint: string) => {
      el.hidden = !many;
      if (!many) return;
      put(n, String(many));
      put(word, text.slice(String(many).length));
      say(el, hint, text);
    };
  };
  const showNews = count("finished", "done");
  const showNeed = count("needs-you", "needs");

  let now: About | null = null;
  const inFront = () => {
    const f = host.front();
    return f?.kind === "tab" ? f : null;
  };

  const copy = (text: string, done: string) =>
    void navigator.clipboard.writeText(text).then(
      () => ctx.toast(done),
      (e: unknown) => ctx.toast("Could not copy: " + String(e), "error"),
    );
  folder.addEventListener("click", () => now && copy(now.path, "Copied the path of the folder"));
  link.addEventListener("click", () => {
    const r = now?.remote;
    if (!r) return;
    const url = claudeCodeUrl(r.bridge);
    const at = link.getBoundingClientRect();
    openMenu(
      at.left,
      at.bottom + 4,
      [
        { facts: [{ name: "Address", text: url, private: true }] },
        { label: "Copy link", agent: LEVELS["remote-copy"], action: () => copy(url, "Copied the claude.ai link") },
        { label: "Open in a tab", action: () => ctx.emit("remote-open", { session: r.session, bridgeSessionId: r.bridge }) },
      ],
      LEVELS.remote,
    );
  });
  /** Where the last press led, and from where. */
  let went: { key: string; from: string } | null = null;
  const goNext = () => {
    const at = host.here();
    const from = JSON.stringify(at);
    const to = nextNeed(byAge(host.waiting()), at, went?.from === from ? went.key : null);
    went = to && { key: to.key, from };
    if (to) to.open();
    else ctx.toast("Nothing needs you now");
  };
  counts.querySelector(".top-needs-you")!.addEventListener("click", goNext);
  counts.querySelector(".top-finished")!.addEventListener("click", () => {
    const to = nextOf(host.news().map((n) => n.key), inFront()?.key ?? null);
    if (to !== null) host.goTo(to);
  });

  const draw = () => {
    const f = host.front();
    const tab = f?.kind === "tab" ? f : null;
    const page = f?.kind === "page" ? pageSays(f.page, f.opened) : null;
    now = tab && host.about(tab.key);

    const before = host.back();
    back.setAttribute("aria-disabled", String(before === null));
    if (before === null) say(back, "Nothing to go back to", "Back");
    else say(back, `Back to ${before} (${keyText("back", IS_MAC)})`, "Back to " + before);

    here.dataset.kind = f?.kind ?? "none";
    setSign(mark, tab ? tab.sign : page ? "page" : "closed");
    put(title, tab ? tab.title : page ? "Web page" : f?.kind === "place" ? PLACES[f.name] : "No session open");
    put(state, tab ? stateWord(tab.sign, tab) : "");
    state.classList.toggle("is-asking", tab?.sign === "needs");
    link.hidden = !now?.remote;
    put(account, now?.account ?? "");
    put(machine, now?.machine ?? "");
    put(folder, now?.shown ?? "");
    if (now) say(folder, now.path + "\nClick to copy it", "Copy the path " + now.path);
    put(hostname, page?.host ?? "");
    put(moved, page?.more ?? "");
    const whole = (tab ? [tab.title, now?.account, now?.machine, now?.path] : [page?.host, page?.more]).filter(Boolean).join("\n");
    if (here.title !== whole) here.title = whole;

    const inSight = host.seen() ? host.here() : null;
    const waits = host.waiting().filter((w) => !inSight || !isHere(w, inSight)).length;
    showNeed(waits, needText(waits), `Go to the next one that needs you (${keyText("needs-you", IS_MAC)})`);
    const news = host.news();
    showNews(news.length, newsText(news.length, news.filter((n) => n.finished).length), "Not looked at yet:\n" + news.map((n) => n.title).join("\n"));
  };

  let timer = 0;
  const look = () => {
    timer ||= window.setTimeout(() => {
      timer = 0;
      draw();
    }, 0);
  };
  for (const ev of ["front-says", "needs-you", "tab-says", "tab-front", "page-active", "page-url", "active-session"] as const) ctx.on(ev, look);
  for (const ev of ["focus", "blur"]) window.addEventListener(ev, look);
  window.setInterval(() => document.visibilityState === "visible" && look(), TICK_MS);
  draw();
  return { look, nextNeed: goNext };
}
