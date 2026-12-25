import "./update.css";
import { api, type UpdateState } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { errText, isModalOpen } from "../sessions/modal";
import { mayRestart, parseReopen, restartQuestion, type Reopen } from "./pure";

const LS_REOPEN = "tether.update.reopen";
/** What was said of a version that was taken back: once, not at every start. */
const LS_TOLD = "tether.update.told";
const LOOK_MS = 15_000;
/** After a restart that did not happen. */
const PAUSE_MS = 60 * 60_000;

export interface UpdateHost {
  dirty(): number;
  pages(): number;
  /** What the persona does, and whether something for it was not sent. */
  persona(): Promise<{ name: string; answers: boolean; draft: boolean } | undefined>;
  files(): Reopen;
  /** The restart failed and the terminals are here again. */
  reattach(): void;
}

export interface Updates {
  el: HTMLElement;
  /** The person asked in the menu. */
  check(): Promise<void>;
  /** A version may have become ready. */
  look(): Promise<void>;
}

export function mountUpdates(ctx: AppCtx, host: UpdateHost): Updates {
  const el = h("button", { class: "upd-ready", type: "button" });
  el.style.display = "none";
  let used = Date.now();
  let notBefore = 0;
  let going = false;
  let told = "";

  const show = (s: UpdateState): void => {
    el.style.display = s.ready ? "" : "none";
    if (!s.ready && s.failed && localStorage.getItem(LS_TOLD) !== s.failed) {
      localStorage.setItem(LS_TOLD, s.failed);
      ctx.toast(`Tether ${s.failed}. It is not tried again; the next version is.`, "error");
    }
    if (!s.ready || told === s.ready) return;
    told = s.ready;
    el.textContent = `Tether ${s.ready} is ready · Restart`;
    if (s.failed) {
      ctx.toast(`Tether ${s.ready} could not take over, so ${s.version} runs on. ${s.failed}`, "error");
      el.title = "It could not take over the last time. Click to try again.";
      return;
    }
    el.title = "Restart now, or leave it: it changes by itself while you are away. Your sessions keep running.";
  };

  const restart = async (front: boolean): Promise<void> => {
    if (going) return;
    going = true;
    el.disabled = true;
    try {
      localStorage.setItem(LS_REOPEN, JSON.stringify(host.files()));
      await api.updateRestart(front);
    } catch (e) {
      localStorage.removeItem(LS_REOPEN);
      notBefore = Date.now() + PAUSE_MS;
      host.reattach();
      ctx.toast("The new version could not take over; nothing was stopped: " + errText(e), "error");
      going = false;
      el.disabled = false;
    }
  };

  el.addEventListener("click", () => {
    void (async () => {
      const dirty = host.dirty();
      if (dirty) return ctx.toast(dirty === 1 ? "One file has unsaved edits. Save it first." : `${dirty} files have unsaved edits. Save them first.`, "error");
      const question = restartQuestion({ pages: host.pages(), persona: await host.persona() });
      if (question !== null && !(await ctx.confirm(question, { title: "Restart Tether", okLabel: "Restart", cancelLabel: "Cancel" }))) return;
      await restart(true);
    })();
  });

  const look = async (): Promise<void> => {
    if (going) return;
    const s = await api.updateState();
    if (s.focused) used = Date.now();
    show(s);
    if (!s.ready || Date.now() < notBefore) return;
    const p = await host.persona();
    const m = { persona: !!p && (p.answers || p.draft), dirty: host.dirty(), asking: isModalOpen() || s.asks > 0, pages: host.pages(), ...s, failed: s.failed !== null, awayS: (Date.now() - used) / 1000 };
    // The person left it in front: it comes back in front.
    if (mayRestart(m)) await restart(s.focused);
  };
  const quietly = () => look().catch((e: unknown) => void api.log("error", "update: " + errText(e)));
  window.setInterval(() => void quietly(), LOOK_MS);

  return {
    el,
    look: quietly,
    async check() {
      try {
        const v = await api.updateCheck();
        await quietly();
        const s = await api.updateState();
        ctx.toast(v ? `Tether ${v} is ready. It changes by itself while you are away.` : `Tether ${s.version} is the newest version.`);
      } catch (e) {
        ctx.toast("Could not look for a new version: " + errText(e), "error");
      }
    },
  };
}

/** The files that were open when the version before this one made room. Once. */
export function takeReopen(): Reopen {
  const raw = localStorage.getItem(LS_REOPEN);
  localStorage.removeItem(LS_REOPEN);
  return parseReopen(raw);
}
