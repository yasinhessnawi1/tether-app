// The same few buttons at every message, in the page of a session and in the talk with a persona: reply to
// it, copy it, hear it. And the same ones at a piece of text that the person marks.
import "./say.css";
import { h } from "../dom";
import { languageOf, spoken, type Said } from "./pure";

export interface SayHands {
  reply(s: Said): void;
  copy(text: string): void;
  failed(e: unknown): void;
}

let stopNow: (() => void) | null = null;

/** Also when the person begins to speak, or the page goes. */
export const hush = (): void => stopNow?.();

/** Reads it with a voice of this computer. `over` comes once, when it has ended or was stopped. */
export function readAloud(words: string, over: () => void): void {
  hush();
  const synth = window.speechSynthesis;
  const all = spoken(words);
  if (!synth || !all.length) {
    over();
    throw new Error(synth ? "There is nothing in it to read." : "This computer has no voice that Tether can use.");
  }
  const lang = languageOf(words);
  // Only one that speaks here: the others send the words away.
  const voice = synth.getVoices().filter((v) => v.localService && (v.lang.startsWith(lang) || (lang === "nb" && v.lang.startsWith("no")))).sort((a, b) => Number(b.default) - Number(a.default))[0];
  let done = false;
  const end = () => {
    if (done) return;
    done = true;
    if (stopNow === stop) stopNow = null;
    over();
  };
  const stop = () => {
    end();
    synth.cancel();
  };
  stopNow = stop;
  all.forEach((text, i) => {
    const u = new SpeechSynthesisUtterance(text);
    u.lang = voice?.lang ?? (lang === "nb" ? "nb-NO" : "en-US");
    if (voice) u.voice = voice;
    u.onerror = end;
    if (i === all.length - 1) u.onend = end;
    synth.speak(u);
  });
}

function small(label: string, title: string, run: (b: HTMLButtonElement) => void): HTMLButtonElement {
  const b = h("button", { class: "tk-quiet", type: "button", title }, label);
  // A press leaves marked what is marked.
  b.addEventListener("mousedown", (e) => e.preventDefault());
  b.addEventListener("click", (e) => {
    e.preventDefault();
    run(b);
  });
  return b;
}

/** `said` is asked when a button is pressed. */
function buttons(mine: boolean, said: () => Said | null, hands: SayHands, reply = true): HTMLElement[] {
  const words = (then: (s: Said) => void) => () => {
    const s = said();
    if (s?.words.trim()) then(s);
  };
  const aloud = small("Read aloud", "Hear it in this computer's voice", (b) => {
    if (b.dataset.reads) return hush();
    words((s) => {
      b.dataset.reads = "1";
      b.textContent = "Stop reading";
      try {
        readAloud(s.words, () => {
          delete b.dataset.reads;
          b.textContent = "Read aloud";
        });
      } catch (e) {
        hands.failed(e);
      }
    })();
  });
  return [
    ...(reply ? [small(mine ? "Add more" : "Reply", mine ? "Add more to this message of yours" : "Reply to this message", words(hands.reply))] : []),
    small("Copy", "Copy this text", words((s) => hands.copy(s.words))),
    aloud,
  ];
}

/** The buttons under a message. The element they stand in is the message, for `marked`. */
export const under = (said: Omit<Said, "part" | "words"> & { words: () => string }, hands: SayHands): HTMLElement =>
  h("div", { class: "say-under", "data-mine": String(said.mine), "data-at": String(said.at), "data-n": String(said.n ?? 0) }, buttons(said.mine, () => ({ mine: said.mine, at: said.at, n: said.n, words: said.words(), part: false }), hands));

/** What of a message is no word of it. */
const AROUND = ".say-under, time, button:not(.psn-ref)";

/** The message that an end of what is marked stands in. */
const messageAt = (n: Node | null, host: HTMLElement): HTMLElement | null => {
  for (let el = n instanceof Element ? n : (n?.parentElement ?? null); el && el !== host; el = el.parentElement) if (el.querySelector(":scope > .say-under")) return el as HTMLElement;
  return null;
};

