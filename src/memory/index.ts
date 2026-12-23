import "./memory.css";
import { getCurrentWindow, UserAttentionType } from "@tauri-apps/api/window";
import { api, type SessionInfo } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { openMenu } from "../sessions/modal";
import { danger, describe, type Memory } from "./pure";

const LOOK_MS = 10_000;
/** The Dock icon calls again after this, while it stays bad. */
const AGAIN_MS = 10 * 60_000;

/** A warning before the Mac runs out of memory, naming the session it comes from. */
export function mountMemory(ctx: AppCtx, live: () => SessionInfo[]): HTMLElement {
  const el = h("button", { class: "mem-warn", type: "button" });
  el.style.display = "none";
  let now: Memory | null = null;
  let was = 0;
  let calledAt = 0;
  const of = (pid: number | null) => (pid === null ? undefined : live().find((s) => s.live?.pid === pid));
  const title = (pid: number) => of(pid)?.title ?? null;

  const look = async () => {
    now = await api.memoryLook(live().map((s) => s.live!.pid));
    ctx.emit("memory", now.sessions);
    const bad = danger(now);
    el.style.display = bad ? "" : "none";
    if (bad) {
      el.textContent = (bad === 2 ? "Almost out of memory: " : "Memory is getting short: ") + describe(now.top[0], title);
      el.title = "Click for the largest programs. When memory runs out, the computer can freeze and restart.";
      if (bad > was || Date.now() - calledAt > AGAIN_MS) {
        calledAt = Date.now();
        await getCurrentWindow().requestUserAttention(bad === 2 ? UserAttentionType.Critical : UserAttentionType.Informational);
      }
    }
    was = bad;
  };
  const again = () =>
    void look()
      .catch((e: unknown) => void api.log("error", "memory: " + String(e)))
      .finally(() => window.setTimeout(again, LOOK_MS));
  window.setTimeout(again, 3000);

  el.addEventListener("click", (e) => {
    if (!now) return;
    openMenu(e.clientX, e.clientY, now.top.map((p) => {
      const s = of(p.session);
      return { label: describe(p, title), disabled: !s, action: () => s && ctx.openSession(s) };
    }));
  });
  return el;
}

