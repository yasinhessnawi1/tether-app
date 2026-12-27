// How the window looks: more contrast, the colours of before for as long as they can be chosen, a terminal that
// stays dark, the size of text, and whether anything moves. `own` keeps it, on this device alone. tokens.css has
// the colours for each.
import { putCalm, systemCalm } from "../ui/motion";
import { hereCopy, nextSize, pixels, readHere, readSites, type Here, type Step } from "./pure";

const LS_SITES = "tether.look.sites";

const kept = (key: string): string | null => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};
const keep = (key: string, value: string): void => {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* it is gone when the window closes */
  }
};
const asks = (what: string): MediaQueryList | null => {
  try {
    return window.matchMedia(what);
  } catch {
    return null;
  }
};
const MORE = "(prefers-contrast: more)";
const LIGHT = "(prefers-color-scheme: light)";

let now: Here | null = null;
export const look = (): Here => (now ??= readHere(hereCopy(kept)));

/** Puts it on the page. Before anything is drawn, and after each change. */
export function putLook(): void {
  const { contrast, calm, "colours-before": before } = look();
  const root = document.documentElement;
  if (contrast || asks(MORE)?.matches) root.dataset.contrast = "more";
  else delete root.dataset.contrast;
  if (before) root.dataset.colours = "before";
  else delete root.dataset.colours;
  putCalm(calm);
  root.style.setProperty("--text", textPixels() + "px");
  // For the page of a session, which has texts of more than one size.
  root.style.setProperty("--text-scale", String(textPixels() / 13));
}

/** Another look: this one, or for the page of the notch what the window has kept. */
export function lookAgain(to: Here | null = null): void {
  now = to;
  putLook();
}

/** The text of terminal and files now, in pixels. `less`: this many steps smaller. */
export const textPixels = (less = 0): number => pixels(look().size, look().apart - less);

/** The size of a site's pages: its own, or that of all the rest. */
export const siteSize = (site: string): number => readSites(kept(LS_SITES))[site] ?? look().size;

/** Changes the size of one site, and says what it is now. The usual size is kept too: others may be larger. */
export function keepSiteSize(site: string, step: Step): number {
  const size = nextSize(siteSize(site), step);
  keep(LS_SITES, JSON.stringify({ ...readSites(kept(LS_SITES)), [site]: size }));
  return size;
}

/** What the system asks for: it holds, whatever is chosen here. */
export const systemAsks = () => ({ contrast: !!asks(MORE)?.matches, calm: systemCalm() });

export const systemTheme = (): "dark" | "light" => (asks(LIGHT)?.matches ? "light" : "dark");

/** The system began or stopped to ask for more contrast. */
export const onContrast = (run: () => void): void => asks(MORE)?.addEventListener("change", run);
/** The system turned light or dark. */
export const onSystemTheme = (run: () => void): void => asks(LIGHT)?.addEventListener("change", run);
