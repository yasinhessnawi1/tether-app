import { api, type FileStat } from "../api";
import { h, clear } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { button, errText, fmtSize, message } from "./ui";
import { reloadOnChange, statOf, versionQuery } from "./disk";
import { isPlaylist } from "./pure";

/** A larger file on another machine is fetched only when the person says so. */
const FETCH_MAX_BYTES = 20 * 1024 * 1024;

/** A playlist under the name of a sound or a film would fetch what it lists. */
async function listsAddresses(localPath: string): Promise<boolean> {
  try {
    return isPlaylist((await api.fsReadText("local", localPath, 64)).text);
  } catch (e) {
    // The usual case: sound and film are not text.
    if (errText(e) === "BINARY") return false;
    throw e;
  }
}

/** Sound and film, with the controls of the web view. Nothing plays before the person says so. */
export function createMediaViewer(host: ViewerHost, kind: "audio" | "video"): Viewer {
  const wait = h("div", { class: "ed-loading" }, "Loading…");
  const el = h("div", { class: "ed-preview ed-media" }, wait);
  host.body.append(el);
  let player: HTMLMediaElement | null = null;
  let disposed = false;
  const failed = (e: unknown): void => {
    if (disposed) return;
    clear(el);
    el.append(message("Could not open " + host.name, errText(e)));
  };
  const play = async (st: FileStat | null): Promise<void> => {
    if (host.machine !== "local" && st?.exists) wait.textContent = "Fetching " + fmtSize(st.size) + "…";
    clear(el);
    el.append(wait);
    const local = await api.fsLocalPath(host.machine, host.path);
    const list = await listsAddresses(local);
    if (disposed) return;
    if (list) {
      host.showBinary();
      return;
    }
    const p = h(kind, { class: "ed-player", controls: true, preload: "metadata" }) as HTMLMediaElement;
    // Which formats play depends on the system.
    p.addEventListener("error", () => {
      if (!disposed) host.showBinary();
    });
    p.src = api.fileUrl(local) + versionQuery(st);
    player = p;
    clear(el);
    el.append(p);
  };
  const shown = (async (): Promise<FileStat | null> => {
    const st = await statOf(host);
    if (disposed) return st;
    if (host.machine !== "local" && st?.exists && st.size > FETCH_MAX_BYTES) {
      clear(el);
      el.append(
        h(
          "div",
          { class: "ed-msg" },
          h("div", { class: "ed-msg-title" }, host.name + " is on another machine and has " + fmtSize(st.size)),
          button("Fetch it", () => void play(st).catch(failed), "Copies the whole file to this computer, then plays it"),
        ),
      );
    } else await play(st);
    return st;
  })().catch((e) => {
    failed(e);
    return null;
  });
  const refresh = reloadOnChange(host, shown);
  return {
    dispose() {
      disposed = true;
      if (!player) return;
      // An element that is only taken out of the page plays on.
      player.pause();
      player.removeAttribute("src");
      player.load();
      player = null;
    },
    refresh,
  };
}
