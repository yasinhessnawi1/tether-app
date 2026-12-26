import "./mind.css";
import { api, type Mind } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { errText, openModal } from "../sessions/modal";
import { counts, KINDS, matches, picture, short, type Dot, type Picture, type Ring } from "./pure";
import { calm } from "../ui/motion";
import { asNow } from "../ui/who";

const LOOK_MS = 5000;
const PLAY_MS = 12_000;

export function mindButton(ctx: AppCtx): HTMLElement {
  const b = h("button", { class: "ses-btn", type: "button", title: "What Claude remembers, and how it hangs together" }, "Memory map…");
  b.addEventListener("click", () => void openMind(ctx));
  return b;
}

function s<K extends keyof SVGElementTagNameMap>(tag: K, attrs: Record<string, string | number>, ...children: Node[]): SVGElementTagNameMap[K] {
  const el = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, String(v));
  el.append(...children);
  return el;
}

const look = (d: Dot) => "mind-dot " + (d.note ? (d.note.kind in KINDS ? "mind-" + d.note.kind : "") : "mind-unwritten");

async function openMind(ctx: AppCtx): Promise<void> {
  const begun = asNow();
  let minds: Mind[];
  try {
    minds = await api.mindMap();
  } catch (e) {
    return ctx.toast(errText(e), "error");
  }
  if (minds.length === 0) return ctx.toast("Claude has not written down any memories on this computer yet.", "hint");
  const timers: number[] = [];
  let playing = 0;
  const m = begun(() => openModal({
    title: "Memory map",
    width: 1040,
    onClose: () => {
      timers.forEach((t) => window.clearInterval(t));
      cancelAnimationFrame(playing);
    },
  }));
  m.footer.style.display = "none";

  const who = h("select", { class: "ses-select" });
  who.setAttribute("aria-label", "Account");
  const search = h("input", { class: "ses-input", type: "search", placeholder: "Find a memory" });
  search.setAttribute("aria-label", "Find a memory");
  const map = h("div", { class: "mind-map" });
  const side = h("div", { class: "mind-side" });
  const time = h("input", { type: "range", min: "0", max: "1000", value: "1000" });
  time.setAttribute("aria-label", "As it was at");
  const play = h("button", { class: "ses-btn ses-small", type: "button" }, "Watch it grow");
  const when = h("span", { class: "ses-hint" });
  m.body.appendChild(h("div", { class: "mind" }, h("div", { class: "mind-top" }, who, search), map, side, h("div", { class: "mind-time" }, play, time, when)));

  let account = minds[0].account;
  let pic: Picture;
  let shown = "";
  let chosen: string | null = null;
  let svg: SVGSVGElement;
  let box = { x: 0, y: 0, w: 1, h: 1 };
  const dots = new Map<string, SVGCircleElement>();
  let names: [SVGTextElement, Ring][] = [];
  let lines: { el: SVGLineElement; from: Dot; to: Dot }[] = [];

  const span = () => {
    const made = pic.dots.map((d) => d.made);
    return [Math.min(...made), Math.max(...made)];
  };
  const until = () => {
    const [a, b] = span();
    return time.value === "1000" ? Infinity : a + ((b - a) * Number(time.value)) / 1000;
  };
  /** Names keep their size on the screen, however near the map is. */
  const place = () => {
    svg.setAttribute("viewBox", `${box.x} ${box.y} ${box.w} ${box.h}`);
    const unit = Math.max(box.w / (map.clientWidth || 1), box.h / (map.clientHeight || 1));
    for (const [el, r] of names) {
      el.setAttribute("font-size", String(12 * unit));
      el.setAttribute("y", String(r.y - r.r + 4 * unit));
      el.textContent = short(r.name, Math.floor((2 * r.r) / (6.2 * unit)));
    }
  };

  /** What is there at that time, what the search finds, and what belongs to the chosen one. */
  function mark(): void {
    const t = until();
    const near = new Set(lines.filter((l) => l.from.id === chosen || l.to.id === chosen).flatMap((l) => [l.from.id, l.to.id]));
    for (const d of pic.dots) {
      const c = dots.get(d.id)!;
      c.classList.toggle("mind-hidden", d.made > t);
      c.classList.toggle("mind-off", !matches(d, search.value) || (chosen !== null && d.id !== chosen && !near.has(d.id)));
      c.classList.toggle("mind-chosen", d.id === chosen);
    }
    for (const l of lines) {
      const mine = l.from.id === chosen || l.to.id === chosen;
      l.el.classList.toggle("mind-hidden", l.from.made > t || l.to.made > t);
      l.el.classList.toggle("mind-near", mine);
      l.el.classList.toggle("mind-off", chosen !== null && !mine);
    }
    when.textContent = (t === Infinity ? "Now" : new Date(t).toLocaleDateString()) + " · " + counts(pic, t);
  }

  function choose(id: string | null): void {
    chosen = id;
    mark();
    const d = pic.dots.find((x) => x.id === id);
    if (!d) {
      const key = (cls: string, text: string) => h("div", { class: "mind-key" }, s("svg", { viewBox: "0 0 12 12", "aria-hidden": "true" }, s("circle", { cx: 6, cy: 6, r: 4.5, class: cls })), text);
      side.replaceChildren(
        h("div", { class: "ses-hint" }, "Each circle is a project, and each dot something Claude wrote down there. Click a dot to read about it. Scroll to zoom, drag to move."),
        ...Object.entries(KINDS).map(([k, text]) => key("mind-dot mind-" + k, text)),
        key("mind-dot", "Another kind"),
        key("mind-dot mind-unwritten", "Mentioned, not written yet"),
      );
      return;
    }
    const links = (title: string, all: Dot[]) =>
      all.length === 0
        ? []
        : [
            h("div", { class: "ses-hint" }, title),
            ...all.map((x) => {
              const b = h("button", { class: "dev-link", type: "button" }, x.name);
              b.addEventListener("click", () => choose(x.id));
              return b;
            }),
          ];
    const n = d.note;
    const open = h("button", { class: "ses-btn ses-primary", type: "button" }, "Open and edit");
    open.addEventListener("click", () => {
      m.close();
      ctx.openFile("local", n!.path);
    });
    const back = h("button", { class: "ses-btn", type: "button" }, "Show all");
    back.addEventListener("click", () => choose(null));
    side.replaceChildren(
      h("h3", null, d.name),
      h("div", { class: "ses-hint" }, [d.project, n ? (KINDS[n.kind] ?? n.kind) : "", n ? "changed " + new Date(n.changed).toLocaleDateString() : ""].filter(Boolean).join(" · ")),
      h("div", null, n ? n.about : "Other notes point at this one, but nobody has written it yet."),
      ...(n && !n.indexed ? [h("div", { class: "ses-hint" }, "It is missing in MEMORY.md, the list Claude reads at every start.")] : []),
      ...links("Points at", lines.filter((l) => l.from.id === d.id).map((l) => l.to)),
      ...links("Mentioned by", lines.filter((l) => l.to.id === d.id).map((l) => l.from)),
      h("div", { class: "docs-form-end" }, back, ...(n ? [open] : [])),
    );
  }

  const ring = (r: Ring): SVGCircleElement => {
    const title = s("title", {});
    title.textContent = `${r.name}: ${r.count} ${r.count === 1 ? "note" : "notes"}`;
    return s("circle", { cx: r.x, cy: r.y, r: r.r, class: "mind-ring" }, title);
  };

  function draw(fit: boolean): void {
    const mind = minds.find((x) => x.account === account) ?? minds[0];
    account = mind.account;
    pic = picture(mind, map.clientWidth / (map.clientHeight || 1) || undefined);
    who.replaceChildren(...minds.map((x) => h("option", { value: x.account }, x.account)));
    who.value = account;
    svg = s("svg", { role: "group", "aria-label": "Memories of " + account });
    for (const r of pic.rings) svg.append(ring(r));
    lines = pic.lines.map((l) => ({ ...l, el: s("line", { x1: l.from.x, y1: l.from.y, x2: l.to.x, y2: l.to.y, class: "mind-line" }) }));
    svg.append(...lines.map((l) => l.el));
    dots.clear();
    for (const d of pic.dots) {
      const title = s("title", {});
      title.textContent = d.name + (d.note?.about ? "\n" + d.note.about : "");
      const c = s("circle", { cx: d.x, cy: d.y, r: d.r, class: look(d), tabindex: 0, role: "button", "aria-label": d.name, "data-id": d.id }, title);
      c.addEventListener("keydown", (e) => {
        if (e.key !== "Enter" && e.key !== " ") return;
        e.preventDefault();
        choose(d.id);
      });
      dots.set(d.id, c);
      svg.append(c);
    }
    names = pic.rings.map((r) => [s("text", { x: r.x, class: "mind-label" }), r]);
    svg.append(...names.map(([el]) => el));
    if (fit) box = { x: 0, y: 0, w: pic.width, h: pic.height };
    map.replaceChildren(svg);
    place();
    choose(pic.dots.some((d) => d.id === chosen) ? chosen : null);
  }

  map.addEventListener("wheel", (e) => {
    e.preventDefault();
    const at = svg.getScreenCTM()?.inverse();
    if (!at) return;
    const p = new DOMPoint(e.clientX, e.clientY).matrixTransform(at);
    const w = Math.min(pic.width * 1.5, Math.max(60, box.w * Math.exp(Math.max(-60, Math.min(60, e.deltaY)) * 0.006)));
    const by = w / box.w;
    box = { x: p.x - (p.x - box.x) * by, y: p.y - (p.y - box.y) * by, w, h: box.h * by };
    place();
  }, { passive: false });
  map.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    const scale = svg.getScreenCTM()?.a || 1;
    const start = { ...box };
    const id = (e.target as Element).getAttribute("data-id");
    let moved = false;
    map.setPointerCapture(e.pointerId);
    const move = (v: PointerEvent) => {
      const [dx, dy] = [v.clientX - e.clientX, v.clientY - e.clientY];
      moved ||= Math.hypot(dx, dy) > 4;
      if (!moved) return;
      box = { ...box, x: start.x - dx / scale, y: start.y - dy / scale };
      place();
    };
    const up = () => {
      map.removeEventListener("pointermove", move);
      map.removeEventListener("pointerup", up);
      map.removeEventListener("pointercancel", up);
      if (!moved) choose(id);
    };
    map.addEventListener("pointermove", move);
    map.addEventListener("pointerup", up);
    map.addEventListener("pointercancel", up);
  });

  const stopPlaying = () => {
    cancelAnimationFrame(playing);
    playing = 0;
    play.textContent = "Watch it grow";
  };
  if (calm()) play.style.display = "none"; // the slider beside it shows the same, by hand
  play.addEventListener("click", () => {
    if (playing) return stopPlaying();
    play.textContent = "Stop";
    const t0 = performance.now();
    const step = (t: number) => {
      const v = Math.min(1000, Math.max(0, Math.round(((t - t0) / PLAY_MS) * 1000)));
      time.value = String(v);
      mark();
      if (v < 1000) playing = requestAnimationFrame(step);
      else stopPlaying();
    };
    playing = requestAnimationFrame(step);
  });
  time.addEventListener("input", () => {
    stopPlaying();
    mark();
  });
  search.addEventListener("input", mark);
  who.addEventListener("change", () => {
    account = who.value;
    chosen = null;
    draw(true);
  });

  draw(true);
  shown = JSON.stringify(minds);
  // A memory that Claude writes now appears while the person looks.
  let busy = false;
  timers.push(
    window.setInterval(() => {
      if (busy || playing || document.hidden) return;
      busy = true;
      void api
        .mindMap()
        .then((next) => {
          const now = JSON.stringify(next);
          if (now === shown || next.length === 0 || playing || !m.isOpen()) return;
          [minds, shown] = [next, now];
          draw(false);
        })
        .catch((e: unknown) => void api.log("error", "memory map: " + errText(e)))
        .finally(() => (busy = false));
    }, LOOK_MS),
  );
}
