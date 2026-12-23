import { api, type FileStat } from "../api";
import type { ViewerHost } from "./types";
import { sameStamp } from "./pure";

export function statOf(host: ViewerHost): Promise<FileStat | null> {
  return api.fsStat(host.machine, host.path).catch(() => null);
}

/** Cache-buster for an asset URL: the webview keeps what it loaded under one URL. */
export function versionQuery(st: FileStat | null): string {
  return st && st.exists ? "?v=" + st.mtimeMs + "-" + st.size : "";
}

/**
 * For viewers without an editor (image, PDF, binary card): the returned function looks at the
 * file once and builds the viewer again when it is not the file that was shown.
 */
export function reloadOnChange(host: ViewerHost, shown: Promise<FileStat | null>): () => void {
  let busy = false;
  return () => {
    if (busy) return;
    busy = true;
    void (async () => {
      try {
        const before = await shown;
        const now = await statOf(host);
        // A failed stat says nothing about the file: leave the view as it is.
        if (!now) return;
        if (!before || before.exists !== now.exists || !sameStamp(before, now)) host.reload();
      } finally {
        busy = false;
      }
    })();
  };
}
