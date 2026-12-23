// Which computer this window runs on: the keys, and what things are called.

const agent = typeof navigator === "undefined" ? "Mac" : navigator.userAgent;
export const IS_WINDOWS = /Windows/.test(agent);
/** Also where nothing is known, as in the tests. */
export const IS_MAC = !IS_WINDOWS && !/Linux/.test(agent);

/** "this Mac", in the middle of a sentence. */
export const HERE = IS_MAC ? "this Mac" : IS_WINDOWS ? "this PC" : "this computer";
export const Here = HERE[0].toUpperCase() + HERE.slice(1);
export const FILE_MANAGER = IS_MAC ? "Finder" : IS_WINDOWS ? "Explorer" : "the file manager";

interface Keys { metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean }

/**
 * The keys of an app shortcut. Elsewhere than on a Mac programs in a terminal own Ctrl and a
 * letter, so the app takes Ctrl+Shift, as other terminals do. `shift` is a Mac's own Shift.
 */
export function appKeys(e: Keys, shift = false, mac = IS_MAC): boolean {
  if (e.altKey) return false;
  return mac ? e.metaKey && !e.ctrlKey && e.shiftKey === shift : e.ctrlKey && e.shiftKey && !e.metaKey;
}

/** Cmd on a Mac, Ctrl elsewhere: for a click on a link, and for saving. */
export const mainKey = (e: Pick<Keys, "metaKey" | "ctrlKey">, mac = IS_MAC): boolean => (mac ? e.metaKey : e.ctrlKey);
