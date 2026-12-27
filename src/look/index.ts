// How the window looks: more contrast, the colours of before for as long as they can be chosen, a terminal that
// stays dark, the size of text, whether anything moves, and whether the theme follows the system. Kept on this
// device. tokens.css has the colours for each.
import { putCalm, systemCalm } from "../ui/motion";
import { MOST_APART, asSize, nextSize, pixels, readSites, type Step } from "./pure";

const KEYS = {
  contrast: "tether.look.contrast",
  before: "tether.look.colours",
  darkTerminal: "tether.look.terminal",
  system: "tether.look.theme",
  blink: "tether.look.cursor",
  calm: "tether.look.motion",
  size: "tether.look.size",
  apart: "tether.look.apart",
  sites: "tether.look.sites",
};
/** What is kept for one that is on. */
const ON = { contrast: "more", before: "before", darkTerminal: "dark", system: "system", blink: "blink", calm: "none" } as const;

export interface Look {
  /** The person chose it. When the system asks for it, it holds without. */
  contrast: boolean;
  before: boolean;
  /** The terminal is dark in a light window too. */
  darkTerminal: boolean;
  /** The theme changes with the system. Without a choice it is only read when Tether starts. */
  system: boolean;
  /** The cursor of a terminal blinks. */
  blink: boolean;
  /** Nothing fades or drops into place. When the system asks for it, it holds without. */
  calm: boolean;
  /** Text of terminal, files and web pages, in percent. */
  size: number;
  /** Terminal and files are this many steps larger or smaller than that. */
  apart: number;
}

const kept = (key: string): string | null => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};
const keep = (key: string, value: string | null): void => {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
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

const on = (key: keyof typeof ON): boolean => kept(KEYS[key]) === ON[key];
const read = (): Look => {
  const apart = Math.round(Number(kept(KEYS.apart)));
  return {
    contrast: on("contrast"),
    before: on("before"),
    darkTerminal: on("darkTerminal"),
    system: on("system"),
    blink: on("blink"),
    calm: on("calm"),
    size: asSize(kept(KEYS.size) ?? 100),
    apart: Math.abs(apart) <= MOST_APART ? apart : 0,
  };
};

let now: Look | null = null;
export const look = (): Look => (now ??= read());

/** Puts it on the page. Before anything is drawn, and after each change. */
export function putLook(): void {
  const { contrast, before, calm } = look();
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

/** For the page of the notch, which another window changes: reads again what is kept. */
export function lookAgain(): void {
  now = null;
  putLook();
}

export function keepLook(change: Partial<Look>): void {
  now = { ...look(), ...change };
  for (const key of ["contrast", "before", "darkTerminal", "system", "blink", "calm"] as const) keep(KEYS[key], now[key] ? ON[key] : null);
  keep(KEYS.size, now.size === 100 ? null : String(now.size));
  keep(KEYS.apart, now.apart ? String(now.apart) : null);
  putLook();
}

/** The text of terminal and files now, in pixels. `less`: this many steps smaller. */
export const textPixels = (less = 0): number => pixels(look().size, look().apart - less);

/** The size of a site's pages: its own, or that of all the rest. */
export const siteSize = (site: string): number => readSites(kept(KEYS.sites))[site] ?? look().size;

/** Changes the size of one site, and says what it is now. The usual size is kept too: others may be larger. */
export function keepSiteSize(site: string, step: Step): number {
  const size = nextSize(siteSize(site), step);
  keep(KEYS.sites, JSON.stringify({ ...readSites(kept(KEYS.sites)), [site]: size }));
  return size;
}

/** What the system asks for: it holds, whatever is chosen here. */
export const systemAsks = () => ({ contrast: !!asks(MORE)?.matches, calm: systemCalm() });

export const systemTheme = (): "dark" | "light" => (asks(LIGHT)?.matches ? "light" : "dark");

/** The system began or stopped to ask for more contrast. */
export const onContrast = (run: () => void): void => asks(MORE)?.addEventListener("change", run);
/** The system turned light or dark. */
export const onSystemTheme = (run: () => void): void => asks(LIGHT)?.addEventListener("change", run);
