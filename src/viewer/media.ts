import { api, type FileStat } from "../api";
import { h, clear } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { errText, fmtSize, message } from "./ui";
import { reloadOnChange, statOf, versionQuery } from "./disk";
import { isPlaylist } from "./pure";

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
  const shown = (async (): Promise<FileStat | null> => {
    const st = await statOf(host);
    if (host.machine !== "local" && st?.exists) wait.textContent = "Fetching " + fmtSize(st.size) + "…";
    const local = await api.fsLocalPath(host.machine, host.path);
    const list = await listsAddresses(local);
    if (disposed) return st;
    if (list) {
      host.showBinary();
      return st;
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
    return st;
  })().catch((e) => {
    if (!disposed) {
      clear(el);
      el.append(message("Could not open " + host.name, errText(e)));
    }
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
