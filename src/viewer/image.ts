import { api, type FileStat } from "../api";
import { h, clear } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { createDual } from "./dual";
import { button, errText, extOf, message } from "./ui";
import { reloadOnChange, statOf, versionQuery } from "./disk";
import { ZOOM_MAX, ZOOM_MIN, fitScale, zoomStep } from "./pure";

/** The size of the picture in one tab. It outlives the picture, which a reload draws anew. */
interface Zoom {
  /** "−", the size, "+". */
  controls: HTMLElement[];
  attach(img: HTMLImageElement, stage: HTMLElement): void;
}

/** WebKit's own event for two fingers on a trackpad. */
interface GestureEvent extends UIEvent {
  scale: number;
  clientX: number;
  clientY: number;
}

function createZoom(): Zoom {
  let img: HTMLImageElement | null = null;
  let stage: HTMLElement | null = null;
  /** null: as large as the tab allows, and not larger than it is. */
  let scale: number | null = null;

  // A drawing without a size of its own gets the one the web view would give it.
  const width = (): number => img?.naturalWidth || 300;
  const height = (): number => img?.naturalHeight || 150;
  const shown = (): number => scale ?? (img ? fitScale(width(), height(), img.clientWidth, img.clientHeight) : 1);

  const out = button("−", () => set(zoomStep(shown(), -1)), "Smaller");
  const size = button("Fit", () => set(scale === null ? 1 : null), "Between fitting the tab and full size");
  const into = button("+", () => set(zoomStep(shown(), 1)), "Larger");
  size.style.minWidth = "4.8rem";

  const paint = (): void => {
    size.textContent = scale === null ? "Fit" : Math.round(scale * 100) + "%";
    if (!img || !stage) return;
    stage.classList.toggle("is-zoom", scale !== null);
    img.style.width = scale === null ? "" : Math.max(1, Math.round(width() * scale)) + "px";
    img.title = scale === null ? "Click for 100%" : "Click to fit";
  };
  /** `at`: the point of the window that stays where it is; the middle of the tab when left out. */
  const set = (to: number | null, at?: { x: number; y: number }): void => {
    if (!img || !stage) return;
    const s = stage.getBoundingClientRect();
    const p = at ?? { x: s.left + s.width / 2, y: s.top + s.height / 2 };
    const before = img.getBoundingClientRect();
    const fx = before.width ? (p.x - before.left) / before.width : 0.5;
    const fy = before.height ? (p.y - before.top) / before.height : 0.5;
    scale = to === null ? null : Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, to));
    paint();
    if (scale === null) return;
    const after = img.getBoundingClientRect();
    stage.scrollLeft += after.left + fx * after.width - p.x;
    stage.scrollTop += after.top + fy * after.height - p.y;
  };

  return {
    controls: [out, size, into],
    attach(i, s) {
      img = i;
      stage = s;
      i.addEventListener("load", paint);
      i.addEventListener("click", (ev) => set(scale === null ? 1 : null, { x: ev.clientX, y: ev.clientY }));
      // Two fingers on a trackpad: Windows sends the wheel with Control held, WebKit its own event.
      s.addEventListener(
        "wheel",
        (ev) => {
          if (!ev.ctrlKey) return;
          ev.preventDefault();
          set(shown() * Math.exp(-ev.deltaY / 100), { x: ev.clientX, y: ev.clientY });
        },
        { passive: false },
      );
      let from = 1;
      s.addEventListener("gesturestart", (ev) => {
        ev.preventDefault();
        from = shown();
      });
      s.addEventListener("gesturechange", (ev) => {
        ev.preventDefault();
        const g = ev as GestureEvent;
        set(from * g.scale, { x: g.clientX, y: g.clientY });
      });
      paint();
    },
  };
}

/** Show the file on disk. Resolves with the state of the file that is shown. */
async function renderImage(host: ViewerHost, el: HTMLElement, zoom: Zoom, failed: () => void): Promise<FileStat | null> {
  const [local, st] = await Promise.all([api.fsLocalPath(host.machine, host.path), statOf(host)]);
  const img = h("img", { class: "ed-img", alt: host.name });
  img.draggable = false;
  const info = h("div", { class: "ed-img-info" });
  const stage = h("div", { class: "ed-img-stage" }, img);
  img.addEventListener("load", () => {
    info.textContent = img.naturalWidth + " × " + img.naturalHeight;
  });
  img.addEventListener("error", () => {
    if (stage.isConnected) failed();
  });
  zoom.attach(img, stage);
  img.src = api.fileUrl(local) + versionQuery(st);
  clear(el);
  el.append(stage, info);
  return st;
}

export function createImageViewer(host: ViewerHost): Viewer {
  const zoom = createZoom();
  if (extOf(host.name) === "svg") {
    // The preview shows the saved file; the editor's reload and save re-render it.
    return createDual({
      host,
      previewClass: "ed-imgpane",
      actions: zoom.controls,
      render: async (_text, el) => {
        await renderImage(host, el, zoom, () => {
          clear(el);
          el.append(message("Could not display " + host.name, "The image failed to load. Source shows its text."));
        });
      },
    });
  }
  host.toolbar.append(...zoom.controls);
  const el = h("div", { class: "ed-preview ed-imgpane" }, h("div", { class: "ed-loading" }, "Loading…"));
  host.body.append(el);
  // A kind this system cannot draw, or not a picture at all: the card says what it is and opens it outside.
  const shown = renderImage(host, el, zoom, host.showBinary).catch((e) => {
    clear(el);
    el.append(message("Could not open " + host.name, errText(e)));
    return null;
  });
  return { dispose() {}, refresh: reloadOnChange(host, shown) };
}
