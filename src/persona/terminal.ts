import { FitAddon } from "@xterm/addon-fit";
import { Unicode11Addon } from "@xterm/addon-unicode11";
import { Terminal } from "@xterm/xterm";
import { api, type PtyEvent } from "../api";
import type { AppCtx } from "../ctx";
import { decodeBase64 } from "../terminal/paths";
import { look, textPixels } from "../look";
import { buildTheme, leastContrast, putMode } from "../terminal/term";

const ACK_BATCH = 256 * 1024;
const ACK_IDLE_MS = 50;
/** Between the two changes of size that make Claude draw its screen anew. */
const NUDGE_MS = 150;

export interface Screen {
  /** Shows this terminal of the persona; null: none. What runs in it is never ended from here. */
  show(tab: string | null): void;
  focus(): void;
  /** The keyboard is there. */
  focused(): boolean;
}

/**
 * The real terminal of a persona, as it runs. Keys go to Tether, which lets them through only while
 * Claude itself asks something.
 */
export function mountScreen(ctx: AppCtx, id: string, say: (e: unknown) => void): Screen & { el: HTMLElement } {
  const el = document.createElement("div");
  el.className = "psn-screen";
  el.hidden = true;
  let shown: string | null = null;
  let close: (() => void) | null = null;
  let term: Terminal | null = null;

  const open = (tab: string) => {
    const t = new Terminal({
      fontFamily: "ui-monospace, Menlo, Monaco, monospace",
      fontSize: textPixels(1),
      cursorBlink: look()["cursor-blinks"],
      scrollback: 5000,
      allowProposedApi: true,
      macOptionIsMeta: false,
      // What stands here may come from a session: a link in it opens nothing.
      linkHandler: { activate: () => {} },
      minimumContrastRatio: leastContrast(putMode(el, ctx.theme())),
      theme: buildTheme(el),
    });
    const fit = new FitAddon();
    t.loadAddon(fit);
    t.loadAddon(new Unicode11Addon());
    t.unicode.activeVersion = "11";
    t.open(el);

    let gone = false;
    let replaying = true;
    let live = false;
    let unacked = 0;
    let timer: number | null = null;
    const flush = () => {
      timer = null;
      const n = unacked;
      unacked = 0;
      if (n) api.personaAck(tab, n).catch(() => {});
    };
    const ack = (bytes: number) => {
      unacked += bytes;
      // Before it is known that the terminal is this one the count waits.
      if (!live) return;
      if (unacked >= ACK_BATCH) {
        if (timer !== null) window.clearTimeout(timer);
        flush();
      } else timer ??= window.setTimeout(flush, ACK_IDLE_MS);
    };
    let size = "";
    const resize = (cols: number, rows: number) => {
      size = cols + " " + rows;
      return api.personaResize(tab, cols, rows).catch(() => {});
    };
    const fitNow = () => {
      if (gone || replaying || el.offsetParent === null) return;
      if (t.options.fontSize !== textPixels(1)) t.options.fontSize = textPixels(1);
      fit.fit();
      if (size !== t.cols + " " + t.rows) void resize(t.cols, t.rows);
    };
    const onEvent = (e: PtyEvent) => {
      if (e.kind !== "data" && e.kind !== "replay") return;
      const bytes = decodeBase64(e.data);
      if (gone) return ack(bytes.length);
      if (e.kind === "replay") {
        t.reset();
        t.resize(e.cols, e.rows);
      }
      t.write(bytes, () => {
        ack(bytes.length);
        if (e.kind !== "replay" || gone) return;
        replaying = false;
        if (el.offsetParent === null) return;
        fit.fit();
        const { cols, rows } = t;
        void resize(cols, Math.max(2, rows - 1));
        window.setTimeout(() => {
          size = "";
          fitNow();
        }, NUDGE_MS);
      });
    };
    const send = (data: string, binary: boolean) => {
      // What old output asks the terminal was answered long ago.
      if (!gone && !replaying) api.personaWrite(id, data, binary).catch(say);
    };
    t.onData((d) => send(d, false));
    t.onBinary((d) => send(d, true));
    const watch = new ResizeObserver(() => requestAnimationFrame(fitNow));
    watch.observe(el);
    const offTheme = ctx.on("theme", (mode) => requestAnimationFrame(() => {
      t.options.minimumContrastRatio = leastContrast(putMode(el, mode));
      t.options.theme = buildTheme(el);
      t.options.cursorBlink = look()["cursor-blinks"];
    }));
    const offSize = ctx.on("text-size", () => requestAnimationFrame(fitNow));

    api.personaAttach(id, onEvent).then(
      (is) => {
        live = is === tab;
        ack(0);
      },
      (e) => gone || say(e),
    );
    term = t;
    close = () => {
      gone = true;
      watch.disconnect();
      offTheme();
      offSize();
      t.dispose();
      term = null;
    };
  };

  return {
    el,
    show(tab) {
      if (tab === shown) return;
      shown = tab;
      close?.();
      close = null;
      el.replaceChildren();
      el.hidden = tab === null;
      if (tab !== null) open(tab);
    },
    focus: () => term?.focus(),
    focused: () => el.contains(document.activeElement),
  };
}
