// The one place for what Tether says: a line that is always there, and behind it the last messages.
import "./messages.css";
import { h } from "../dom";
import { openModal, sayInDialog, type Modal } from "../sessions/modal";
import { icon, sign } from "./icons";
import { Messages, type Kind, type Message, type Notice } from "./messages-pure";
import { onlyStill } from "./still";

/** While somebody reads it, a note stays this much longer, again and again. */
const READING_MS = 1000;

export interface MessageLine {
  /** `seen`: called when the person has closed it. */
  say(text: string, kind?: Kind, seen?: () => void): void;
  /** What a page or a session says: its words stand in quotes in `text`. `from` is its one place in the list. */
  heard(from: string, text: string): void;
  notice(id: string, what: Omit<Notice, "id"> | null): void;
  /** From before the window was open: in the list only. */
  earlier(text: string, at: number): void;
  /** For steps that wait for a word: where the messages are, and Tether's own since then. */
  mark(): number;
  since(mark: number): string[];
  /** A smoke run: as if nothing had been said. */
  empty(): void;
}

export function mountMessages(el: HTMLElement): MessageLine {
  const all = new Messages();
  const text = h("span", { class: "msg-text" });
  const open = h("button", { class: "msg-open", type: "button" });
  el.classList.add("msg");
  // The person's alone: a session reads what stands here, and presses nothing.
  el.dataset.agent = "never";
  el.append(open);
  // A click here takes the keyboard from nobody.
  el.addEventListener("mousedown", (e) => e.preventDefault());
  const aloud = (role: string) => document.body.appendChild(h("div", { class: "msg-aloud", role }));
  const [status, alert] = [aloud("status"), aloud("alert")];
  let button: HTMLButtonElement | null = null;
  let about = "";
  let timer = 0;
  let list: { modal: Modal; el: HTMLElement; stand: () => void } | null = null;

  const again = (ms: number) => {
    window.clearTimeout(timer);
    timer = window.setTimeout(() => (el.matches(":hover") || el.contains(document.activeElement) ? again(READING_MS) : draw()), ms);
  };
  const close = (m: Message) => {
    const had = el.contains(document.activeElement);
    all.close(m);
    draw();
    if (had && !el.contains(document.activeElement)) open.focus();
  };
  const noticeButton = (n: Notice) => {
    const b = h("button", { class: "ses-btn ses-small msg-do", type: "button", title: n.title ?? "" }, n.button);
    b.addEventListener("click", (e) => all.notices.find((x) => x.id === n.id)?.act(e));
    return b;
  };
  const closeButton = (m: Message) => {
    const b = h("button", { class: "msg-do msg-x", type: "button", title: "Close", "aria-label": "Close this message" }, icon("x"));
    b.addEventListener("click", () => close(m));
    return b;
  };

  const draw = (): void => {
    window.clearTimeout(timer);
    if (list) all.read();
    const now = Date.now();
    const { message: m, notice, more, until } = all.line(now, !document.hidden);
    if (until !== null) again(until - now);
    const words = m?.text ?? notice?.text ?? "Messages";
    el.classList.toggle("is-said", !!(m || notice));
    el.classList.toggle("is-error", !!m?.stands);
    text.textContent = words;
    // What another session has said is not read by the one that looks.
    text.classList.toggle("toast", !!m && m.from === null);
    open.title = m || notice ? words : "The last messages";
    open.setAttribute("aria-label", (m || notice ? words + ". " : "") + "Messages" + (more ? `, ${more} more` : ""));
    open.replaceChildren(
      ...(m?.stands ? [sign("error")] : !m && notice?.urgent ? [sign("needs")] : []),
      text,
      ...(m && m.times > 1 ? [h("span", { class: "msg-times" }, m.times + " times")] : []),
      ...(more ? [h("span", { class: "msg-more" }, String(more))] : []),
    );
    // Only for another message or notice: the button that stands goes on standing.
    const next = m?.stands ? "message " + m.n : !m && notice ? "notice " + notice.id : "";
    if (next !== about) {
      about = next;
      button?.remove();
      button = m?.stands ? closeButton(m) : !m && notice ? noticeButton(notice) : null;
      if (button) {
        button.dataset.about = about;
        el.append(button);
      }
    }
    if (button && !m && notice) {
      button.textContent = notice.button;
      button.title = notice.title ?? "";
      button.disabled = !!notice.disabled;
    }
    stand();
    drawList();
  };

  const row = (m: Message): HTMLElement => {
    const said = [new Date(m.at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }), m.times > 1 && m.times + " times"].filter(Boolean).join(" · ");
    const b = m.stands ? h("button", { class: "ses-btn ses-small", type: "button", dataset: { about: "message " + m.n } }, "Close") : null;
    b?.addEventListener("click", () => close(m));
    return h("div", { class: "msg-row", dataset: { n: String(m.n) } }, sign(m.kind === "error" ? "error" : "closed"), h("div", null, m.text), h("span", { class: "msg-times" }, said), b);
  };
  const drawList = (): void => {
    if (!list) return;
    const rows = [
      ...all.notices.map((n) => {
        const b = noticeButton(n);
        b.disabled = !!n.disabled;
        b.dataset.about = "notice " + n.id;
        return h("div", { class: "msg-row" }, sign(n.urgent ? "needs" : "closed"), h("div", null, n.text), b);
      }),
      ...[...all.all].reverse().map(row),
    ];
    const had = (document.activeElement as HTMLElement | null)?.dataset?.about;
    list.el.replaceChildren(...(rows.length ? rows : [h("div", { class: "ses-hint" }, "Nothing has been said since Tether was opened.")]));
    if (had) (list.el.querySelector<HTMLElement>(`[data-about="${had}"]`) ?? list.modal.root.querySelector<HTMLElement>(".ses-modal"))?.focus();
    list.stand();
  };
  open.addEventListener("click", () => {
    if (list) return;
    const first = all.line(Date.now()).message;
    const modal = openModal({ title: "Messages", width: 560, agent: "never", onClose: () => ((list = null), draw()) });
    const body = h("div", { class: "msg-list" });
    modal.body.append(body);
    list = { modal, el: body, stand: onlyStill(body, "button", (b) => b.dataset.about ?? "") };
    draw();
    if (first) body.querySelector(`[data-n="${first.n}"]`)?.scrollIntoView({ block: "nearest" });
  });
  const stand = onlyStill(el, ".msg-do", (b) => b.dataset.about ?? "");

  const tell = (words: string, kind: Kind) => {
    const at = kind === "error" ? alert : status;
    // The same words again are heard again.
    at.textContent = "";
    window.setTimeout(() => (at.textContent = words), 50);
  };
  document.addEventListener("visibilitychange", draw);
  draw();

  return {
    say(words, kind = "info", seen) {
      all.add(words, Date.now(), { kind, seen });
      draw();
      tell(words, kind);
      if (kind !== "info") sayInDialog(words, kind === "error");
    },
    heard(from, words) {
      all.add(words, Date.now(), { from });
      draw();
      tell(words, "info");
    },
    notice(id, what) {
      const had = all.notices.find((n) => n.id === id);
      if (!what && !had) return;
      all.notice(id, what);
      draw();
      if (what && what.text !== had?.text) tell(what.text, "info");
    },
    earlier(words, at) {
      all.add(words, at).shown = true;
      draw();
    },
    mark: () => all.mark(),
    since: (mark) => all.since(mark),
    empty() {
      for (const m of all.all) m.stands = false;
      all.all.length = 0;
      draw();
    },
  };
}
