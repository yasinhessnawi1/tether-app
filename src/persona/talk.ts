import { api, type PersonaEvent, type PersonaPart, type PersonaReply, type PersonaShown, type PersonaTurn } from "../api";
import { basename, clear, h, slashes } from "../dom";
import { hush, marked, quoteView, shownWords, under, type SayHands } from "../say";
import type { Said } from "../say/pure";
import { DROPPED, type Dropped } from "../terminal/term";
import { visible } from "../unseen";
import { errText } from "../viewer/ui";
import { calmButton } from "./button";
import { quiet } from "./parts";
import { dayKey, dayLine, emptyLine, fromLine, goneLine, hintLine, isForgotten, keyDoes, notedAt, partsOf, repliedTo, textOf, timeOf, tooLong, turnActs, turnLine, type Block } from "./pure";
import { blockOf, pastedBlock, urlOf } from "./shown";
import type { Look } from "./words";

/** So many messages at once. */
const COUNT = 30;
/** So near the end it stays at the end. */
const NEAR = 60;

export interface TalkActs {
  id: string;
  open(ref: string): void;
  /** The person begins to write. False: nothing was tried, so the next letter may ask again. */
  wake(): boolean;
  /** Puts the switch on. */
  on(): void;
  /** A message changed, so what it does may have changed too. */
  changed(e: PersonaEvent): void;
  failed(e: unknown): void;
  /** Takes back what it noted. */
  undo(note: string): void;
  /** The person chooses files. */
  files(): Promise<string[]>;
  /** A step in the field went well, so what was said of the one before is over. */
  went(): void;
}

export interface Talk {
  el: HTMLElement;
  update(s: PersonaShown): void;
  /** It thinks: Escape stops it. */
  thinks(on: boolean): void;
  focus(): void;
  /** Something stands in the field that was not sent. */
  draft(): boolean;
  /** The file of the talk was put right: what stands here is read anew. */
  again(): void;
}

/** What makes an answer out of its words. It is large, so it comes with the first talk and not with the window. */
export const words = () => import("./words");
type Words = Awaited<ReturnType<typeof words>>;

