import { getCurrentWindow, UserAttentionType } from "@tauri-apps/api/window";
import { api } from "../api";
import type { AppCtx } from "../ctx";
import { machineName } from "../names";
import { HERE } from "../platform";
import { parseSeen, Said, type Warning } from "./pure";

const LS_SEEN = "tether.disk.seen";
const LOOK_MS = 60_000;
/** Paired machines are asked at every fifth look. */
const FAR = 5;

/** The word in the line for messages; null takes it away. */
export const tell = (ctx: AppCtx, machine: string, w: Warning | null, act: () => void): void =>
  ctx.notice("disk " + machine, w && { text: w.text, title: w.title, button: "OK", urgent: w.level === 2, act });

/** Says that the disk of this computer or of a paired one fills up: once for each level, until the person has seen it. */
export function mountDisk(ctx: AppCtx): void {
  let kept: string | null = null;
  try {
    kept = localStorage.getItem(LS_SEEN);
  } catch {
    /* said once more then */
  }
  const said = new Said(parseSeen(kept));
  const called = new Map<string, number>();
  let turn = 0;

  const keep = () => {
    const now = JSON.stringify(said.seen);
    if (now === (kept ?? "{}")) return;
    kept = now;
    try {
      localStorage.setItem(LS_SEEN, now);
    } catch {
      /* a full disk: it is said once more after a restart */
    }
  };

  const look = async (machine: string): Promise<void> => {
    const w = said.look(machine, await api.diskLook(machine), machine === "local" ? HERE : machineName(machine));
    keep();
    tell(ctx, machine, w, () => {
      said.close(machine);
      keep();
      tell(ctx, machine, null, () => {});
    });
    const before = called.get(machine);
    called.set(machine, w?.level ?? 0);
    if (w?.level === 2 && before !== 2) await getCurrentWindow().requestUserAttention(UserAttentionType.Informational);
  };

  const again = async (): Promise<void> => {
    await look("local").catch((e: unknown) => void api.log("error", "disk: " + String(e)));
    if (turn++ % FAR === 0) {
      const far = await api.listMachines().then((all) => all.filter((m) => m.kind === "peer"), () => []);
      // One that is away, or has an older Tether, says nothing: what was known of it stays.
      await Promise.all(far.map((m) => look(m.id).catch(() => {})));
    }
    window.setTimeout(() => void again(), LOOK_MS);
  };
  window.setTimeout(() => void again(), 5000);
}