/** The same buttons at words that the person marks in `host`. Gives what takes them away. */
export function marked(host: HTMLElement, hands: SayHands): () => void {
  const bar = h("div", { class: "say-marked", role: "toolbar", "aria-label": "For the marked text", hidden: true });
  document.body.append(bar);
  let now: Said | null = null;
  let as = "";
  let down = false;
  const shut = () => {
    bar.hidden = true;
    as = "";
  };
  const look = () => {
    const sel = document.getSelection();
    const around = host.getBoundingClientRect();
    if (!around.width) {
      // Another tab is in front.
      if (bar.querySelector("[data-reads]")) hush();
      return shut();
    }
    // While it reads, the button that stops it stays.
    if (bar.querySelector("[data-reads]") && !bar.hidden) return;
    if (!sel || sel.isCollapsed || !sel.rangeCount || !host.isConnected || !host.contains(sel.anchorNode) || !host.contains(sel.focusNode)) return shut();
    const words = sel.toString().trim();
    if (!words) return shut();
    const from = messageAt(sel.anchorNode, host);
    const one = from && from === messageAt(sel.focusNode, host) ? from.querySelector<HTMLElement>(":scope > .say-under")! : null;
    now = { mine: one?.dataset.mine === "true", at: Number(one?.dataset.at ?? 0), n: Number(one?.dataset.n ?? 0), words, part: true };
    const is = JSON.stringify([!!one, now]);
    if (is !== as) {
      // Of two messages at once there is none to reply to.
      bar.replaceChildren(...buttons(now.mine, () => now, { ...hands, reply: (s) => (sel.removeAllRanges(), shut(), hands.reply(s)) }, !!one));
      as = is;
    }
    bar.hidden = false;
    const all = [...sel.getRangeAt(0).getClientRects()].filter((r) => r.width > 0);
    const at = all[all.length - 1] ?? sel.getRangeAt(0).getBoundingClientRect();
    if (at.bottom < around.top || at.top > around.bottom) return void (bar.hidden = true);
    const left = Math.min(Math.max(at.left, around.left + 8), around.right - bar.offsetWidth - 8);
    const below = at.bottom + 6;
    bar.style.left = `${Math.max(8, left)}px`;
    bar.style.top = `${below + bar.offsetHeight < around.bottom ? below : Math.max(around.top, at.top - bar.offsetHeight - 6)}px`;
  };
  const changed = () => void (down || look());
  const press = (e: PointerEvent) => {
    if (bar.contains(e.target as Node)) return;
    down = true;
    if (bar.querySelector("[data-reads]")) hush();
  };
  const up = () => {
    if (!down) return;
    down = false;
    // What a click has marked is known a moment later.
    window.setTimeout(look);
  };
  const key = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || bar.hidden || e.isComposing) return;
    e.preventDefault();
    e.stopPropagation();
    hush();
    document.getSelection()?.removeAllRanges();
    shut();
  };
  document.addEventListener("selectionchange", changed);
  document.addEventListener("pointerdown", press, true);
  document.addEventListener("pointerup", up, true);
  document.addEventListener("pointercancel", up, true);
  document.addEventListener("keydown", key, true);
  host.addEventListener("scroll", changed, true);
  const sizes = new ResizeObserver(changed);
  sizes.observe(host);
  return () => {
    document.removeEventListener("selectionchange", changed);
    document.removeEventListener("pointerdown", press, true);
    document.removeEventListener("pointerup", up, true);
    document.removeEventListener("pointercancel", up, true);
    document.removeEventListener("keydown", key, true);
    host.removeEventListener("scroll", changed, true);
    sizes.disconnect();
    if (bar.querySelector("[data-reads]")) hush();
    bar.remove();
  };
}

/** The words of a message as it is shown. */
export function shownWords(el: HTMLElement): string {
  const copy = el.cloneNode(true) as HTMLElement;
  copy.querySelectorAll(AROUND).forEach((x) => x.remove());
  // Only what stands in the page has lines.
  copy.className += " say-away";
  el.parentElement?.append(copy);
  const words = copy.innerText;
  copy.remove();
  return words.trim();
}

/** What is quoted, above the field or in a message. */
export const quoteView = (mine: boolean, on: string, words: string): HTMLElement =>
  h("blockquote", { class: "say-quote" }, h("b", null, (mine ? "More to your message" : "Reply to") + (on ? (mine ? " of " : " what was said ") + on : "")), h("span", null, words));