/** The talk and the field below it. An answer may repeat what a session said, so it is foreign text: `words.ts` makes it safe. */
export function mountTalk(acts: TalkActs): Talk {
  let shown: PersonaShown | null = null;
  let thinks = false;
  const turns = new Map<number, PersonaTurn>();
  const rows = new Map<number, HTMLElement>();
  const days = new Map<string, HTMLDetailsElement>();
  /** Days that the person opened or closed. */
  const folded = new Map<string, boolean>();
  let loaded = false;
  let early: PersonaEvent[] = [];

  const older = h("button", { class: "tk-quiet psn-older", type: "button", hidden: true, onClick: () => void more() }, "Show older messages");
  const list = h("div", { class: "psn-turns tk-col" });
  const none = h("p", { class: "psn-dim psn-none" });
  /** Only whole answers are read aloud, not each line as it comes. */
  const aloud = h("div", { class: "psn-aloud", "aria-live": "polite" });
  const scroll = h("div", { class: "psn-scroll tk-page", tabIndex: 0, role: "log", "aria-live": "off", "aria-label": "The talk" }, older, none, list);

  const atEnd = () => scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight < NEAR;
  const toEnd = () => (scroll.scrollTop = scroll.scrollHeight);
  const run = (what: Promise<unknown>) => void what.then(acts.went, acts.failed);

  // ---------------------------------------------------------------- one message

  let made: Words | null = null;
  const look = (t: PersonaTurn): Look => {
    const l = { known: shown?.places ?? {}, where: shown && made ? made.whereOf(shown.overview) : {} };
    // What is being written now is about now.
    return t.live !== null || !t.answer ? { ...l, at: 0, since: 0 } : { ...l, at: t.answer.at, since: shown?.since ?? Infinity, then: t.answer.names };
  };

  /** What is there already stays, so a button does not change under the pointer while the answer grows. */
  const fill = (el: Element, t: PersonaTurn) => {
    const text = t.live ?? t.answer?.text ?? "";
    el.classList.toggle("is-plain", !made);
    if (made) made.fill(el, text, look(t), t.live !== null);
    else el.textContent = text;
  };

  const say: SayHands = {
    reply: (s) => {
      reply = s;
      drawBlocks();
      field.focus();
      writes();
    },
    copy: (text) => void api.clipboardWrite(text).catch(acts.failed),
    failed: acts.failed,
  };

  /** What this message is a reply to. */
  const repliedView = (r: PersonaReply): HTMLElement => {
    const t = turns.get(r.n);
    return quoteView(r.mine, timeOf(r.at, Date.now()), repliedTo(r, t) ?? (t ? "That message was forgotten." : "An earlier message."));
  };

  const answer = (t: PersonaTurn, was: HTMLElement | null): HTMLElement | false => {
    if (t.live === null && !t.answer) return false;
    const el = was ?? h("div", { class: "psn-answer tk-words" });
    fill(el, t);
    return h("div", { class: "psn-say" }, el, t.live === null && under({ mine: false, at: t.at, n: t.n, words: () => shownWords(el) }, say));
  };

  /** What it noted at this message. The sentence of the person comes first: the rest is only what it made of that. */
  const fillNoted = (el: Element, n: number) => {
    const all = notedAt(shown?.notes ?? [], n);
    const as = JSON.stringify(all);
    if ((el as HTMLElement).dataset.is === as) return;
    (el as HTMLElement).dataset.is = as;
    el.replaceChildren(...all.map((x) => h("div", { class: "psn-became" }, h("span", null, `Noted: “${x.quote}” ${shown?.name || "It"} took from it: ${x.text}`), quiet(calmButton("Undo", () => acts.undo(x.id))))));
  };

  const noted = (n: number): HTMLElement => {
    const el = h("div", { class: "psn-noted" });
    fillNoted(el, n);
    return el;
  };

  /** Small, and at a press as large as there is room. */
  const picture = (name: string): HTMLElement => {
    const img = h("img", { alt: "The picture you showed" });
    const el = h("button", { class: "psn-picture", type: "button", title: "Larger or smaller", "aria-expanded": "false" }, img);
    el.addEventListener("click", () => el.setAttribute("aria-expanded", String(el.classList.toggle("is-large"))));
    api.personaPicture(acts.id, name).then((data) => (img.src = urlOf(data)), (e) => el.replaceWith(h("div", { class: "psn-dim" }, errText(e))));
    return el;
  };

  const row = (t: PersonaTurn, was: HTMLElement | null): HTMLElement => {
    const now = Date.now();
    if (isForgotten(t)) return h("article", { class: "psn-turn is-forgotten", "data-n": t.n }, h("div", { class: "psn-dim" }, goneLine(t, now)));
    const from = fromLine(t);
    const line = turnLine(t, now);
    const { back, send } = turnActs(t);
    const parts = t.parts.map((p, i) => {
      if ("typed" in p) return h("div", { class: "psn-typed" }, p.typed);
      if ("picture" in p) return picture(p.picture);
      if ("reply" in p) return repliedView(p.reply);
      const lines = p.pasted.split("\n").length;
      return h(
        "details",
        { class: "psn-pasted" },
        h("summary", null, `${t.speaker === "owner" ? "Pasted" : "It says"}, ${lines} ${lines === 1 ? "line" : "lines"}: `, h("span", { class: "psn-dim" }, p.pasted.trim().split("\n")[0].slice(0, 80))),
        h("pre", null, p.pasted),
        t.speaker === "owner" && quiet(calmButton("These are my words", () => run(api.personaWords(acts.id, t.n, i)))),
      );
    });
    return h(
      "article",
      { class: `psn-turn is-${t.speaker} is-${t.state}`, "data-n": t.n },
      t.moved.map((m) => h("div", { class: "psn-dim psn-moved" }, m)),
      // What the person said looks as on the page of a session. What Tether asked is no message of theirs.
      h("div", { class: "psn-said" + (t.speaker === "tether" ? "" : " tk-said") }, h("time", { title: new Date(t.at).toLocaleString() }, timeOf(t.at, now)), from && h("div", { class: "psn-dim" }, from), t.speaker !== "tether" && parts, t.speaker === "owner" && under({ mine: true, at: t.at, n: t.n, words: () => t.parts.map(textOf).filter(Boolean).join("\n") }, say)),
      answer(t, was),
      (line !== null || back !== null) &&
        h("div", { class: "psn-became" }, line !== null && h("span", null, line), send !== null && calmButton(send, () => run(api.personaSend(acts.id, t.n))), back !== null && quiet(calmButton(back, () => run(api.personaUnsay(acts.id, t.n))))),
      noted(t.n),
    );
  };

  const day = (at: number): HTMLElement => {
    const key = dayKey(at);
    let d = days.get(key);
    if (!d) {
      d = h("details", { class: "psn-day" }, h("summary", null));
      const own = d;
      own.querySelector("summary")!.addEventListener("click", () => folded.set(key, !own.open));
      days.set(key, own);
      // In their order, also when older ones come later.
      const after = [...days.keys()].filter((k) => k > key).sort()[0];
      list.insertBefore(own, after ? days.get(after)! : null);
    }
    return d;
  };

  /** Only the last day stands open by itself. */
  const drawDays = () => {
    const last = [...days.keys()].sort().pop();
    for (const [key, d] of days) {
      const n = d.children.length - 1;
      if (!n) {
        d.remove();
        days.delete(key);
        continue;
      }
      d.open = folded.get(key) ?? key === last;
      const at = turns.get(Number((d.children[1] as HTMLElement).dataset.n))?.at ?? 0;
      const text = `${dayLine(at, Date.now())}, ${n} ${n === 1 ? "message" : "messages"}`;
      const s = d.querySelector("summary")!;
      if (s.textContent !== text) s.textContent = text;
    }
    none.hidden = turns.size > 0;
  };

  const put = (t: PersonaTurn) => {
    turns.set(t.n, t);
    const old = rows.get(t.n);
    const written = old?.querySelector<HTMLElement>(".psn-answer") ?? null;
    const had = written?.contains(document.activeElement) ? (document.activeElement as HTMLElement) : null;
    const el = row(t, written);
    rows.set(t.n, el);
    if (old) {
      // What the person has opened stays open.
      const open = [...old.querySelectorAll("details")].map((d) => d.open);
      el.querySelectorAll("details").forEach((d, i) => (d.open = open[i] ?? false));
      old.replaceWith(el);
      return had?.focus({ preventScroll: true });
    }
    const into = day(t.at);
    const next = [...into.children].slice(1).find((c) => Number((c as HTMLElement).dataset.n) > t.n);
    into.insertBefore(el, next ?? null);
  };

  const hear = (e: PersonaEvent) => {
    if (!loaded) return void early.push(e);
    const stay = atEnd();
    if (e.kind === "turn") {
      const was = turns.get(e.turn.n);
      put(e.turn);
      // What was forgotten is not quoted any more.
      if (was && isForgotten(e.turn) && !isForgotten(was)) for (const t of [...turns.values()]) if (t.parts.some((p) => "reply" in p && p.reply.n === e.turn.n)) put(t);
      drawDays();
      if (e.turn.state === "over" && was?.state !== "over" && e.turn.answer && e.turn.speaker !== "tether") aloud.textContent = made ? made.aloud(e.turn.answer.text, look(e.turn)) : e.turn.answer.text;
    } else if (e.kind === "gone") {
      turns.delete(e.n);
      rows.get(e.n)?.remove();
      rows.delete(e.n);
      drawDays();
    } else if (e.kind === "live") {
      const t = turns.get(e.n);
      if (t) {
        const old = t.live;
        t.live = e.text;
        const el = old === null ? null : rows.get(e.n)?.querySelector(".psn-answer");
        if (el) fill(el, t);
        else put(t);
      }
    }
    if (stay) toEnd();
    acts.changed(e);
  };

  const more = async () => {
    const before = loaded ? Math.min(...turns.keys()) : null;
    older.disabled = true;
    try {
      const [got] = await Promise.all([api.personaTalk(acts.id, before === null || Number.isFinite(before) ? before : null, COUNT), ready]);
      const [height, top] = [scroll.scrollHeight, scroll.scrollTop];
      got.turns.forEach(put);
      drawDays();
      older.hidden = !got.more;
      if (loaded) return void (scroll.scrollTop = top + scroll.scrollHeight - height);
      loaded = true;
      const heard = early;
      early = [];
      heard.forEach(hear);
      toEnd();
    } catch (e) {
      // It can be tried again there.
      older.hidden = false;
      acts.failed(e);
    } finally {
      older.disabled = false;
    }
  };

  // ---------------------------------------------------------------- the field

  let blocks: Block[] = [];
  /** The next message is a reply to this one. */
  let reply: Said | null = null;
  let sending = false;
  /** So many are on their way into the message. */
  let coming = 0;
  /** Writing starts it once. When that fails, the next click or sending tries again, not each key. */
  let woke = false;
  const above = h("div", { class: "psn-blocks" });
  const field = h("textarea", { class: "tk-write psn-write", rows: 1, "aria-label": "Your message", "aria-describedby": "psn-hint" });
  const about = h("select", { class: "tk-quiet psn-about", "aria-label": "About which project" });
  let aboutAs = "";
  const hint = h("span", { class: "tk-faint psn-hint", id: "psn-hint" });
  const send = h("button", { class: "btn btn-primary", type: "button", onClick: () => void go() }, "Send");
  const turnOn = h("button", { class: "btn", type: "button", hidden: true, onClick: () => acts.on() }, "Switch it on");
  const stop = h("button", { class: "btn", type: "button", hidden: true, onClick: () => run(api.personaStop(acts.id)) }, "Stop");
  const addFile = h("button", { class: "tk-quiet", type: "button", title: "Show it pictures or text files. You can also paste or drop them here.", "aria-label": "Add pictures or files" }, "+ File");
  const write = h("div", { class: "tk-foot" }, h("div", { class: "tk-box psn-box" }, h("div", { class: "tk-field-box" }, above, field, h("div", { class: "tk-box-foot" }, hint, turnOn, stop, send)), h("div", { class: "tk-row" }, addFile, about)));

  const fit = () => {
    const parts = partsOf(blocks, field.value);
    const why = tooLong(parts);
    send.disabled = sending || coming > 0 || !parts.length || why !== null || !shown?.on;
    turnOn.hidden = !shown || shown.on;
    const text = why ?? hintLine(!!shown?.on);
    if (hint.textContent !== text) hint.textContent = text;
    field.style.height = "auto";
    field.style.height = Math.min(240, field.scrollHeight) + "px";
  };

  const drawBlocks = () => {
    clear(above);
    if (reply) {
      const { mine, at, words } = reply;
      above.append(h("div", { class: "psn-block psn-to" }, quoteView(mine, timeOf(at, Date.now()), words), h("button", { class: "tk-quiet", type: "button", "aria-label": "Do not reply to it", onClick: () => ((reply = null), drawBlocks(), field.focus()) }, "Remove")));
    }
    blocks.forEach((b, i) => {
      const out = h("button", { class: "tk-quiet", type: "button", "aria-label": "Take this out", onClick: () => ((blocks = blocks.filter((_, k) => k !== i)), drawBlocks(), field.focus()) }, "Remove");
      if (b.picture) return void above.append(h("div", { class: "psn-block" }, h("img", { class: "psn-thumb", src: urlOf(b.picture), alt: "" }), h("div", { class: "psn-what" }, h("b", null, "Picture"), h("span", { class: "psn-dim" }, " " + b.text)), out));
      const lines = b.text.split("\n").length;
      above.append(
        h(
          "div",
          { class: "psn-block" + (b.own ? " is-own" : "") },
          h("div", { class: "psn-what" }, h("b", null, b.own ? "Your words" : "Pasted"), h("span", { class: "psn-dim" }, ` ${lines} ${lines === 1 ? "line" : "lines"}`), h("pre", { tabIndex: 0 }, b.text)),
          !b.own && quiet(calmButton("These are my words", () => ((b.own = true), drawBlocks(), field.focus()))),
          out,
        ),
      );
    });
    fit();
  };

  const writes = () => {
    if (!woke) woke = acts.wake();
  };

  /** Pictures and files, one after the other. One that does not go says why, and the others stay. */
  const take = async (all: [string, () => Promise<Block>][]) => {
    let wrong: string | null = null;
    coming++;
    fit();
    for (const [name, one] of all) {
      try {
        blocks.push(await one());
      } catch (e) {
        wrong = `${visible(name || "The picture")} was not added: ${errText(e)}`;
      }
      drawBlocks();
    }
    coming--;
    fit();
    if (wrong) return acts.failed(wrong);
    acts.went();
    writes();
  };
  const takePaths = (paths: string[]) => void take(paths.map((p) => [basename(p), async () => blockOf(basename(p), await api.personaFile(p))]));
  addFile.addEventListener("click", (e) => e.isTrusted && void acts.files().then((all) => (field.focus(), all.length && takePaths(all)), acts.failed));

  /** Pasted or dropped. It never joins what is typed: nobody could tell afterwards whose words they were. */
  const show = (e: Event, from: DataTransfer | null) => {
    e.preventDefault();
    const text = from?.getData("text/plain") ?? "";
    const files = [...(from?.files ?? [])];
    // With files a file manager puts their names there. A program that gives text and its picture means the text.
    const names = text.split(/\r\n?|\n/).filter(Boolean).map((l) => l.split(/[\\/]/).pop());
    if (files.length && names.every((n) => files.some((f) => f.name === n))) return void take(files.map((f) => [f.name, () => pastedBlock(f)]));
    if (!text.trim()) return acts.failed("There is nothing in it that it could look at or read.");
    blocks.push({ text, own: false });
    drawBlocks();
    acts.went();
    writes();
  };
  field.addEventListener("paste", (e) => show(e, e.clipboardData));
  field.addEventListener("drop", (e) => show(e, e.dataTransfer));
  field.addEventListener("input", (e) => {
    fit();
    if ((e as InputEvent).data) writes();
  });
  field.addEventListener("focus", () => (woke = false));
  field.addEventListener("pointerdown", () => {
    woke = acts.wake();
  });
  field.addEventListener("keydown", (e) => {
    const does = keyDoes(e, thinks);
    if (!does) return;
    e.preventDefault();
    e.stopPropagation();
    if (does === "stop") run(api.personaStop(acts.id));
    else if (!e.repeat) void go();
  });

  const go = async () => {
    const parts = partsOf(blocks, field.value);
    fit();
    if (send.disabled) return;
    const typed = field.value;
    const gone = blocks;
    const to = reply;
    const first: PersonaPart[] = to ? [{ reply: { n: to.n!, at: to.at, mine: to.mine, ...(to.part ? { words: to.words } : {}) } }] : [];
    sending = true;
    fit();
    try {
      await api.personaSay(acts.id, [...first, ...parts], about.value || null);
      // What was written meanwhile stays.
      field.value = field.value.startsWith(typed) ? field.value.slice(typed.length) : field.value;
      blocks = blocks.filter((b) => !gone.includes(b));
      if (reply === to) reply = null;
      acts.went();
      toEnd();
    } catch (e) {
      acts.failed(e);
    } finally {
      sending = false;
      drawBlocks();
    }
  };

  // Without it the words are shown as they came.
  const ready = words().then((w) => {
    made = w;
    scroll.append(w.presses(scroll, acts));
  }, acts.failed);
  let was = { places: "", notes: "" };
  api.personaWatch(acts.id, hear).then(more, acts.failed);
  fit();

  const el = h("div", { class: "psn-talk" }, scroll, aloud, write);
  marked(scroll, say);
  el.addEventListener(DROPPED, (e) => {
    const { paths, path, text } = (e as CustomEvent<Dropped>).detail;
    if (paths.length || path) return takePaths((paths.length ? paths : [path!]).map(slashes));
    if (!text?.trim()) return;
    blocks.push({ text, own: false });
    drawBlocks();
    writes();
  });

  return {
    el,
    update(s) {
      // As text: it may be the same object as before, with something new in it.
      const is = { places: JSON.stringify([s.places, s.since, s.overview.projects.map((p) => [p.name, p.sessions.map((x) => x.id), p.waits.map((w) => [w.id, w.called])])]), notes: JSON.stringify(s.notes) };
      const known = is.places !== was.places;
      const notes = is.notes !== was.notes;
      was = is;
      shown = s;
      if (notes) {
        const stay = atEnd();
        for (const [n, r] of rows) {
          const el = r.querySelector(".psn-noted");
          if (el) fillNoted(el, n);
        }
        if (stay) toEnd();
      }
      field.placeholder = `Message ${s.name || "it"}`;
      none.textContent = emptyLine(s.name || "It", s.on, s.id === "varde" ? undefined : (s.projects[0]?.name ?? "its project"));
      const open = s.projects.filter((p) => p.open);
      // All that is said to the one of a project is about that one.
      about.hidden = s.id !== "varde";
      const as = JSON.stringify(open.map((p) => [p.id, p.name]));
      if (as !== aboutAs) {
        aboutAs = as;
        const had = about.value;
        about.replaceChildren(h("option", { value: "" }, "About what I name"), ...open.map((p) => h("option", { value: p.id }, "About " + p.name)));
        about.value = open.some((p) => p.id === had) ? had : "";
      }
      // A short name may have become known since its answer was drawn.
      if (known) {
        const stay = atEnd();
        for (const t of turns.values()) {
          const el = /[sqd]-[0-9a-f]{4}/.test(t.live ?? t.answer?.text ?? "") && rows.get(t.n)?.querySelector(".psn-answer");
          if (el) fill(el, t);
        }
        if (stay) toEnd();
      }
      fit();
    },
    thinks(on) {
      thinks = on;
      stop.hidden = !on;
    },
    focus: () => field.focus({ preventScroll: true }),
    draft: () => partsOf(blocks, field.value).length > 0,
    again() {
      turns.clear();
      rows.clear();
      days.clear();
      list.replaceChildren();
      loaded = false;
      void more();
    },
  };
}
